//! What Git ignores in a worktree, file by file.
//!
//! It does not change the name of a snapshot, but a build may need it, as with a `.env` or with source that
//! a script makes.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use blake3::Hasher;
use rustix::fs::{CWD, Dir, FileType};
use rustix::io::Errno;

use crate::look::{children, is_apart, is_target, open};
use crate::paths::{inside, plain};
use crate::stat::Stat;
use crate::{Error, Id, Snapshot, pool, read};

/// How much of something there is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Size {
    pub files: usize,
    pub bytes: u64,
}

/// How much is copied. A guess: looking at more files than these would take longer than many builds, and not every
/// disk can copy so many bytes for free.
pub(crate) const MOST: Size = Size { files: 50_000, bytes: 4 << 30 };

/// Up to here files count by what is in them, so a copy of a `.env` in another worktree is the same. To read more would
/// often take longer than to answer again, and then size and time have to do.
const READ: Size = Size { files: 1_000, bytes: 16 << 20 };

/// A file that Git ignores.
#[derive(Debug)]
pub(crate) struct Ignored {
    /// Its place, from the top of the worktree.
    pub path: Vec<u8>,
    /// Where it really is, from the same place or as a whole path.
    pub source: Vec<u8>,
    pub stat: Stat,
}

/// What Git ignores in a worktree.
#[derive(Debug, Default)]
pub(crate) struct Around {
    /// Sorted by path.
    pub files: Vec<Ignored>,
    /// Directories with nothing in them.
    pub empty: Vec<Vec<u8>>,
    /// What would be too much with the rest.
    pub too_large: Vec<Vec<u8>>,
}

/// A directory to look into.
struct Task {
    /// Which of the paths it belongs to.
    of: usize,
    path: Vec<u8>,
    source: Vec<u8>,
}

/// Looks into everything that Git ignores around a snapshot, except caches and other repositories. If it is too much,
/// what has the most files is left out.
pub(crate) fn ignored(of: &Snapshot, most: Size) -> Result<Around, Error> {
    let (root, paths) = (of.worktree.root(), &of.ignored);
    let top = open(CWD, root.as_os_str().as_bytes()).map_err(io::Error::from).map_err(Error::io(root))?;
    let mut found: Vec<(Size, Around)> = paths.iter().map(|_| Default::default()).collect();
    let mut tasks = Vec::new();
    for (of, path) in paths.iter().enumerate() {
        let source = source(root, path);
        // A file that is not there any more, or that nobody can look at, is of no use to a build either.
        let Ok(Some(stat)) = Stat::at(&top, &source) else { continue };
        if stat.kind() == FileType::Directory {
            tasks.push(Task { of, path: path.clone(), source });
        } else if is_file(&stat) {
            found[of].0 = Size { files: 1, bytes: stat.size };
            found[of].1.files.push(Ignored { path: path.clone(), source, stat });
        }
    }
    let seen: Vec<_> = paths.iter().map(|_| (AtomicUsize::new(0), AtomicU64::new(0))).collect();
    let parts = pool::each(tasks, |task, next| {
        let failed = |error: Errno| Error::io(&root.join(Path::new(OsStr::from_bytes(&task.source))))(error.into());
        let part = look_into(&top, &task, of.worktree.habits.composes, next).map_err(failed)?;
        let bytes = part.files.iter().map(|it| it.stat.size).sum();
        let files = seen[task.of].0.fetch_add(part.files.len(), Ordering::Relaxed) + part.files.len();
        if files > most.files || seen[task.of].1.fetch_add(bytes, Ordering::Relaxed) + bytes > most.bytes {
            // It is too much already, and nobody needs to know by how much.
            next.clear();
        }
        Ok((task.of, Size { files: part.files.len(), bytes }, part))
    })?;
    for (of, size, part) in parts {
        let (total, whole) = &mut found[of];
        *total = Size { files: total.files + size.files, bytes: total.bytes + size.bytes };
        whole.files.extend(part.files);
        whole.empty.extend(part.empty);
    }

    let mut all = Around::default();
    let mut total = Size::default();
    let mut order: Vec<_> = found.into_iter().zip(paths).collect();
    order.sort_by_key(|((size, _), _)| *size);
    for ((size, part), path) in order {
        let with_it = Size { files: total.files + size.files, bytes: total.bytes + size.bytes };
        if with_it.files > most.files || with_it.bytes > most.bytes {
            all.too_large.push(path.clone());
            continue;
        }
        total = with_it;
        all.files.extend(part.files);
        all.empty.extend(part.empty);
    }
    all.files.sort_by(|one, other| one.path.cmp(&other.path));
    all.too_large.sort_unstable();
    Ok(all)
}

/// How everything is that Git ignores around some files, except caches and what editors leave, and which folders have
/// nothing in them. It is by path, and what is not plain text in one is escaped.
#[derive(Debug, Clone, Default)]
pub struct LeftOut(BTreeMap<String, How>);

/// How a file is.
#[derive(Debug, Clone)]
struct How {
    /// Its size and its time.
    looks: String,
    /// What is in it, if there is little to read. Then a copy of it in another worktree is the same.
    content: Option<Id>,
}

impl How {
    fn is_like(&self, other: &Self) -> bool {
        let contents = self.content.zip(other.content);
        contents.map_or_else(|| self.looks == other.looks, |(one, other)| one == other)
    }
}

impl LeftOut {
    pub(crate) fn read(root: &Path, around: &Around) -> Self {
        let whole = |path: &[u8]| root.join(Path::new(OsStr::from_bytes(path)));
        let files = around.files.iter().filter(|it| !is_noise(&it.path));
        let files: Vec<_> = files.map(|it| (it, looks(it, &whole(&it.source)))).collect();
        let is_little = files.len() <= READ.files && files.iter().map(|(_, (size, _))| size).sum::<u64>() <= READ.bytes;
        let content = |it: &Ignored| Some(blake3::hash(&read::whole(&whole(&it.source)).ok()?).into());
        let files = files
            .into_iter()
            .map(|(it, (_, looks))| (&it.path, How { looks, content: is_little.then(|| content(it)).flatten() }));
        // Nobody looks into those that are too large. What is directly in them is what most tools change.
        let modified = |path: &[u8]| fs::metadata(whole(path)).and_then(|it| it.modified()).ok();
        let others = around.empty.iter().map(|it| (it, "empty".to_owned()));
        let others = others.chain(around.too_large.iter().map(|it| (it, format!("{:?}", modified(it)))));
        let others = others.filter(|(path, _)| !is_noise(path));
        let others = others.map(|(path, looks)| (path, How { looks, content: None }));
        Self(files.chain(others).map(|(path, how)| (path.escape_ascii().to_string(), how)).collect())
    }

    /// The name of all this except some paths, or nothing if there is nothing else.
    pub fn name_without(&self, paths: &BTreeSet<String>) -> Option<Id> {
        let mut rest = self.0.iter().filter(|it| !paths.contains(it.0)).peekable();
        rest.peek()?;
        let mut key = Hasher::new_derive_key("chispa-snapshot: what Git ignores, version 1");
        for (path, How { looks, content }) in rest {
            let how = content.map_or_else(|| looks.clone(), |it| it.to_string());
            key.update(path.as_bytes()).update(&[0]).update(how.as_bytes()).update(&[0]);
        }
        Some(key.finalize().into())
    }

    /// Whether there is anything there.
    pub fn has(&self, path: &str) -> bool {
        self.0.contains_key(path)
    }

    /// The paths that are not as they were before.
    pub fn changed_since(&self, before: &Self) -> BTreeSet<String> {
        let is_same = |path: &String| self.0.get(path).zip(before.0.get(path)).is_some_and(|(it, was)| it.is_like(was));
        self.0.keys().chain(before.0.keys()).filter(|it| !is_same(it)).cloned().collect()
    }
}

/// How much there is to read in a file, and how it looks. What a link leads to can be another one, or be large, and the
/// link stays as it was.
fn looks(it: &Ignored, path: &Path) -> (u64, String) {
    let link = format!("{} {:?}", it.stat.size, it.stat.modified);
    match (it.stat.kind() == FileType::Symlink).then(|| fs::metadata(path)) {
        Some(Ok(behind)) => (behind.len(), format!("{link} {} {:?}", behind.len(), behind.modified().ok())),
        Some(Err(_)) | None => (it.stat.size, link),
    }
}

/// What systems, editors and agents leave. It changes all the time, and nobody builds with it.
fn is_noise(path: &[u8]) -> bool {
    const THEIRS: [&[u8]; 10] = [
        b".DS_Store",
        b".claude",
        b".codex",
        b".crush",
        b".cursor",
        b".gemini",
        b".idea",
        b".specstory",
        b".vscode",
        b".zed",
    ];
    let is_theirs =
        |it: &[u8]| THEIRS.contains(&it) || it.starts_with(b".aider") || it.ends_with(b".swp") || it.ends_with(b"~");
    path.split(|it| *it == b'/').any(is_theirs)
}

/// Where an ignored file really is. If it is a link that leads out of the worktree, as somebody does to have the same
/// `.env` everywhere, it is what the link leads to.
fn source(root: &Path, path: &[u8]) -> Vec<u8> {
    let whole = root.join(Path::new(OsStr::from_bytes(path)));
    let is_link = fs::symlink_metadata(&whole).is_ok_and(|it| it.is_symlink());
    let real = is_link.then(|| fs::canonicalize(whole).ok()).flatten().filter(|it| !it.starts_with(root));
    real.map_or_else(|| path.into(), |it| it.into_os_string().into_vec())
}

fn look_into(top: impl AsFd, task: &Task, composes: bool, next: &mut Vec<Task>) -> rustix::io::Result<Around> {
    let mut part = Around::default();
    let mut dir = match open(top, &task.source) {
        Ok(dir) => Dir::new(dir)?,
        Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP | Errno::ACCESS) => return Ok(part),
        Err(error) => return Err(error),
    };
    let children = children(&mut dir, composes)?;
    let dir = dir.fd()?;
    let has = |name: &[u8]| children.iter().any(|(it, _)| it.eq_ignore_ascii_case(name));
    if is_apart(dir, has) {
        return Ok(part);
    }
    if children.is_empty() {
        part.empty.push(task.path.clone());
    }
    for (name, kind) in children.iter().filter(|(name, kind)| !is_target(name, *kind, has)) {
        let below = |path: &[u8]| [path, b"/", name].concat();
        let (path, source) = (below(&task.path), below(&task.source));
        if *kind == FileType::Directory {
            next.push(Task { of: task.of, path, source });
        } else if let Some(stat) = Stat::at(dir, name)?.filter(is_file) {
            part.files.push(Ignored { path, source, stat });
        }
    }
    Ok(part)
}

/// A socket or a pipe cannot be copied.
fn is_file(stat: &Stat) -> bool {
    matches!(stat.kind(), FileType::RegularFile | FileType::Symlink)
}

/// Where a link has to lead in the copy, so that it leads to the copy and not to the original.
pub(crate) fn translate(root: &Path, copy: &Path, path: &Path, target: &Path) -> PathBuf {
    let dir = path.parent().unwrap_or(path);
    if target.is_relative() && inside(&dir.join(target)).is_some() {
        return target.into();
    }
    let whole = plain(&root.join(dir).join(target));
    let real = fs::canonicalize(&whole);
    match real.as_ref().unwrap_or(&whole).strip_prefix(root) {
        Ok(inside) => copy.join(inside),
        Err(_) => whole,
    }
}
