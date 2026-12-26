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
use std::sync::atomic::{AtomicUsize, Ordering};

use blake3::Hasher;
use rustix::fs::{CWD, Dir, FileType};
use rustix::io::Errno;

use crate::behind::{Behind, Looks, is_theirs, never_changes};
use crate::error::there_or_far;
use crate::look::{GITDIR, children, is_apart, is_target, open};
use crate::paths::{inside, plain};
use crate::stat::Stat;
use crate::{Error, Id, Worktree, pool, read};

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
    pub too_large: Vec<TooLarge>,
    /// Where some of the files really are, if a link leads out of the worktree.
    pub elsewhere: Vec<PathBuf>,
}

/// Something that would be too much with the rest.
#[derive(Debug)]
pub(crate) struct TooLarge {
    pub path: Vec<u8>,
    /// What is in it, if there are not too many files to look at all of them.
    pub whole: Option<Around>,
}

/// A directory to look into.
pub(crate) struct Task {
    /// Which of the paths it belongs to.
    pub of: usize,
    pub path: Vec<u8>,
    pub source: Vec<u8>,
}

/// Looks into everything that Git ignores in a worktree, which is in these `paths`, except caches and other worktrees
/// of its repository. If it is too much, what has the most files is left out.
pub(crate) fn ignored(worktree: &Worktree, paths: &[Vec<u8>], most: Size) -> Result<Around, Error> {
    let root = worktree.root();
    let top = open(CWD, root.as_os_str().as_bytes()).map_err(io::Error::from).map_err(Error::io(root))?;
    let mut found: Vec<Around> = paths.iter().map(|_| Default::default()).collect();
    let mut tasks = Vec::new();
    for (of, path) in paths.iter().enumerate() {
        let source = source(root, path)?;
        // A file that is not there any more, or that nobody can look at, is of no use to a build either.
        let stat = there_or_far(&root.join(OsStr::from_bytes(path)), Stat::at(&top, &source).map_err(Into::into))?;
        let Some(stat) = stat.flatten() else { continue };
        if stat.kind() == FileType::Directory {
            found[of].elsewhere.extend((source != *path).then(|| PathBuf::from(OsStr::from_bytes(&source))));
            tasks.push(Task { of, path: path.clone(), source });
        } else if is_file(&stat) {
            found[of].files.push(Ignored { path: path.clone(), source, stat });
        }
    }
    for (of, part) in walk(worktree, tasks, most.files)? {
        found[of].files.extend(part.files);
        found[of].empty.extend(part.empty);
    }

    let mut all = Around::default();
    let mut total = Size::default();
    let size = |it: &Around| Size { files: it.files.len(), bytes: it.files.iter().map(|it| it.stat.size).sum() };
    let mut order: Vec<_> = found.into_iter().zip(paths).map(|(it, path)| (size(&it), it, path)).collect();
    order.sort_by_key(|(size, ..)| *size);
    for (size, part, path) in order {
        let with_it = Size { files: total.files + size.files, bytes: total.bytes + size.bytes };
        if with_it.files > most.files || with_it.bytes > most.bytes {
            let whole = (size.files <= most.files).then_some(part);
            all.too_large.push(TooLarge { path: path.clone(), whole });
            continue;
        }
        total = with_it;
        all.files.extend(part.files);
        all.empty.extend(part.empty);
        all.elsewhere.extend(part.elsewhere);
    }
    all.files.sort_by(|one, other| one.path.cmp(&other.path));
    all.too_large.sort_by(|one, other| one.path.cmp(&other.path));
    Ok(all)
}

/// Looks into some folders and into everything below them, except caches and other worktrees of the same repository,
/// and says to which path each part of it belongs. When one of the paths has more files than these, that is too much
/// already, and nobody needs to know by how much.
pub(crate) fn walk(of: &Worktree, tasks: Vec<Task>, most: usize) -> Result<Vec<(usize, Around)>, Error> {
    let root = of.root();
    let top = open(CWD, root.as_os_str().as_bytes()).map_err(io::Error::from).map_err(Error::io(root))?;
    let paths = tasks.iter().map(|it| it.of + 1).max().unwrap_or_default();
    let seen: Vec<_> = (0..paths).map(|_| AtomicUsize::new(0)).collect();
    pool::each(tasks, |task, next| {
        let failed = |error: Errno| Error::io(&root.join(Path::new(OsStr::from_bytes(&task.source))))(error.into());
        let part = look_into(&top, &task, of, next).map_err(failed)?;
        if seen[task.of].fetch_add(part.files.len(), Ordering::Relaxed) + part.files.len() > most {
            next.clear();
        }
        Ok((task.of, part))
    })
}

/// How everything is that Git ignores around some files, except caches and what editors leave, and in the repositories
/// that are among them. And which folders have nothing in them, and who may do what with the files themselves, if that
/// is not what Git gives.
#[derive(Debug, Clone, Default)]
pub struct LeftOut {
    /// By path, and what is not plain text in one is escaped.
    all: BTreeMap<String, How>,
    has_more: bool,
}

/// How a file is.
#[derive(Debug, Clone)]
struct How {
    /// Its permissions, its size and its time, or where it leads.
    looks: String,
    /// What is in it with its permissions, if there is little to read. Then a copy of it in another worktree is the
    /// same.
    content: Option<Id>,
}

impl How {
    fn is_like(&self, other: &Self) -> bool {
        let contents = self.content.zip(other.content);
        contents.map_or_else(|| self.looks == other.looks, |(one, other)| one == other)
    }

    fn name(&self) -> String {
        self.content.map_or_else(|| self.looks.clone(), |it| it.to_string())
    }
}

impl LeftOut {
    /// How everything is by now in the paths that Git ignores, and which folders have nothing in them.
    pub(crate) fn look(worktree: &Worktree, paths: &[Vec<u8>], empty: &[Vec<u8>], most: Size) -> Result<Self, Error> {
        let mut around = ignored(worktree, paths, most)?;
        around.empty.extend_from_slice(empty);
        Self::read(worktree, &around, most.files)
    }

    /// Behind the links it looks at no more files than these.
    fn read(of: &Worktree, around: &Around, most: usize) -> Result<Self, Error> {
        let whole = |path: &[u8]| of.root().join(Path::new(OsStr::from_bytes(path)));
        let too_large = || around.too_large.iter().filter(|it| !is_noise(&it.path));
        let large = || too_large().filter_map(|it| it.whole.as_ref());
        let mut behind = Behind::new(of, around.elsewhere.iter().chain(large().flat_map(|it| &it.elsewhere)));
        let mut left_out = Self::default();
        let mut links = Vec::new();

        let files: Vec<_> = around.files.iter().filter(|it| !is_noise(&it.path)).collect();
        let looks = behind.look(&files)?;
        let is_little = files.len() <= READ.files && looks.iter().filter_map(|it| it.bytes).sum::<u64>() <= READ.bytes;
        for (file, looks) in files.into_iter().zip(looks) {
            let place = whole(&file.source);
            let is_read = is_little && looks.bytes.is_some();
            let text = if is_read { there_or_far(&place, read::whole(&place))? } else { None };
            let content = text.map(|it| Hasher::new().update(&looks.mode.to_le_bytes()).update(&it).finalize().into());
            left_out.add(file, looks, content, &mut links);
        }
        let files: Vec<_> = large().flat_map(|it| &it.files).filter(|it| !is_noise(&it.path)).collect();
        let looks = behind.look(&files)?;
        files.into_iter().zip(looks).for_each(|(file, looks)| left_out.add(file, looks, None, &mut links));

        let below = behind.look_below(links, most)?;
        left_out.has_more = below.has_more || too_large().any(|it| it.whole.is_none());
        let empty = around.empty.iter().chain(large().flat_map(|it| &it.empty)).filter(|it| !is_noise(it));
        let empty = empty.map(|it| (it.clone(), "empty".to_owned()));
        let mut others: Vec<_> = below.all.into_iter().chain(empty).collect();
        for it in too_large().filter(|it| it.whole.is_none()) {
            // Nobody looks into it. What is directly in it is what most tools change.
            let dir = whole(&it.path);
            let modified = there_or_far(&dir, fs::metadata(&dir).and_then(|it| it.modified()))?;
            others.push((it.path.clone(), format!("{modified:?}")));
        }
        left_out.all.extend(others.into_iter().map(|(path, looks)| (name(&path), How { looks, content: None })));
        Ok(left_out)
    }

    /// Adds the [unusual](Stat::unusual) permissions of files that Git knows.
    pub(crate) fn with_permissions<'a>(mut self, files: impl Iterator<Item = (&'a [u8], u32)>) -> Self {
        let how = |it: u32| How { looks: format!("{it:o}"), content: None };
        self.all.extend(files.map(|(path, it)| (name(path), how(it))));
        self
    }

    fn add(&mut self, file: &Ignored, looks: Looks, content: Option<Id>, links: &mut Vec<(Vec<u8>, PathBuf)>) {
        links.extend(looks.folder.map(|it| (file.path.clone(), it)));
        self.all.insert(name(&file.path), How { looks: looks.text, content });
    }

    /// The name of all this except some paths, or nothing if there is nothing else.
    pub fn name_without(&self, paths: &BTreeSet<String>) -> Option<Id> {
        let mut rest = self.all.iter().filter(|it| !paths.contains(it.0)).peekable();
        rest.peek()?;
        let mut key = Hasher::new_derive_key("chispa-snapshot: what Git ignores, version 1");
        for (path, how) in rest {
            key.update(path.as_bytes()).update(&[0]).update(how.name().as_bytes()).update(&[0]);
        }
        Some(key.finalize().into())
    }

    /// Whether there is anything there.
    pub fn has(&self, path: &str) -> bool {
        self.all.contains_key(path)
    }

    /// A name for how something there is, or nothing if it is not there.
    pub fn how(&self, path: &str) -> Option<String> {
        self.all.get(path).map(How::name)
    }

    /// Whether there is more than all this, and nobody has looked at it: too many files, or a link to the repository of
    /// somebody else. That can change, and all this stays as it was.
    pub fn has_more(&self) -> bool {
        self.has_more
    }

    /// The paths that are not as they were before.
    pub fn changed_since(&self, before: &Self) -> BTreeSet<String> {
        let is_same =
            |path: &String| self.all.get(path).zip(before.all.get(path)).is_some_and(|(it, was)| it.is_like(was));
        self.all.keys().chain(before.all.keys()).filter(|it| !is_same(it)).cloned().collect()
    }
}

fn name(path: &[u8]) -> String {
    path.escape_ascii().to_string()
}

/// What systems, editors and agents leave. It changes all the time, and nobody builds with it.
pub(crate) fn is_noise(path: &[u8]) -> bool {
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
/// `.env` everywhere, it is what the link leads to. But the link is enough if it leads to somebody else's work, which
/// nobody should copy, or to what is always the same.
fn source(root: &Path, path: &[u8]) -> Result<Vec<u8>, Error> {
    let whole = root.join(Path::new(OsStr::from_bytes(path)));
    let is_link = there_or_far(&whole, fs::symlink_metadata(&whole))?.is_some_and(|it| it.is_symlink());
    let real = if is_link { there_or_far(&whole, fs::canonicalize(&whole))? } else { None };
    Ok(match real {
        Some(it) if !it.starts_with(root) && !never_changes(&it) && !is_theirs(root, &it)? => {
            it.into_os_string().into_vec()
        }
        _ => path.into(),
    })
}

fn look_into(top: impl AsFd, task: &Task, of: &Worktree, next: &mut Vec<Task>) -> rustix::io::Result<Around> {
    let mut part = Around::default();
    let mut dir = match open(top, &task.source) {
        Ok(dir) => Dir::new(dir)?,
        // macOS says the last one of what it does not show to everybody, such as the mail.
        Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP | Errno::ACCESS | Errno::PERM) => return Ok(part),
        Err(error) => return Err(error),
    };
    let children = children(&mut dir, of.habits.composes)?;
    let dir = dir.fd()?;
    let has = |name: &[u8]| children.iter().any(|(it, _)| it.eq_ignore_ascii_case(name));
    if is_apart(dir, has, of)? {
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

/// Whether this says where the repository of its folder is, and that one does not come along to a copy. There Git would
/// take the folder for the one where somebody works, and write in that repository what it sees in the copy.
pub(crate) fn leads_away(root: &Path, file: &Ignored) -> bool {
    let path = Path::new(OsStr::from_bytes(&file.path));
    let place = root.join(OsStr::from_bytes(&file.source));
    let target = match file.stat.kind() {
        _ if !path.ends_with(".git") => None,
        FileType::Symlink => fs::read_link(&place).ok(),
        _ => read::whole(&place).ok().and_then(|it| {
            let target = it.strip_prefix(GITDIR)?.trim_ascii_end();
            Some(OsStr::from_bytes(target).into())
        }),
    };
    let there = target.map(|it| path.parent().unwrap_or(path).join(it));
    // What is at the top of the copy is not the repository.
    there.is_some_and(|it| inside(&it).is_none_or(|it| it.starts_with(".git")))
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
