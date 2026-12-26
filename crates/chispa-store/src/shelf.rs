//! Files with a digest for a name, spread over up to 256 folders. Each one is made when there is something to put in
//! it.

use std::collections::HashMap;
use std::fs::{self, DirBuilder, File, Metadata};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::lock::lock_soon;
use crate::size::own_size;
use crate::{Digest, temp};

/// Uses are remembered in the modification date, and only this often, so that most hits write nothing. Nothing that was
/// used since then can go, whatever the limit is, so it is short.
pub(crate) const REMEMBER_EVERY: Duration = Duration::from_secs(60);

/// A file as somebody saw it. Another file under the same name, or another use, makes it different.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seen {
    inode: u64,
    pub(crate) used: SystemTime,
    pub(crate) size: u64,
}

impl Seen {
    pub(crate) fn of(file: &Metadata) -> io::Result<Self> {
        Ok(Self { inode: file.ino(), used: in_the_past(file.modified()?), size: file.len() })
    }

    /// Whether its last use is too old to say that it is being used, and this one has to be remembered.
    pub(crate) fn is_idle(&self) -> bool {
        self.used.elapsed().is_ok_and(|age| age > REMEMBER_EVERY)
    }
}

/// When something was used, if that can be. Once the clock was ahead, and now nobody knows when that was. It would look
/// as if it were being used until that day, so it is as old as can be, and the next use says when it is.
fn in_the_past(used: SystemTime) -> SystemTime {
    if used > SystemTime::now() + REMEMBER_EVERY { SystemTime::UNIX_EPOCH } else { used }
}

#[derive(Debug)]
pub(crate) struct Shelf {
    root: PathBuf,
}

impl Shelf {
    pub(crate) fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub(crate) fn create(&self) -> io::Result<()> {
        create_folder(&self.root)
    }

    /// The folders that there are, except those that we may not enter. Somebody built with `sudo`, and what that left
    /// is of no use to anybody else.
    fn folders(&self) -> io::Result<Vec<PathBuf>> {
        let entries = fs::read_dir(&self.root)?.map(|it| it.map(|it| it.path()));
        entries.filter(|it| it.as_ref().map_or(true, |it| it.is_dir() && may_enter(it))).collect()
    }

    pub(crate) fn path(&self, name: &Digest) -> PathBuf {
        self.folder(name).join(&name.to_string()[2..])
    }

    fn folder(&self, name: &Digest) -> PathBuf {
        self.root.join(&name.to_string()[..2])
    }

    /// The folder of a file that is going to be there. If somebody has taken the whole store away, there is none.
    pub(crate) fn make_folder(&self, name: &Digest) -> io::Result<PathBuf> {
        let folder = self.folder(name);
        match builder().create(&folder) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
            _ => Ok(folder),
        }
    }

    /// Waits until nobody else changes the files of this folder. Ends when dropped. Readers need no lock.
    pub(crate) fn lock(&self, name: &Digest) -> io::Result<File> {
        lock_soon(File::open(self.make_folder(name)?)?)
    }

    /// Deletes a file, unless somebody replaced or used it after it was `seen`.
    pub(crate) fn remove(&self, name: &Digest, seen: &Seen) -> io::Result<bool> {
        let _alone = self.lock(name)?;
        let is_same = self.is_as(name, seen);
        if is_same {
            fs::remove_file(self.path(name))?;
        }
        Ok(is_same)
    }

    /// Whether a file is still as it was `seen`. Only a lock makes the answer last.
    pub(crate) fn is_as(&self, name: &Digest, seen: &Seen) -> bool {
        fs::metadata(self.path(name)).and_then(|now| Seen::of(&now)).is_ok_and(|now| now == *seen)
    }

    /// Every file in it. Slow: it asks for each one.
    pub(crate) fn list(&self) -> io::Result<HashMap<Digest, Seen>> {
        let mut files = HashMap::new();
        for folder in self.folders()? {
            let first = folder.file_name().unwrap_or_default().to_string_lossy();
            for file in fs::read_dir(&folder)? {
                let file = file?;
                let name = format!("{first}{}", file.file_name().to_string_lossy());
                // It can be gone by now, or be something else: an unfinished file, or one of Finder's.
                if let (Ok(name), Ok(seen)) = (name.parse(), file.metadata().and_then(|it| Seen::of(&it))) {
                    files.insert(name, seen);
                }
            }
        }
        Ok(files)
    }

    /// How many bytes would come back without a file. Nothing if it is gone.
    pub(crate) fn own_size(&self, name: &Digest) -> u64 {
        let path = self.path(name);
        fs::symlink_metadata(&path).map_or(0, |about| own_size(&path, &about))
    }

    /// Deletes the unfinished files that nobody has touched since then.
    pub(crate) fn sweep(&self, since: SystemTime) -> io::Result<()> {
        self.folders()?.iter().try_for_each(|folder| temp::sweep(folder, since))
    }
}

/// Whether we may look into a folder. If anything else is wrong with it, whoever looks will hear of it.
fn may_enter(folder: &Path) -> bool {
    !fs::read_dir(folder).is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
}

/// Creates a folder that only its owner can enter, unless it is there.
pub(crate) fn create_folder(path: &Path) -> io::Result<()> {
    builder().recursive(true).create(path)
}

fn builder() -> DirBuilder {
    let mut builder = DirBuilder::new();
    builder.mode(0o700);
    builder
}
