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

use rustix::fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, fstat, openat, statat};
use rustix::io::Errno;

use crate::error::is_for_good;
use crate::index::{Index, SUBMODULE};
use crate::rules::Rules;
use crate::stat::Stat;
use crate::{Error, Worktree, pool};

/// How a file starts that says where the repository of its folder is.
pub(crate) const GITDIR: &[u8] = b"gitdir: ";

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
    /// Where nobody looks: caches, other worktrees of the same repository, and what is closed to us.
    pub left_out: Vec<Vec<u8>>,
    /// Everything that Git ignores, and other repositories. A directory stands for all that is in it, except in a copy,
    /// where this is about each file.
    pub ignored: Vec<Vec<u8>>,
    /// Every `.gitattributes`.
    pub attributes: Vec<Vec<u8>>,
    /// Directories with nothing in them.
    pub empty: Vec<Vec<u8>>,
    /// The directories of this repository where a file would count, as they were before anybody looked into them.
    pub folders: Vec<(Vec<u8>, Stat)>,
}

/// A file that counts and is not in the index.
#[derive(Debug)]
pub(crate) struct Other {
    pub path: Vec<u8>,
    pub stat: Stat,
    /// Git ignores it, and it counts because builds obey it.
    pub ignored: bool,
}

/// Looks at everything below the top of a worktree, or of a copy of it, with several threads.
pub(crate) fn look(root: &Path, index: &Index, of: &Worktree) -> Result<Look, Error> {
    let top = open(CWD, root.as_os_str().as_bytes()).map_err(io::Error::from).map_err(Error::io(root))?;
    let mut rules = Arc::default();
    for file in &of.habits.excludes {
        match fs::read(file) {
            Ok(text) => rules = Arc::new(Rules::read(&text, 0, rules)),
            Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {}
            Err(error) => return Err(Error::io(file)(error)),
        }
    }
    let looking = Looking { top, index, of, is_copy: root != of.root() };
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
        look.folders.extend(part.folders);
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
    of: &'a Worktree,
    /// There the files of another repository are files like all the others, and somebody wants to know each one that
    /// Git ignores.
    is_copy: bool,
}

impl Looking<'_> {
    /// Looks at one directory, and says which ones come next.
    fn directory(&self, at: &Directory, next: &mut Vec<Directory>) -> rustix::io::Result<Part> {
        let mut part = Look::default();
        let mut dir = match open(&self.top, if at.path.is_empty() { b"." } else { &at.path }) {
            Ok(dir) => Dir::new(dir)?,
            // It went away, or something else took its place, after we saw it.
            Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) if !at.path.is_empty() => return Ok(Part::default()),
            // A build cannot read it either.
            Err(Errno::ACCESS) if at.is_new() => {
                part.left_out.push(at.name());
                return Ok((Vec::new(), part));
            }
            Err(error) => return Err(error),
        };
        let before = fstat(dir.fd()?)?;
        let children = children(&mut dir, self.of.habits.composes)?;
        let dir = dir.fd()?;
        let has = |name: &[u8]| children.iter().any(|(it, _)| it.eq_ignore_ascii_case(name));
        if children.is_empty() {
            part.empty.push(at.name());
        }
        if at.is_new() && is_apart(dir, has, self.of)? {
            part.left_out.push(at.name());
            return Ok((Vec::new(), part));
        }
        // For Git all of it is one thing, and it never says what is in it. A build can read that all the same.
        if at.is_new() && !self.is_copy && has(b".git") && is_repository(dir, b".")? {
            part.ignored.push(at.name());
            return Ok((Vec::new(), part));
        }
        // Somebody may keep something of their own where Cargo builds in a copy, and then all of that is no cache.
        let is_target = at.is_target || self.is_copy && has(b".rustc_info.json");
        // Where Cargo builds, something comes and goes each time.
        if !is_target {
            part.folders.push((at.name(), before.into()));
        }
        let mut rules = Arc::clone(&at.rules);
        if has(b".gitignore")
            && let Some(text) = read(dir, b".gitignore")?
        {
            rules = Arc::new(Rules::read(&text, at.path.len(), rules));
        }
        let mut visit = Visit { looking: self, at, dir, is_target, rules, tracked: Vec::new(), part, next };
        for (name, kind) in &children {
            visit.child(name, *kind, has)?;
        }
        Ok((visit.tracked, visit.part))
    }
}

/// The directory that we are in.
struct Visit<'a> {
    looking: &'a Looking<'a>,
    at: &'a Directory,
    dir: BorrowedFd<'a>,
    /// Whether Cargo builds here, or above.
    is_target: bool,
    /// Those that apply here, with its own.
    rules: Arc<Rules>,
    tracked: Vec<(usize, Stat)>,
    part: Look,
    next: &'a mut Vec<Directory>,
}

/// Something that it has.
struct Child<'a> {
    name: &'a [u8],
    /// From the top.
    path: Vec<u8>,
    /// Which one of the index it is.
    entry: Option<usize>,
    ignored: bool,
    is_target: bool,
}

impl Visit<'_> {
    fn child(&mut self, name: &[u8], kind: FileType, has: impl Fn(&[u8]) -> bool) -> rustix::io::Result<()> {
        let (at, Looking { index, of, is_copy, .. }) = (self.at, self.looking);
        let any_case = of.habits.any_case;
        let is_git = name == b".git" || any_case && name.eq_ignore_ascii_case(b".git");
        if is_git && (at.path.is_empty() || !is_copy) {
            return Ok(());
        }
        let path = [&at.path[..], name].concat();
        let entry = index.find(&at.entries, &path);
        let ignored = at.ignored || self.rules.ignore(&path, kind == FileType::Directory, any_case);
        let is_target = self.is_target || is_target(name, kind, has);
        let is_known = || entry.is_some() || !index.under(&at.entries, &[&path[..], b"/"].concat()).is_empty();
        if is_target && !is_known() {
            self.part.left_out.extend((!ignored).then_some(path));
            return Ok(());
        }
        let child = Child { name, path, entry, ignored, is_target };
        match kind {
            FileType::Directory => self.directory(child),
            FileType::RegularFile | FileType::Symlink => self.file(child),
            // Git never says that there is a pipe or a socket.
            _ => {
                self.part.ignored.extend((*is_copy && child.entry.is_none()).then_some(child.path));
                Ok(())
            }
        }
    }

    fn directory(&mut self, child: Child) -> rustix::io::Result<()> {
        let (Looking { index, is_copy, .. }, Child { name, path, entry, ignored, is_target }) = (self.looking, child);
        if let Some(entry) = entry.filter(|it| index.entries[*it].mode == SUBMODULE)
            && let Some(stat) = Stat::at(self.dir, name)?
        {
            self.tracked.push((entry, stat));
            if is_repository(self.dir, name)? {
                self.part.submodules.push(entry);
                return Ok(());
            }
        }
        let below = [&path[..], b"/"].concat();
        let entries = index.under(&self.at.entries, &below);
        if !ignored || !entries.is_empty() || *is_copy || name.eq_ignore_ascii_case(b".cargo") {
            self.next.push(Directory { path: below, entries, rules: Arc::clone(&self.rules), ignored, is_target });
        } else {
            self.part.ignored.push(path);
        }
        Ok(())
    }

    fn file(&mut self, child: Child) -> rustix::io::Result<()> {
        let Child { name, path, entry, ignored, .. } = child;
        if name.eq_ignore_ascii_case(b".gitattributes") {
            self.part.attributes.push(path.clone());
        }
        if let Some(entry) = entry {
            self.tracked.extend(Stat::at(self.dir, name)?.map(|it| (entry, it)));
        } else if !ignored || is_obeyed(&self.at.path, name) {
            self.part.others.extend(Stat::at(self.dir, name)?.map(|stat| Other { path, stat, ignored }));
        } else {
            self.part.ignored.push(path);
        }
        Ok(())
    }
}

/// Whether a directory with these files is not part of the work in this one. What is a cache, as Cargo's target
/// directory, changes with every build, and in another worktree of the same repository somebody does something else.
pub(crate) fn is_apart(dir: BorrowedFd, has: impl Fn(&[u8]) -> bool, of: &Worktree) -> rustix::io::Result<bool> {
    // Cargo says that a target directory is a cache only if it created the directory.
    Ok(has(b"CACHEDIR.TAG") || has(b".rustc_info.json") || has(b".git") && is_worktree_of(dir, of.repository())?)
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

/// Whether there is a repository there, as Git sees it.
pub(crate) fn is_repository(dir: BorrowedFd, at: &[u8]) -> rustix::io::Result<bool> {
    Ok(git_folder(dir, at)?.is_some())
}

/// Where Git keeps what it knows of the files that are there, if that is a repository.
fn git_folder(dir: BorrowedFd, at: &[u8]) -> rustix::io::Result<Option<Vec<u8>>> {
    let has_head = |path: &[u8]| there(Stat::at(dir, &[path, b"/HEAD"].concat()));
    let git = [at, b"/.git"].concat();
    if has_head(&git)?.flatten().is_some() {
        return Ok(Some(git));
    }
    // In a submodule and in a linked worktree, a file says where it is.
    let text = read(dir, &git)?.unwrap_or_default();
    let Some(path) = text.strip_prefix(GITDIR).map(<[u8]>::trim_ascii_end) else { return Ok(None) };
    let elsewhere = seen_from(at, path);
    Ok(has_head(&elsewhere)?.flatten().map(|_| elsewhere))
}

/// Whether a directory is a worktree of this repository.
fn is_worktree_of(dir: BorrowedFd, repository: &Path) -> rustix::io::Result<bool> {
    let Some(git) = git_folder(dir, b".")? else { return Ok(false) };
    // What all the worktrees share is there, unless a file says that it is somewhere else.
    let shared = read(dir, &[&git[..], b"/commondir"].concat())?.unwrap_or_else(|| b".".into());
    let shared = seen_from(&git, shared.trim_ascii_end());
    let which =
        |path: &[u8]| there(statat(dir, path, AtFlags::empty())).map(|found| found.map(|it| (it.st_dev, it.st_ino)));
    let theirs = which(&shared)?;
    Ok(theirs.is_some() && theirs == which(repository.as_os_str().as_bytes())?)
}

/// A path that something in a directory says, for whoever is where the path of the directory starts.
fn seen_from(directory: &[u8], path: &[u8]) -> Vec<u8> {
    if path.starts_with(b"/") { path.into() } else { [directory, b"/", path].concat() }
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

/// What a file says, unless Git could not read it either: it is not there, it is a link, or it is not for us.
fn read(dir: BorrowedFd, path: &[u8]) -> rustix::io::Result<Option<Vec<u8>>> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let Some(file) = there(openat(dir, path, flags, Mode::empty()))? else { return Ok(None) };
    let mut text = Vec::new();
    let read = File::from(file).read_to_end(&mut text);
    there(read.map(|_| text).map_err(|error| Errno::from_io_error(&error).unwrap_or(Errno::IO)))
}

/// The same as [`error::there`](crate::error::there), before anybody knows where that is.
fn there<T>(found: rustix::io::Result<T>) -> rustix::io::Result<Option<T>> {
    match found {
        Err(error) if is_for_good(&error.into()) => Ok(None),
        found => found.map(Some),
    }
}
