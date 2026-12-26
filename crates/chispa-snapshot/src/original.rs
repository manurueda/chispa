//! Where the files of a copy come from: the worktree if they are still there, or else Git.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use rustix::fs::{CWD, FileType, Mode, OFlags, fstat, openat, readlinkat};
use rustix::io::Errno;

use crate::ignored::translate;
use crate::incoming::Incoming;
use crate::look::open;
use crate::memory::What;
use crate::snapshot::path;
use crate::stat::Stat;
use crate::stored::converted;
use crate::wanted::Wanted;
use crate::{Error, Snapshot, pool, read};

/// How many files Git is asked for at once. What it says is in memory, and in a sparse worktree that could be nearly
/// all of a large repository.
const AT_ONCE: usize = 256;

/// What a copy is made of.
pub(crate) struct Original<'a> {
    of: &'a Snapshot,
    worktree: OwnedFd,
    /// The top directory of the copy, where some links have to lead.
    copy: &'a Path,
}

/// A file that is finished, and waits next to the copy.
pub(crate) struct Ready {
    /// Which of those wanted it is.
    pub at: usize,
    pub name: String,
    pub stat: Stat,
}

impl<'a> Original<'a> {
    pub fn new(of: &'a Snapshot, copy: &'a Path) -> Result<Self, Error> {
        let root = of.worktree.root();
        let worktree = open(CWD, root.as_os_str().as_bytes()).map_err(|error| Error::io(root)(error.into()))?;
        Ok(Self { of, worktree, copy })
    }

    /// Whether a file of the copy says what it has to say, whoever wrote it.
    pub fn is_in(&self, copy: &OwnedFd, it: &Wanted) -> Result<bool, Error> {
        self.says_the_same(copy, it).map_err(at_path(self.copy, it.path))
    }

    fn says_the_same(&self, copy: &OwnedFd, it: &Wanted) -> io::Result<bool> {
        let read = |from: &OwnedFd, path| match read::read(from.as_fd(), path, self.of.worktree.format, None) {
            // Somebody writes it all the time, so it says nothing for long.
            Err(error) if error.kind() == ErrorKind::ResourceBusy => Ok(None),
            now => now,
        };
        let here = match read(copy, it.path) {
            // A test did not want anybody to read it.
            Err(error) if error.kind() == ErrorKind::PermissionDenied => None,
            here => here?,
        };
        let Some((stat, content)) = here else { return Ok(false) };
        let is_link = stat.kind() == FileType::Symlink;
        match (it.what, it.source) {
            (What::Content(expected), _) => Ok(!is_link && content == expected),
            (What::Link(expected), _) => Ok(is_link && content == expected),
            (What::Ignored(original), Some(source)) if original.kind() == FileType::Symlink => {
                let target = self.target(it.path, source)?;
                let expected = target.map(|it| self.of.worktree.format.name_bytes(it.as_os_str().as_bytes()));
                Ok(is_link && expected == Some(content))
            }
            (What::Ignored(original), Some(source)) => {
                let is_same = || io::Result::Ok(read(&self.worktree, source)?.is_some_and(|it| it.1 == content));
                Ok(!is_link && original.size == stat.size && is_same()?)
            }
            _ => Ok(false),
        }
    }

    /// Where an ignored link has to lead in the copy.
    fn target(&self, path: &[u8], source: &[u8]) -> io::Result<Option<PathBuf>> {
        let target = match readlinkat(&self.worktree, source, Vec::new()) {
            Ok(target) => target,
            Err(Errno::NOENT | Errno::NOTDIR | Errno::INVAL) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let (path, target) = (OsStr::from_bytes(path), OsStr::from_bytes(target.as_bytes()));
        Ok(Some(translate(self.of.worktree.root(), self.copy, path.as_ref(), target.as_ref())))
    }

    /// Finishes some of the wanted files in a directory next to the copy. If the content of one is nowhere, it
    /// fails with [`Error::Moved`], or with [`Error::CannotName`] if nobody has seen it on disk either.
    pub fn finish(&self, dir: &Path, wanted: &[Wanted], some: &[usize]) -> Result<Vec<Ready>, Error> {
        if some.is_empty() {
            return Ok(Vec::new());
        }
        let incoming = Incoming::new(dir).map_err(Error::io(dir))?;
        let done = pool::each(some.chunks(16).collect(), |some, _| {
            let mut done = (Vec::new(), Vec::new());
            for at in some {
                let it = &wanted[*at];
                let name = self.take_from_worktree(&incoming, it);
                match name.map_err(at_path(self.of.worktree.root(), it.path))? {
                    Some(name) => done.0.push(ready(&incoming, name, *at, it).map_err(Error::io(dir))?),
                    // What Git ignores may go away at any moment. Then it is not there for a build either.
                    None if it.source.is_some() => {}
                    None => done.1.push(*at),
                }
            }
            Ok(done)
        })?;
        let (finished, elsewhere): (Vec<_>, Vec<_>) = done.into_iter().unzip();
        let mut finished: Vec<_> = finished.into_iter().flatten().collect();
        let mut elsewhere: Vec<_> = elsewhere.into_iter().flatten().collect();
        elsewhere.sort_unstable();

        let mut moved = Vec::new();
        for some in elsewhere.chunks(AT_ONCE) {
            for (at, content) in some.iter().zip(self.take_from_git(wanted, some)?) {
                let it = &wanted[*at];
                let Some(content) = content else {
                    if it.seen.is_none() {
                        return Err(Error::never_fetched(it.path));
                    }
                    moved.push(path(it.path.into()));
                    continue;
                };
                let is_link = matches!(it.what, What::Link(_));
                let target = || Path::new(OsStr::from_bytes(&content));
                let name = if is_link { incoming.link(target()) } else { incoming.write(&content) };
                finished.push(name.and_then(|name| ready(&incoming, name, *at, it)).map_err(Error::io(dir))?);
            }
        }
        if !moved.is_empty() {
            return Err(Error::Moved(moved));
        }
        finished.sort_unstable_by_key(|it| it.at);
        Ok(finished)
    }

    /// Copies a file of the worktree, if it is still the one that is wanted.
    fn take_from_worktree(&self, incoming: &Incoming, it: &Wanted) -> io::Result<Option<String>> {
        let format = self.of.worktree.format;
        let source = it.source.unwrap_or(it.path);
        if let What::Ignored(it_was) = it.what {
            // This is all that we remember of it, so its next change has to show.
            it_was.settle();
        }
        let target = match it.what {
            What::Converted(_) | What::Empty | What::Unknown => return Ok(None),
            What::Link(expected) => {
                let target = readlinkat(&self.worktree, source, Vec::new()).ok();
                let target = target.filter(|it| format.name_bytes(it.as_bytes()) == expected);
                Some(target.map(|it| OsStr::from_bytes(it.as_bytes()).into()))
            }
            What::Ignored(it_was) if it_was.kind() == FileType::Symlink => Some(self.target(it.path, source)?),
            What::Content(_) | What::Ignored(_) => None,
        };
        if let Some(target) = target {
            return target.map(|it: PathBuf| incoming.link(&it)).transpose();
        }
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let mut file = match openat(&self.worktree, source, flags, Mode::empty()) {
            Ok(file) => File::from(file),
            Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP | Errno::ACCESS) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let before = Stat::from(fstat(&file)?);
        if before.kind() != FileType::RegularFile {
            return Ok(None);
        }
        let name = incoming.copy(&mut file)?;
        if let What::Content(expected) = it.what {
            // If the system says what it said when the snapshot was taken, nobody has to read it again.
            let is_same = it.seen == Some(before) && Stat::from(fstat(&file)?) == before;
            let content = || read::read(incoming.dir().as_fd(), name.as_bytes(), format, None);
            if !is_same && content()?.is_none_or(|it| it.1 != expected) {
                return Ok(None);
            }
        }
        Ok(Some(name))
    }

    /// Reads from Git what is not in the worktree as it was, in the same order.
    fn take_from_git(&self, wanted: &[Wanted], some: &[usize]) -> Result<Vec<Option<Vec<u8>>>, Error> {
        let worktree = &self.of.worktree;
        let in_git = |at: &usize| match wanted[*at].what {
            What::Content(name) | What::Link(name) | What::Converted(name) => Some((wanted[*at].path, name)),
            What::Ignored(_) | What::Empty | What::Unknown => None,
        };
        let mut stored = worktree.stored(&some.iter().filter_map(in_git).collect::<Vec<_>>())?.into_iter();
        let one = |at: &usize| match (in_git(at).and_then(|_| stored.next().flatten()), wanted[*at].what) {
            // If Git has it at all.
            (Some(_), What::Converted(name)) => {
                let (owner, inside) = worktree.owner(wanted[*at].path);
                converted(&owner.git, owner.root(), inside, name, owner.format).map(Some)
            }
            (content, _) => Ok(content),
        };
        some.iter().map(one).collect()
    }
}

/// Gives a file its permissions and its time, and says that it is finished.
fn ready(incoming: &Incoming, name: String, at: usize, it: &Wanted) -> io::Result<Ready> {
    let stat = || Stat::at(incoming.dir(), name.as_bytes());
    if stat()?.is_some_and(|it| it.kind() != FileType::Symlink) {
        incoming.finish(&name, it.mode)?;
    }
    let stat = stat()?.ok_or(ErrorKind::NotFound)?;
    Ok(Ready { at, name, stat })
}

pub(crate) fn at_path(root: &Path, path: &[u8]) -> impl FnOnce(io::Error) -> Error + use<> {
    let path = root.join(OsStr::from_bytes(path));
    move |error| Error::io(&path)(error)
}
