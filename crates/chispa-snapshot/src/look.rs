//! Looks at a directory: which files count, and what the system says of each.
//!
//! Those in the index count, and those that Git would offer to add. No source is read here.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read};
use std::ops::Range;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustix::fs::{CWD, Dir, FileType, Mode, OFlags, openat};
use rustix::io::Errno;

use crate::index::{Index, SUBMODULE};
use crate::rules::Rules;
use crate::stat::Stat;
use crate::{Error, pool};

/// What Git's configuration says about names, and about the files that it ignores.
#[derive(Debug, Clone, Default)]
pub(crate) struct Habits {
    /// Ignore files for the whole worktree. The last one decides first.
    pub excludes: Vec<PathBuf>,
    /// Whether `Target` in an ignore file is also `target`.
    pub any_case: bool,
    /// Whether accents are written in one part, however the disk has them.
    pub composes: bool,
}

/// What counts in a directory, and what the system says of it.
#[derive(Debug, Default)]
pub(crate) struct Look {
    /// For each entry of the index, what is on disk.
    pub tracked: Vec<Option<Stat>>,
    /// Entries of the index that are submodules, and have a repository on disk.
    pub submodules: Vec<usize>,
    /// Files that count and are not in the index.
    pub others: Vec<Other>,
    /// What does not count, though a build may read it.
    pub left_out: Vec<Vec<u8>>,
    /// Everything that Git ignores. A directory stands for all that is in it.
    pub ignored: Vec<Vec<u8>>,
    /// Every `.gitattributes`.
    pub attributes: Vec<Vec<u8>>,
    /// Directories with nothing in them.
    pub empty: Vec<Vec<u8>>,
}

/// A file that counts and is not in the index.
#[derive(Debug)]
pub(crate) struct Other {
    pub path: Vec<u8>,
    pub stat: Stat,
    /// Git ignores it, and it counts because builds obey it.
    pub ignored: bool,
}

/// Looks at everything below a directory, with several threads.
pub(crate) fn look(root: &Path, index: &Index, habits: &Habits) -> Result<Look, Error> {
    let top = open(CWD, root.as_os_str().as_bytes()).map_err(io::Error::from).map_err(Error::io(root))?;
    let mut rules = Arc::default();
    for file in &habits.excludes {
        match fs::read(file) {
            Ok(text) => rules = Arc::new(Rules::read(&text, 0, rules)),
            Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {}
            Err(error) => return Err(Error::io(file)(error)),
        }
    }
    let looking = Looking { top, index, habits };
    let start =
        Directory { path: Vec::new(), entries: 0..index.entries.len(), rules, ignored: false, is_target: false };
    let parts = pool::each(vec![start], |at, next| {
        let path = || root.join(OsStr::from_bytes(&at.path));
        looking.directory(&at, next).map_err(|error| Error::io(&path())(error.into()))
    })?;

    let mut look = Look { tracked: vec![None; index.entries.len()], ..Look::default() };
    for (tracked, part) in parts {
        for (entry, stat) in tracked {
            look.tracked[entry] = Some(stat);
        }
        look.submodules.extend(part.submodules);
        look.others.extend(part.others);
        look.left_out.extend(part.left_out);
        look.ignored.extend(part.ignored);
        look.attributes.extend(part.attributes);
        look.empty.extend(part.empty);
    }
    look.others.sort_unstable_by(|one, other| one.path.cmp(&other.path));
    Ok(look)
}

/// A directory to look at.
struct Directory {
    /// From the top, with a slash at the end.
    path: Vec<u8>,
    /// What the index has below it.
    entries: Range<usize>,
    rules: Arc<Rules>,
    ignored: bool,
    /// Whether it is a directory where Cargo builds, or below one.
    is_target: bool,
}

impl Directory {
    /// Whether Git knows of nothing in it.
    fn is_new(&self) -> bool {
        !self.path.is_empty() && self.entries.is_empty()
    }

    fn name(&self) -> Vec<u8> {
        self.path[..self.path.len().saturating_sub(1)].into()
    }
}

/// What the system says of some entries of the index, and the rest of what a directory has.
type Part = (Vec<(usize, Stat)>, Look);

struct Looking<'a> {
    top: OwnedFd,
    index: &'a Index,
    habits: &'a Habits,
}

impl Looking<'_> {
    /// Looks at one directory, and says which ones come next.
    fn directory(&self, at: &Directory, next: &mut Vec<Directory>) -> rustix::io::Result<Part> {
        let (mut tracked, mut part) = Part::default();
        let mut dir = match open(&self.top, if at.path.is_empty() { b"." } else { &at.path }) {
            Ok(dir) => Dir::new(dir)?,
            // It went away, or something else took its place, after we saw it.
            Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) if !at.path.is_empty() => return Ok((tracked, part)),
            // A build cannot read it either.
            Err(Errno::ACCESS) if at.is_new() => {
                part.left_out.push(at.name());
                return Ok((tracked, part));
            }
            Err(error) => return Err(error),
        };
        let children = children(&mut dir, self.habits.composes)?;
        let dir = dir.fd()?;
        let has = |name: &[u8]| children.iter().any(|(it, _)| it.eq_ignore_ascii_case(name));
        if children.is_empty() {
            part.empty.push(at.name());
        }
        if at.is_new() && is_apart(dir, has) {
            part.left_out.push(at.name());
            return Ok((tracked, part));
        }
        let mut rules = Arc::clone(&at.rules);
        if has(b".gitignore")
            && let Ok(text) = read(dir, b".gitignore")
        {
            rules = Arc::new(Rules::read(&text, at.path.len(), rules));
        }

        for (name, kind) in &children {
            let kind = *kind;
            if name == b".git" || self.habits.any_case && name.eq_ignore_ascii_case(b".git") {
                continue;
            }
            let path = [&at.path[..], name].concat();
            let entry = self.index.find(&at.entries, &path);
            let is_directory = kind == FileType::Directory;
            let ignored = at.ignored || rules.ignore(&path, is_directory, self.habits.any_case);
            let is_target = at.is_target || is_target(name, kind, has);
            let is_known = || entry.is_some() || !self.index.under(&at.entries, &[&path[..], b"/"].concat()).is_empty();
            if is_target && !is_known() {
                part.left_out.extend((!ignored).then_some(path));
                continue;
            }
            if is_directory {
                if let Some(entry) = entry.filter(|it| self.index.entries[*it].mode == SUBMODULE)
                    && let Some(stat) = Stat::at(dir, name)?
                {
                    tracked.push((entry, stat));
                    if is_repository(dir, name) {
                        part.submodules.push(entry);
                        continue;
                    }
                }
                let path = [&path[..], b"/"].concat();
                let entries = self.index.under(&at.entries, &path);
                if !ignored || !entries.is_empty() || name.eq_ignore_ascii_case(b".cargo") {
                    next.push(Directory { path, entries, rules: Arc::clone(&rules), ignored, is_target });
                } else {
                    part.ignored.push(path[..path.len() - 1].into());
                }
            } else if matches!(kind, FileType::RegularFile | FileType::Symlink) {
                if name.eq_ignore_ascii_case(b".gitattributes") {
                    part.attributes.push(path.clone());
                }
                if let Some(entry) = entry {
                    tracked.extend(Stat::at(dir, name)?.map(|it| (entry, it)));
                } else if !ignored || is_obeyed(&at.path, name) {
                    part.others.extend(Stat::at(dir, name)?.map(|stat| Other { path, stat, ignored }));
                } else {
                    if !at.ignored && is_often_read(name) {
                        part.left_out.push(path.clone());
                    }
                    part.ignored.push(path);
                }
            }
        }
        Ok((tracked, part))
    }
}

/// Whether a directory with these files is not part of the work in this one. Another repository is somebody else's
/// work, and what is a cache, as Cargo's target directory, changes with every build.
pub(crate) fn is_apart(dir: BorrowedFd, has: impl Fn(&[u8]) -> bool) -> bool {
    // Cargo says that a target directory is a cache only if it created the directory.
    has(b"CACHEDIR.TAG") || has(b".rustc_info.json") || has(b".git") && is_repository(dir, b".")
}

/// Whether Cargo builds here if nobody says anything else. If somebody made it before Cargo did, or put a link there,
/// nothing says that it is a cache. In a copy Cargo builds here too, and must not find what another compiler made.
pub(crate) fn is_target(name: &[u8], kind: FileType, has: impl Fn(&[u8]) -> bool) -> bool {
    name.eq_ignore_ascii_case(b"target") && kind != FileType::RegularFile && has(b"Cargo.toml")
}

/// Files that Cargo and rustup obey. They count even if Git ignores them, because they decide what is built. The
/// configuration of Cargo may include others, and they are usually next to it. Many disks do not mind capital letters.
fn is_obeyed(directory: &[u8], name: &[u8]) -> bool {
    let (directory, name) = (directory.to_ascii_lowercase(), name.to_ascii_lowercase());
    let is_cargo = directory == b".cargo/" || directory.ends_with(b"/.cargo/");
    matches!(&name[..], b"cargo.lock" | b"rust-toolchain" | b"rust-toolchain.toml")
        || is_cargo && (name == b"config" || name.ends_with(b".toml"))
}

/// Files that builds and tests often read. If Git ignores them, somebody should know.
fn is_often_read(name: &[u8]) -> bool {
    let extension = name.iter().rposition(|it| *it == b'.').map_or(&b""[..], |dot| &name[dot + 1..]);
    name.starts_with(b".env") || matches!(extension, b"rs" | b"toml" | b"db" | b"sqlite" | b"sqlite3")
}

/// Whether there is a repository there, as Git sees it.
fn is_repository(dir: BorrowedFd, at: &[u8]) -> bool {
    let is_git = |path: &[u8]| matches!(Stat::at(dir, &[path, b"/HEAD"].concat()), Ok(Some(_)));
    let git = [at, b"/.git"].concat();
    let elsewhere = || {
        // In a submodule and in a linked worktree, a file says where it is.
        let text = read(dir, &git).ok()?;
        let path = text.strip_prefix(b"gitdir: ")?.trim_ascii_end();
        Some(if path.starts_with(b"/") { path.into() } else { [at, b"/", path].concat() })
    };
    is_git(&git) || elsewhere().is_some_and(|it| is_git(&it))
}

/// Writes the accents of a name in one part. A Mac finds the file by both names.
#[cfg(target_os = "macos")]
fn compose(name: &mut Vec<u8>) {
    use unicode_normalization::UnicodeNormalization;

    if let Ok(text) = str::from_utf8(name)
        && !text.is_ascii()
    {
        *name = text.nfc().collect::<String>().into();
    }
}

#[cfg(not(target_os = "macos"))]
fn compose(_name: &mut Vec<u8>) {}

/// What a directory has. If it composes, accents are written in one part, however the disk has them.
pub(crate) fn children(dir: &mut Dir, composes: bool) -> rustix::io::Result<Vec<(Vec<u8>, FileType)>> {
    let mut children = Vec::new();
    while let Some(child) = dir.read() {
        let child = child?;
        let name = child.file_name().to_bytes();
        let mut kind = child.file_type();
        // Not every file system says it here.
        if kind == FileType::Unknown {
            kind = Stat::at(dir.fd()?, name)?.map_or(kind, |it| it.kind());
        }
        if name != b"." && name != b".." {
            children.push((name.into(), kind));
        }
    }
    if composes {
        children.iter_mut().for_each(|(name, _)| compose(name));
    }
    Ok(children)
}

/// Opens a directory, unless its last name is a link.
pub(crate) fn open(from: impl AsFd, path: &[u8]) -> rustix::io::Result<OwnedFd> {
    // With a slash at the end, the system would follow the link.
    let path = if path.len() > 1 { path.strip_suffix(b"/").unwrap_or(path) } else { path };
    openat(from, path, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())
}

fn read(dir: BorrowedFd, path: &[u8]) -> io::Result<Vec<u8>> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let mut text = Vec::new();
    File::from(openat(dir, path, flags, Mode::empty())?).read_to_end(&mut text)?;
    Ok(text)
}
