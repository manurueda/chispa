//! Immutable results shared by every worktree of one user.
//!
//! There is no daemon. Every process works on the files itself, and any of them can be killed at any
//! moment: a file gets its real name only once it is complete, and readers check what they read.
//!
//! ```text
//! format            a link that points to the version of this layout
//! blobs/ab/cdef…    a read-only file named by its content
//! records/ab/cdef…  the records of a key, the newest first
//! flights/abcdef…   a file that whoever is working on a key keeps locked
//! ```
//!
//! An unfinished file is in the folder of the blob or key that it is about, and its name says that it
//! is one. If its process dies, [`Store::trim`] deletes it.
//!
//! The modification date of a blob, or of the records of a key, says when it was used last, give or take a
//! minute. A folder of blobs or records is locked for as long as it takes to change one of its files. Whoever
//! reads needs that lock only to remember that a key was used. If somebody is stopped with one of them, the others do
//! not wait for long: whoever reads goes on without it, and what somebody wanted to keep is not kept.
#![deny(unsafe_code)]

mod blobs;
mod content;
#[cfg(test)]
mod desk;
mod digest;
mod flight;
mod lock;
mod records;
mod shelf;
mod size;
mod sys;
mod temp;
mod trim;

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Serialize;
use serde::de::DeserializeOwned;

use blobs::Blobs;
pub use digest::{Digest, NotADigest};
pub use flight::Flight;
use lock::lock;
use records::{Entry, Records};
use shelf::{Shelf, create_folder};
pub use size::{Size, size_of};
use trim::{IN_USE, Plan};

/// How the files are laid out. A program that lays them out differently uses another number.
const FORMAT: &str = "1";

/// The results that every worktree of one user shares: blobs named by their content, and small
/// records that say under a key which blobs answer it.
#[derive(Debug)]
pub struct Store {
    root: PathBuf,
    blobs: Blobs,
    records: Records,
}

/// What [`Store::trim`] did. What a file shares with its clones outside the store does not count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trimmed {
    /// Bytes deleted.
    pub freed: u64,
    /// Bytes still there.
    pub left: u64,
}

impl Store {
    /// Whether there is a store in a directory, in this format or in another one. If not, what is there is of somebody
    /// else.
    pub fn is_in(root: &Path) -> bool {
        fs::read_link(root.join("format")).is_ok()
    }

    /// Opens the store in a directory, and creates it if it is not there.
    pub fn open(root: &Path) -> io::Result<Self> {
        let blobs = Blobs::new(Shelf::at(root.join("blobs")));
        let records = Records { shelf: Shelf::at(root.join("records")) };
        let store = Self { root: root.to_owned(), blobs, records };
        let format = match fs::read_link(root.join("format")) {
            Err(error) if error.kind() == ErrorKind::NotFound => store.create()?,
            format => format?,
        };
        store.check_that_it_is_private()?;
        if format != Path::new(FORMAT) {
            let message = format!("{} has format {}, and we know {FORMAT}", root.display(), format.display());
            return Err(io::Error::new(ErrorKind::Unsupported, message));
        }
        // Whoever needs room may delete only what takes it. Without its folder nothing would ever be kept again.
        store.create_folders()?;
        Ok(store)
    }

    fn create_folders(&self) -> io::Result<()> {
        self.blobs.shelf.create()?;
        self.records.shelf.create()?;
        create_folder(&self.root.join("flights"))
    }

    /// Creates what is missing and says in which format the store is. Somebody else can be creating it
    /// too, and in another one.
    fn create(&self) -> io::Result<PathBuf> {
        create_folder(&self.root)?;
        self.check_that_nothing_else_is_there()?;
        self.check_that_it_is_private()?;
        self.create_folders()?;
        // The last thing, so that whoever finds a format finds all the rest. It is the target of a link,
        // which appears in one step and is read in another.
        let format = self.root.join("format");
        match symlink(FORMAT, &format) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error),
            _ => fs::read_link(&format),
        }
    }

    /// Whoever clears a cache deletes a store with all that it has. So none begins in a folder of somebody who had it
    /// before us, whatever its name is.
    fn check_that_nothing_else_is_there(&self) -> io::Result<()> {
        // Somebody else can be creating it too. And what begins with a dot is of the system, like what Finder leaves.
        const OURS: [&str; 4] = ["blobs", "records", "flights", "format"];
        for entry in fs::read_dir(&self.root)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if !name.starts_with('.') && !OURS.contains(&&*name) {
                let message = format!("{} has something that is not ours: {name}", self.root.display());
                return Err(io::Error::new(ErrorKind::DirectoryNotEmpty, message));
            }
        }
        Ok(())
    }

    /// Whoever can write here can leave a program for us to run.
    fn check_that_it_is_private(&self) -> io::Result<()> {
        if fs::metadata(&self.root)?.mode() & 0o077 == 0 {
            return Ok(());
        }
        let message = format!("{} is open to other users: it needs mode 700", self.root.display());
        Err(io::Error::new(ErrorKind::PermissionDenied, message))
    }

    /// What was recorded under a key, newest first. Damaged records are skipped. For a minute nobody
    /// deletes the blobs that they need, so there is time to restore them.
    pub fn records<R: DeserializeOwned>(&self, key: &Digest) -> Vec<R> {
        let entries = self.records.read(key).into_iter();
        let records = entries.map(|entry: Entry<R>| {
            for (blob, check) in entry.needs {
                if let Some(check) = check {
                    self.blobs.learn(blob, check);
                }
            }
            entry.record
        });
        records.collect()
    }

    /// Adds a record under a key. The blobs it needs are already in the store. If one is not, nothing is
    /// recorded.
    pub fn record<R: Serialize>(&self, key: &Digest, record: &R, blobs: &[Digest]) -> io::Result<()> {
        self.records.add(key, &self.entry(record, blobs)?)
    }

    fn entry<R>(&self, record: R, blobs: &[Digest]) -> io::Result<Entry<R>> {
        // From now on they are recent, so nobody deletes them before the record is there to need them.
        blobs.iter().try_for_each(|blob| self.blobs.touch(blob))?;
        let needs = blobs.iter().map(|blob| (*blob, self.blobs.check(blob))).collect();
        Ok(Entry { needs, record })
    }

    /// Forgets what was recorded under a key, and records this. The blobs are as for [`Self::record`]. Those that only
    /// the earlier records needed do not stay for long.
    pub fn replace<R: Serialize>(&self, key: &Digest, record: &R, blobs: &[Digest]) -> io::Result<()> {
        self.records.replace(key, &self.entry(record, blobs)?)
    }

    /// Keeps a copy of a file and says what it is called. Without a record that needs it, it does not
    /// stay for long.
    pub fn put(&self, file: &Path) -> io::Result<Digest> {
        self.blobs.put(file)
    }

    /// Puts a verified copy of a blob at `to`, replacing what was there. False if it is missing or damaged.
    /// The copy is a file of its own: writable, as new as if it had just been compiled, and executable if
    /// the original was.
    ///
    /// A record counts as used when all its blobs are restored.
    pub fn restore(&self, blob: &Digest, to: &Path) -> io::Result<bool> {
        self.blobs.restore(blob, to)
    }

    /// Waits until nobody else works on this key. Ends when dropped, or when the process dies.
    /// Whoever has a flight and asks for it again waits forever.
    pub fn flight(&self, key: &Digest) -> io::Result<Flight> {
        Flight::wait(self.root.join("flights").join(key.to_string()))
    }

    /// Deletes what was used longest ago until the store fits in `limit` bytes. What was used in the
    /// last two minutes stays, even if it does not fit. It looks at every file, so it is slow.
    ///
    /// On a Mac a file and its copies share their blocks. What somebody else has too does not count, because the disk
    /// gets nothing back for it, and it stays. When they delete theirs it counts from then on.
    pub fn trim(&self, limit: u64) -> io::Result<Trimmed> {
        self.trim_since(limit, SystemTime::now() - IN_USE)
    }

    fn trim_since(&self, limit: u64, in_use_since: SystemTime) -> io::Result<Trimmed> {
        let _alone = lock(File::open(&self.root)?)?;
        flight::sweep(&self.root.join("flights"))?;
        self.blobs.shelf.sweep(in_use_since)?;
        self.records.shelf.sweep(in_use_since)?;
        let plan = Plan::new(&self.blobs, &self.records, limit, in_use_since)?;
        Ok(plan.carry_out(&self.blobs, &self.records))
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::desk::{Desk, mode};

    #[test]
    fn it_opens_again_but_not_with_another_format() {
        let desk = Desk::new();
        let digest = desk.put(b"rlib");
        assert!(desk.reopened().restore(&digest, &desk.path("out")).unwrap());
        assert!(Store::is_in(&desk.root()) && !Store::is_in(desk.dir.path()));
        fs::remove_file(desk.root().join("format")).unwrap();
        std::os::unix::fs::symlink("99", desk.root().join("format")).unwrap();
        assert!(Store::is_in(&desk.root()));
        let refused = Store::open(&desk.root()).expect_err("a newer program wrote it");
        assert_eq!(refused.kind(), io::ErrorKind::Unsupported);
        assert!(refused.to_string().contains("99"), "{refused}");
    }

    /// To make them all takes a tenth of a second, and whoever tries a project waits for it.
    #[test]
    fn a_new_one_has_only_the_folders_that_it_needs() {
        let desk = Desk::new();
        let folders = |path: &str| {
            let entries = fs::read_dir(desk.root().join(path)).unwrap().map(|it| it.unwrap().path());
            entries.filter(|it| it.is_dir()).count()
        };
        assert_eq!(["", "blobs", "records"].map(folders), [3, 0, 0]);
        let result = desk.result("key", b"rlib", 0);
        assert_eq!(["", "blobs", "records"].map(folders), [3, 1, 1]);
        assert!(desk.answers(result));
        assert!(desk.store.record(&result.0, &1, &[Digest::of(b"another")]).is_err(), "nobody has put it there");
        fs::write(desk.root().join("blobs/.DS_Store"), "of Finder").unwrap();
        assert_eq!(desk.store.trim(0).unwrap().freed, 0, "and it finds its way around");
    }

    #[test]
    fn one_that_somebody_takes_away_does_not_come_back() {
        let desk = Desk::new();
        let result = desk.result("key", b"rlib", 0);
        fs::rename(desk.root(), desk.path("cleared")).unwrap();
        assert_eq!(desk.store.records::<u64>(&result.0), [0; 0]);
        assert!(!desk.store.restore(&result.1, &desk.path("out")).unwrap());
        assert!(desk.store.put(&desk.file("source", b"another")).is_err());
        assert!(desk.store.record(&result.0, &1, &[]).is_err());
        assert!(!desk.root().exists());
    }

    /// Somebody needs room, looks for what takes it and deletes that.
    #[test]
    fn a_folder_that_somebody_deletes_comes_back_with_the_next_one_who_opens_it() {
        for gone in ["blobs", "records", "flights"] {
            let desk = Desk::new();
            desk.result("before", b"before", 24);
            fs::remove_dir_all(desk.root().join(gone)).unwrap();
            let store = desk.reopened();
            drop(store.flight(&Digest::of(b"key")).expect(gone));
            store.trim(u64::MAX).expect(gone);
            assert!(desk.answers(desk.result("key", b"rlib", 0)), "{gone}");
        }
    }

    #[test]
    fn many_can_create_it_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("deep/store");
        std::thread::scope(|scope| {
            let opened: Vec<_> = (0..16).map(|_| scope.spawn(|| Store::open(&root).map(drop))).collect();
            opened.into_iter().for_each(|it| it.join().unwrap().unwrap());
        });
    }

    #[test]
    fn none_begins_where_somebody_has_something_else() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("store");
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, Permissions::from_mode(0o700)).unwrap();
        fs::write(root.join(".DS_Store"), "of Finder").unwrap();
        fs::write(root.join("shop.ts"), "theirs").unwrap();
        let refused = Store::open(&root).expect_err("theirs would go with it some day");
        assert!(refused.to_string().contains("shop.ts") && !Store::is_in(&root), "{refused}");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2, "and nothing of ours stays there");
        fs::remove_file(root.join("shop.ts")).unwrap();
        Store::open(&root).unwrap();
    }

    #[test]
    fn it_is_private() {
        let desk = Desk::new();
        desk.put(b"rlib");
        let mut folders = vec![desk.root()];
        while let Some(folder) = folders.pop() {
            assert_eq!(mode(&folder), 0o700, "{folder:?}");
            let entries = fs::read_dir(&folder).unwrap().map(|it| it.unwrap().path());
            folders.extend(entries.filter(|it| it.is_dir()));
        }
        fs::set_permissions(desk.root(), Permissions::from_mode(0o777)).unwrap();
        let refused = Store::open(&desk.root()).expect_err("anybody could have put programs there");
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
    }
}
