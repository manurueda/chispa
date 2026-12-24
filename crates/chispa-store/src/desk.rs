//! What the tests of this crate share.

use std::fs::{self, File, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tempfile::TempDir;

use crate::{Digest, Store};

/// A store and a place for files outside it.
pub(crate) struct Desk {
    pub(crate) dir: TempDir,
    pub(crate) store: Store,
}

impl Desk {
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store")).unwrap();
        Self { dir, store }
    }

    /// The same store, as another process would see it.
    pub(crate) fn reopened(&self) -> Store {
        Store::open(&self.root()).unwrap()
    }

    pub(crate) fn root(&self) -> PathBuf {
        self.dir.path().join("store")
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub(crate) fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// Stores some bytes that nobody has outside.
    pub(crate) fn put(&self, bytes: &[u8]) -> Digest {
        let source = self.file("source", bytes);
        let blob = self.store.put(&source).unwrap();
        fs::remove_file(source).unwrap();
        blob
    }

    pub(crate) fn blob(&self, digest: &Digest) -> PathBuf {
        self.in_shelf("blobs", digest)
    }

    pub(crate) fn records(&self, key: &Digest) -> PathBuf {
        self.in_shelf("records", key)
    }

    /// Stores some bytes and a record that needs them, both used for the last time this many hours ago.
    pub(crate) fn result(&self, key: &str, bytes: &[u8], hours: u64) -> (Digest, Digest) {
        let (key, blob) = (Digest::of(key.as_bytes()), self.put(bytes));
        self.store.record(&key, &hours, &[blob]).unwrap();
        age(&self.blob(&blob), hours);
        age(&self.records(&key), hours);
        (key, blob)
    }

    /// Whether another process gets an answer to this key, with its blob.
    pub(crate) fn answers(&self, (key, blob): (Digest, Digest)) -> bool {
        let (store, answer) = (self.reopened(), self.path("answer"));
        let is_there = !store.records::<u64>(&key).is_empty() && store.restore(&blob, &answer).unwrap();
        // While somebody has a copy, nothing would come back without the blob.
        let _ = fs::remove_file(answer);
        is_there
    }

    /// How many files were left on their way to somewhere else, inside the store and outside.
    pub(crate) fn left_half_way(&self) -> usize {
        fn count(folder: &Path) -> usize {
            let files = fs::read_dir(folder).unwrap().map(|file| file.unwrap().path());
            files
                .map(
                    |file| {
                        if file.is_dir() { count(&file) } else { file.to_string_lossy().contains("/.chispa-").into() }
                    },
                )
                .sum()
        }
        count(self.dir.path())
    }

    /// Bytes in blobs and records.
    pub(crate) fn size(&self) -> u64 {
        let shelves = ["blobs", "records"].map(|it| fs::read_dir(self.root().join(it)).unwrap());
        let files = shelves.into_iter().flatten().flat_map(|folder| fs::read_dir(folder.unwrap().path()).unwrap());
        files.map(|file| file.unwrap().metadata().unwrap().len()).sum()
    }

    fn in_shelf(&self, shelf: &str, name: &Digest) -> PathBuf {
        let name = name.to_string();
        self.root().join(shelf).join(&name[..2]).join(&name[2..])
    }
}

pub(crate) fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().mode() & 0o777
}

/// Makes a file look as if its last use had been this many hours ago.
pub(crate) fn age(path: &Path, hours: u64) {
    age_by(path, Duration::from_secs(hours * 3600));
}

/// The same for any time.
pub(crate) fn age_by(path: &Path, time: Duration) {
    File::open(path).unwrap().set_modified(SystemTime::now() - time).unwrap();
}

/// Changes a read-only file behind the store's back.
pub(crate) fn damage(path: &Path, change: impl FnOnce(&mut Vec<u8>)) {
    let mut bytes = fs::read(path).unwrap();
    change(&mut bytes);
    fs::set_permissions(path, Permissions::from_mode(0o600)).unwrap();
    fs::write(path, bytes).unwrap();
}
