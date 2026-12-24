//! Files that are finished before they take their place, so that nobody finds half of one there.

use std::fs::{self, DirBuilder, File};
use std::io::{self, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use rustix::fs::{AtFlags, CWD, OFlags, Timespec, Timestamps, UTIME_NOW, fchmod, fstat, openat, symlinkat, utimensat};

use crate::look::open;
use crate::place::permissions;
use crate::stat::Stat;

/// A directory next to the copy.
pub(crate) struct Incoming {
    dir: OwnedFd,
    next: AtomicUsize,
}

impl Incoming {
    /// Starts with nothing, whatever is left from another time.
    pub fn new(path: &Path) -> io::Result<Self> {
        if fs::symlink_metadata(path).is_ok() {
            fs::remove_dir_all(path)?;
        }
        DirBuilder::new().mode(0o700).create(path)?;
        let dir = open(CWD, path.as_os_str().as_encoded_bytes())?;
        // Cargo believes that what is as old as a build was in it. On a disk that only keeps whole seconds, what comes
        // now could look as old as the last build.
        Stat::from(fstat(&dir)?).settle();
        Ok(Self { dir, next: AtomicUsize::new(0) })
    }

    pub fn dir(&self) -> &OwnedFd {
        &self.dir
    }

    /// A file with the content of another one. It costs nothing where the file system can share it, until one
    /// of them changes.
    pub fn copy(&self, from: &mut File) -> io::Result<String> {
        let name = self.name();
        if !clone(from, &self.dir, &name)? {
            io::copy(from, &mut self.create(&name)?)?;
        }
        Ok(name)
    }

    pub fn write(&self, content: &[u8]) -> io::Result<String> {
        let name = self.name();
        self.create(&name)?.write_all(content)?;
        Ok(name)
    }

    pub fn link(&self, target: &Path) -> io::Result<String> {
        let name = self.name();
        symlinkat(target, &self.dir, &*name)?;
        Ok(name)
    }

    /// Gives a file its permissions and the time of now. A clone comes with the time of the original, and Cargo
    /// would think that nothing has changed.
    pub fn finish(&self, name: &str, mode: u32) -> io::Result<()> {
        let now = Timespec { tv_sec: 0, tv_nsec: UTIME_NOW };
        let file = openat(&self.dir, name, OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC, permissions(0));
        // Nobody may read a file without permissions, and it is still ours to change.
        match file {
            Ok(file) => fchmod(file, permissions(mode))?,
            Err(_) => rustix::fs::chmodat(&self.dir, name, permissions(mode), AtFlags::empty())?,
        }
        let times = Timestamps { last_access: now, last_modification: now };
        Ok(utimensat(&self.dir, name, &times, AtFlags::SYMLINK_NOFOLLOW)?)
    }

    fn name(&self) -> String {
        self.next.fetch_add(1, Ordering::Relaxed).to_string()
    }

    fn create(&self, name: &str) -> io::Result<File> {
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
        Ok(openat(&self.dir, name, flags, permissions(0o600))?.into())
    }
}

/// Shares the content of a file with a new one. Says no if that is not possible here.
#[cfg(target_vendor = "apple")]
fn clone(from: &File, dir: impl AsFd, name: &str) -> io::Result<bool> {
    use rustix::fs::{CloneFlags, fclonefileat};
    use rustix::io::Errno;

    // The clone of a file that its owner has locked is locked too, and nobody could finish it.
    const LOCKED: u32 = 0x0002_0002 | 0x0004_0004;
    if fstat(from)?.st_flags & LOCKED != 0 {
        return Ok(false);
    }
    match fclonefileat(from, dir, name, CloneFlags::empty()) {
        Ok(()) => Ok(true),
        Err(Errno::XDEV | Errno::NOTSUP | Errno::OPNOTSUPP | Errno::INVAL) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// On Linux, the standard library shares it by itself when it copies.
#[cfg(not(target_vendor = "apple"))]
fn clone(_from: &File, _dir: impl AsFd, _name: &str) -> io::Result<bool> {
    Ok(false)
}
