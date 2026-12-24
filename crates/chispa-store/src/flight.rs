//! One process at a time per key.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::lock::lock;

/// The right to be the only one working on a key. Ends when dropped, or when the process dies.
#[derive(Debug)]
pub struct Flight {
    path: PathBuf,
    /// Being open is what keeps the lock.
    _file: File,
}

impl Flight {
    pub(crate) fn wait(path: PathBuf) -> io::Result<Self> {
        loop {
            if let Some(flight) = Self::with(lock(open(&path)?)?, &path) {
                return Ok(flight);
            }
        }
    }

    fn try_take(path: PathBuf) -> io::Result<Option<Self>> {
        let file = open(&path)?;
        file.try_lock()?;
        Ok(Self::with(file, &path))
    }

    /// None if whoever had the lock before us deleted the file. The next ones to come would create
    /// another one, and not see our lock.
    fn with(locked: File, path: &Path) -> Option<Self> {
        let (ours, there) = (locked.metadata().ok()?, fs::metadata(path).ok()?);
        (ours.ino() == there.ino()).then(|| Self { path: path.to_owned(), _file: locked })
    }
}

fn open(path: &Path) -> io::Result<File> {
    File::options().write(true).create(true).truncate(false).open(path)
}

/// Deletes the files that dead processes left in a folder.
pub(crate) fn sweep(folder: &Path) -> io::Result<()> {
    for file in fs::read_dir(folder)? {
        // Whoever has a flight deletes its file on leaving, and a dead process keeps nobody out.
        drop(Flight::try_take(file?.path()));
    }
    Ok(())
}

impl Drop for Flight {
    fn drop(&mut self) {
        // While we still have the lock. Later it could be the file of somebody else.
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::thread;
    use std::time::Duration;

    use crate::Digest;
    use crate::desk::Desk;

    #[test]
    fn only_one_at_a_time_works_on_a_key() {
        let desk = Desk::new();
        let key = Digest::of(b"key");
        let (inside, turns) = (AtomicUsize::new(0), AtomicUsize::new(0));
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let store = desk.reopened();
                    for _ in 0..50 {
                        let _flight = store.flight(&key).unwrap();
                        assert_eq!(inside.fetch_add(1, SeqCst), 0);
                        thread::sleep(Duration::from_micros(50));
                        inside.fetch_sub(1, SeqCst);
                        turns.fetch_add(1, SeqCst);
                    }
                });
            }
        });
        assert_eq!(turns.into_inner(), 400);
    }

    #[test]
    fn another_key_does_not_wait() {
        let desk = Desk::new();
        let _one = desk.store.flight(&Digest::of(b"one")).unwrap();
        let _two = desk.store.flight(&Digest::of(b"two")).unwrap();
    }

    #[test]
    fn it_takes_over_the_file_of_a_dead_process_and_leaves_none() {
        let desk = Desk::new();
        let key = Digest::of(b"key");
        let flights = desk.root().join("flights");
        fs::write(flights.join(key.to_string()), "").unwrap();
        let flight = desk.store.flight(&key).unwrap();
        assert_eq!(fs::read_dir(&flights).unwrap().count(), 1);
        drop(flight);
        assert_eq!(fs::read_dir(&flights).unwrap().count(), 0);
    }
}
