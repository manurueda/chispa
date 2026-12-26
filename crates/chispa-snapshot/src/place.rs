//! Changes what is below a directory, and never follows a link out of it.

use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use rustix::fs::{
    AtFlags, CWD, Dir, FileType, Mode, Timespec, Timestamps, UTIME_NOW, chmodat, mkdirat, renameat, unlinkat, utimensat,
};
use rustix::io::{Errno, Result};

use crate::look::{children, open};
use crate::stat::Stat;

/// A directory whose content is ours to change. Every path is relative to it.
#[derive(Debug)]
pub(crate) struct Place {
    top: OwnedFd,
}

impl Place {
    /// Opens a directory, which must not be a link.
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self { top: open(CWD, path.as_os_str().as_encoded_bytes())? })
    }

    pub fn top(&self) -> &OwnedFd {
        &self.top
    }

    /// Opens a directory below, one name at a time, because the system would follow a link in the middle.
    /// If it is to be created, what is in its way is removed.
    pub fn directory(&self, path: &[u8], create: bool) -> Result<Option<OwnedFd>> {
        let mut at = open(&self.top, b".")?;
        for name in path.split(|it| *it == b'/').filter(|it| !it.is_empty()) {
            at = match open(&at, name) {
                Ok(next) => next,
                Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) if !create => return Ok(None),
                Err(error @ (Errno::NOENT | Errno::NOTDIR | Errno::LOOP)) => {
                    if error != Errno::NOENT {
                        unless(Errno::NOENT, unlinkat(&at, name, AtFlags::empty()))?;
                    }
                    // Another thread may be doing the same.
                    unless(Errno::EXIST, mkdirat(&at, name, Mode::RWXU | Mode::RWXG | Mode::RWXO))?;
                    open(&at, name)?
                }
                Err(error) => return Err(error),
            };
        }
        Ok(Some(at))
    }

    /// Moves a finished file to its name in a directory, and removes whatever was there.
    pub fn put(from: impl AsFd, file: &str, dir: impl AsFd, name: &[u8]) -> Result<()> {
        match renameat(&from, file, &dir, name) {
            Err(Errno::ISDIR | Errno::NOTEMPTY | Errno::EXIST) => {
                remove_all(&dir, name)?;
                renameat(from, file, dir, name)
            }
            other => other,
        }
    }

    /// Removes a file, and the directories that this leaves empty. Says whether there was one.
    pub fn remove(&self, path: &[u8]) -> Result<bool> {
        let (dir, name) = split(path);
        let Some(parent) = self.directory(dir, false)? else { return Ok(false) };
        if Stat::at(&parent, name)?.is_none_or(|it| it.kind() == FileType::Directory) {
            return Ok(false);
        }
        // A program that somebody left behind may do the same.
        unless(Errno::NOENT, unlinkat(&parent, name, AtFlags::empty()))?;
        self.remove_empty(dir)?;
        Ok(true)
    }

    /// Removes a directory if there is nothing in it, and then those above it.
    pub fn remove_empty(&self, mut path: &[u8]) -> Result<()> {
        while !path.is_empty() {
            let (dir, name) = split(path);
            let Some(parent) = self.directory(dir, false)? else { return Ok(()) };
            match unlinkat(&parent, name, AtFlags::REMOVEDIR) {
                Ok(()) => path = dir,
                Err(Errno::NOTEMPTY | Errno::EXIST | Errno::NOENT | Errno::NOTDIR) => return Ok(()),
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Gives a file the time of now, as if somebody had just written it.
    pub fn touch(&self, path: &[u8]) -> Result<()> {
        let (dir, name) = split(path);
        let Some(parent) = self.directory(dir, false)? else { return Ok(()) };
        let now = Timespec { tv_sec: 0, tv_nsec: UTIME_NOW };
        let times = Timestamps { last_access: now, last_modification: now };
        unless(Errno::NOENT, utimensat(parent, name, &times, AtFlags::SYMLINK_NOFOLLOW))
    }

    /// Changes the permissions of a file that is there.
    pub fn permit(&self, path: &[u8], mode: u32) -> Result<()> {
        let (dir, name) = split(path);
        let Some(parent) = self.directory(dir, false)? else { return Err(Errno::NOENT) };
        chmodat(parent, name, permissions(mode), AtFlags::empty())
    }
}

/// The last name of a path, and the directory where it is.
pub(crate) fn split(path: &[u8]) -> (&[u8], &[u8]) {
    path.iter().rposition(|it| *it == b'/').map_or((b"", path), |at| (&path[..at], &path[at + 1..]))
}

#[allow(clippy::cast_possible_truncation)]
pub(crate) fn permissions(mode: u32) -> Mode {
    Mode::from_raw_mode((mode & 0o777) as _)
}

/// Removes whatever has this name, with all that is below it.
fn remove_all(dir: impl AsFd, name: &[u8]) -> Result<()> {
    match open(&dir, name) {
        Ok(inside) => {
            let mut listing = Dir::new(inside.try_clone().map_err(|_| Errno::MFILE)?)?;
            for (child, _) in children(&mut listing, false)? {
                remove_all(&inside, &child)?;
            }
            unlinkat(dir, name, AtFlags::REMOVEDIR)
        }
        Err(Errno::NOTDIR | Errno::LOOP) => unlinkat(dir, name, AtFlags::empty()),
        Err(error) => Err(error),
    }
}

/// An error that says that there is nothing to do is not one.
fn unless(expected: Errno, result: Result<()>) -> Result<()> {
    if result == Err(expected) { Ok(()) } else { result }
}
