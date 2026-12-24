//! Files on their way to a place where others will see them.

use std::fs::{self, FileTimes, Permissions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// What the names of unfinished files start with. Nobody looks for them, neither here nor in Cargo.
const PREFIX: &str = ".chispa-";

/// A file under a name that nobody looks for. It is deleted unless it is published.
pub(crate) struct Temp {
    path: PathBuf,
}

impl Temp {
    /// Has `make` create a file in `folder`, under a name that is free.
    pub(crate) fn create(folder: &Path, make: impl Fn(&Path) -> io::Result<()>) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let name = format!("{PREFIX}{}-{}", process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let mut temp = Self { path: folder.join(name) };
            match make(&temp.path) {
                // An earlier process had our number and was killed. That file is not ours to delete.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => temp.path.clear(),
                made => return made.map(|()| temp),
            }
        }
    }

    /// A clone comes with the permissions of the original.
    pub(crate) fn set_mode(&self, mode: u32) -> io::Result<()> {
        fs::set_permissions(&self.path, Permissions::from_mode(mode))
    }

    /// A clone comes with the date of the original.
    pub(crate) fn set_modified(&self, time: SystemTime) -> io::Result<()> {
        fs::set_times(&self.path, FileTimes::new().set_modified(time))
    }

    /// Gives it its real name, in place of whatever had it. Others see the old file or this one.
    pub(crate) fn publish(mut self, to: &Path) -> io::Result<()> {
        fs::rename(&self.path, to)?;
        self.path.clear();
        Ok(())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if !self.path.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Deletes the unfinished files of a folder that nobody has touched since then: those of the dead.
pub(crate) fn sweep(folder: &Path, since: SystemTime) -> io::Result<()> {
    for file in fs::read_dir(folder)? {
        let file = file?;
        if !file.file_name().as_bytes().starts_with(PREFIX.as_bytes()) {
            continue;
        }
        // A clone has the dates of the original. Only this one says when somebody touched the file itself.
        let touched = file.metadata().map(|it| UNIX_EPOCH + Duration::new(it.ctime() as u64, it.ctime_nsec() as u32));
        if touched.is_ok_and(|touched| touched < since) {
            let _ = fs::remove_file(file.path());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;

    fn new(path: &Path) -> io::Result<()> {
        File::create_new(path).map(drop)
    }

    #[test]
    fn it_leaves_alone_what_a_dead_process_with_our_number_left() {
        let folder = tempfile::tempdir().unwrap();
        let first = Temp::create(folder.path(), new).unwrap();
        let name = first.path.file_name().unwrap().to_str().unwrap();
        let (prefix, number) = name.rsplit_once('-').unwrap();
        let number: u64 = number.parse().unwrap();
        let old: Vec<_> = (1..500).map(|n| folder.path().join(format!("{prefix}-{}", number + n))).collect();
        old.iter().for_each(|path| fs::write(path, "old").unwrap());
        let second = Temp::create(folder.path(), new).unwrap();
        assert!(!old.contains(&second.path));
        drop((first, second));
        assert!(old.iter().all(|path| fs::read(path).unwrap() == b"old"));
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), old.len());
    }

    #[test]
    fn half_a_file_is_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let failed = Temp::create(folder.path(), |path| {
            fs::write(path, "half")?;
            Err(io::ErrorKind::StorageFull.into())
        });
        assert!(failed.is_err());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }
}
