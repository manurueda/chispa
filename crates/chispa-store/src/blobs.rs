//! Immutable files by content.

use std::cell::Cell;
use std::collections::HashMap;
use std::fs::{self, File, FileTimes};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use crate::Digest;
use crate::content::{self, Check};
use crate::shelf::{Seen, Shelf};
use crate::temp::Temp;

#[derive(Debug)]
pub(crate) struct Blobs {
    pub(crate) shelf: Shelf,
    /// The checks that this process has heard of. Without one, a blob takes longer to check.
    checks: Mutex<HashMap<Digest, Check>>,
}

impl Blobs {
    pub(crate) fn new(shelf: Shelf) -> Self {
        Self { shelf, checks: Mutex::default() }
    }

    pub(crate) fn put(&self, file: &Path) -> io::Result<Digest> {
        let file = File::open(file)?;
        let mode = file.metadata()?.mode();
        // The copy is not what gets hashed. If the two ever differ, the first restore will notice.
        let (digest, check) = content::identify(&file)?;
        let temp = Temp::create(&self.shelf.make_folder(&digest)?, |path| content::copy(&file, path))?;

        let path = self.shelf.path(&digest);
        let _alone = self.shelf.lock(&digest)?;
        // The same content can come once as a program and once as data. It has to go on working as both.
        let earlier = fs::metadata(&path).map_or(0, |blob| blob.mode());
        temp.set_mode((mode | earlier) & 0o555)?;
        // A blob that is already there is replaced, which repairs it if it was damaged.
        temp.publish(&path)?;
        self.learn(digest, check);
        Ok(digest)
    }

    pub(crate) fn restore(&self, digest: &Digest, to: &Path) -> io::Result<bool> {
        let blob = match File::open(self.shelf.path(digest)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            blob => blob?,
        };
        let metadata = blob.metadata()?;
        let (seen, mode) = (Seen::of(&metadata)?, metadata.mode() & 0o777 | 0o200);
        // If we get killed, `trim` finds what we leave in our own folder. But a rename cannot go to
        // another volume, and not everybody who can read the store can write to it.
        let ours = self.shelf.make_folder(digest).and_then(|it| self.copy_through(&it, &blob, digest, mode, to));
        let copied = ours.or_else(|_| self.copy_through(to.parent().unwrap_or(Path::new("")), &blob, digest, mode, to));
        // A blob that cannot be read is as bad as a damaged one.
        let is_whole = copied.or_else(|error| if self.is_whole(&blob, digest) { Err(error) } else { Ok(false) })?;
        if !is_whole {
            self.shelf.remove(digest, &seen)?;
            return Ok(false);
        }
        if seen.is_idle() {
            let _ = blob.set_modified(SystemTime::now());
        }
        Ok(true)
    }

    /// Puts a copy at `to` by way of a folder. If the blob is not what its name says, it puts nothing there and says
    /// so.
    fn copy_through(&self, folder: &Path, blob: &File, digest: &Digest, mode: u32, to: &Path) -> io::Result<bool> {
        let is_whole = Cell::new(false);
        let temp = Temp::create(folder, |path| self.copy(blob, digest, path).map(|it| is_whole.set(it)))?;
        if is_whole.get() {
            temp.set_mode(mode)?;
            temp.publish(to)?;
        }
        Ok(is_whole.get())
    }

    /// Makes a new file, and says whether it holds what the name of the blob says. To copy it is to read all of it, so
    /// that is when we check it.
    fn copy(&self, blob: &File, digest: &Digest, to: &Path) -> io::Result<bool> {
        if content::clone(blob, to)? {
            return Ok(self.is_whole(blob, digest));
        }
        let (copy, found) = content::copy_and_check(blob, to)?;
        Ok(self.check(digest) == Some(found) || self.is_right(&copy, digest))
    }

    /// Makes a blob as recent as a new one. Fails if it is not there.
    pub(crate) fn touch(&self, digest: &Digest) -> io::Result<()> {
        let _alone = self.shelf.lock(digest)?;
        fs::set_times(self.shelf.path(digest), FileTimes::new().set_modified(SystemTime::now()))
            .map_err(|error| io::Error::new(error.kind(), format!("blob {digest}: {error}")))
    }

    /// Remembers how to check a blob quickly.
    pub(crate) fn learn(&self, digest: Digest, check: Check) {
        self.checks.lock().unwrap_or_else(PoisonError::into_inner).insert(digest, check);
    }

    pub(crate) fn check(&self, digest: &Digest) -> Option<Check> {
        self.checks.lock().unwrap_or_else(PoisonError::into_inner).get(digest).copied()
    }

    /// Whether a blob still holds what its name says. A quick yes is enough. Anything else is for the
    /// digest to decide, and a blob that cannot be read is as bad as a damaged one.
    fn is_whole(&self, blob: &File, digest: &Digest) -> bool {
        self.check(digest).is_some_and(|check| Check::of_file(blob).is_ok_and(|found| found == check))
            || self.is_right(blob, digest)
    }

    /// Whether this is the digest of what a file holds. If so, the next time there is a quick way to know.
    fn is_right(&self, file: &File, digest: &Digest) -> bool {
        match content::identify(file) {
            Ok((found, check)) if found == *digest => {
                self.learn(*digest, check);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use super::*;
    use crate::desk::{Desk, age_by, damage, mode};
    use crate::sys;

    #[test]
    fn what_comes_out_is_what_went_in() {
        let desk = Desk::new();
        let digest = desk.put(b"rlib");
        assert_eq!(digest, Digest::of(b"rlib"));
        let out = desk.path("out");
        assert!(desk.store.restore(&digest, &out).unwrap());
        assert_eq!(fs::read(&out).unwrap(), b"rlib");
        let (blob, restored) = (fs::metadata(desk.blob(&digest)).unwrap(), fs::metadata(&out).unwrap());
        assert_ne!(blob.ino(), restored.ino());
        assert_eq!((blob.nlink(), restored.nlink()), (1, 1), "never a hard link");
        assert_eq!((blob.mode() & 0o222, restored.mode() & 0o200), (0, 0o200));
    }

    #[test]
    fn changing_a_restored_file_changes_nothing_else() {
        let desk = Desk::new();
        let digest = desk.put(b"rlib");
        let (one, two) = (desk.path("one"), desk.path("two"));
        assert!(desk.store.restore(&digest, &one).unwrap());
        fs::write(&one, b"mine").unwrap();
        assert!(desk.store.restore(&digest, &two).unwrap());
        assert_eq!(fs::read(&two).unwrap(), b"rlib");
    }

    #[test]
    fn a_program_stays_executable_whoever_stored_it_first() {
        for [first, second] in [[0o755, 0o755], [0o644, 0o755], [0o755, 0o644]] {
            let desk = Desk::new();
            let file = desk.file("program", b"code");
            for mode in [first, second] {
                fs::set_permissions(&file, Permissions::from_mode(mode)).unwrap();
                desk.store.put(&file).unwrap();
            }
            assert!(desk.store.restore(&Digest::of(b"code"), &desk.path("out")).unwrap());
            assert_eq!(mode(&desk.path("out")), 0o755, "{first:o} then {second:o}");
        }
    }

    #[test]
    fn it_takes_the_place_of_what_was_there() {
        let desk = Desk::new();
        let digest = desk.put(b"new");
        let out = desk.file("out", b"old");
        let mut reader = File::open(&out).unwrap();
        assert!(desk.store.restore(&digest, &out).unwrap());
        assert_eq!(fs::read(&out).unwrap(), b"new");
        let mut old = Vec::new();
        reader.read_to_end(&mut old).unwrap();
        assert_eq!(old, b"old", "whoever was reading the old file goes on reading it");
    }

    #[test]
    fn a_restored_file_is_as_new_as_if_it_had_just_been_compiled() {
        let desk = Desk::new();
        let digest = desk.put(b"rlib");
        // Too recent for this use to be remembered, and older than what somebody has edited since.
        age_by(&desk.blob(&digest), Duration::from_secs(40));
        assert!(desk.store.restore(&digest, &desk.path("out")).unwrap());
        let modified = fs::metadata(desk.path("out")).unwrap().modified().unwrap();
        assert!(modified.elapsed().unwrap() < Duration::from_secs(20), "Cargo would build it again");
    }

    /// Cargo goes by which one is newer. In Linux the usual clock is ahead of the one that dates files, and with that
    /// one this fails at once.
    #[test]
    fn what_somebody_writes_after_a_restored_file_is_never_older() {
        let desk = Desk::new();
        let digest = desk.put(b"rlib");
        let modified = |file: &Path| fs::metadata(file).unwrap().modified().unwrap();
        for round in 0..500 {
            assert!(desk.store.restore(&digest, &desk.path("out")).unwrap());
            let later = desk.file("later", b"text");
            assert!(modified(&desk.path("out")) <= modified(&later), "{round}");
        }
    }

    #[test]
    fn what_is_not_there_is_not_restored() {
        let desk = Desk::new();
        let out = desk.file("out", b"old");
        assert!(!desk.store.restore(&Digest::of(b"never stored"), &out).unwrap());
        assert_eq!(fs::read(&out).unwrap(), b"old");
    }

    #[test]
    fn a_damaged_blob_is_found_before_it_is_used_and_thrown_away() {
        let bytes: Vec<u8> = (0..300_000).map(|n: u32| (n % 251) as u8).collect();
        type Damage = fn(&mut Vec<u8>);
        let damages: [(&str, Damage); 5] = [
            ("one bit at the start", |it| it[0] ^= 1),
            ("one bit at the end", |it| *it.last_mut().unwrap() ^= 0x80),
            ("cut short", |it| it.truncate(299_999)),
            ("zeroes, as after a power cut", |it| it.fill(0)),
            ("empty, the same", Vec::clear),
        ];
        for (what, change) in damages {
            // Whoever stored it knows a quick way to check it. Whoever comes later may not.
            for known in [true, false] {
                let desk = Desk::new();
                let digest = desk.put(&bytes);
                damage(&desk.blob(&digest), change);
                let out = desk.file("out", b"old");
                let store = if known { &desk.store } else { &desk.reopened() };
                assert!(!store.restore(&digest, &out).unwrap(), "{what}, {known}");
                assert_eq!(fs::read(&out).unwrap(), b"old", "{what}, {known}");
                assert!(!desk.blob(&digest).exists(), "{what}, {known}");
                desk.put(&bytes);
                assert!(store.restore(&digest, &out).unwrap(), "{what}, {known}");
            }
        }
    }

    /// What takes the longest in a new worktree is to read the programs. On a Mac the copy is a clone, and that reads
    /// nothing.
    #[cfg(target_os = "linux")]
    #[test]
    fn it_is_read_once_to_check_it_and_to_copy_it() {
        const SIZE: usize = 1 << 20;
        let has_read = || {
            let said = fs::read_to_string("/proc/thread-self/io").unwrap();
            said.lines().find_map(|it| it.strip_prefix("rchar: ")).unwrap().parse::<usize>().unwrap()
        };
        let desk = Desk::new();
        let digest = desk.put(&vec![7; SIZE]);
        let before = has_read();
        assert!(desk.store.restore(&digest, &desk.path("out")).unwrap());
        let read = has_read() - before;
        assert!((SIZE..SIZE + SIZE / 2).contains(&read), "{read} bytes");
    }

    #[test]
    fn a_damaged_blob_leaves_nothing_half_way() {
        let desk = Desk::new();
        let digest = desk.put(b"rlib");
        damage(&desk.blob(&digest), |it| it[0] ^= 1);
        assert!(!desk.store.restore(&digest, &desk.path("out")).unwrap());
        assert!(!desk.path("out").exists());
        assert_eq!(desk.left_half_way(), 0);
    }

    #[test]
    fn only_files_are_kept_and_nothing_is_left_lying_around() {
        let desk = Desk::new();
        fs::create_dir(desk.path("folder")).unwrap();
        assert!(desk.store.put(&desk.path("folder")).is_err());
        assert!(desk.store.put(&desk.path("nothing")).is_err());
        let digest = desk.put(b"rlib");
        desk.put(b"rlib");
        assert!(desk.store.restore(&digest, &desk.path("out")).unwrap());
        assert!(desk.store.restore(&digest, &desk.path("no such folder/out")).is_err());
        assert_eq!(desk.left_half_way(), 0);
    }

    #[test]
    fn a_file_from_another_volume_is_copied() {
        // On a Mac, the system is on a volume of its own. Elsewhere we clone nothing.
        let source = Path::new("/bin/ls");
        let desk = Desk::new();
        let cloned = sys::clone(&File::open(source).unwrap(), &desk.path("clone")).unwrap();
        assert!(!cloned, "this test needs a file that cannot be cloned");
        let digest = desk.store.put(source).unwrap();
        assert_eq!(digest, Digest::of_file(source).unwrap());
        assert!(desk.store.restore(&digest, &desk.path("ls")).unwrap());
        assert_eq!(fs::read(desk.path("ls")).unwrap(), fs::read(source).unwrap());
        assert_eq!(mode(&desk.path("ls")), 0o755);
    }

    #[test]
    fn a_quick_yes_is_enough_and_a_quick_no_is_not() {
        let desk = Desk::new();
        let digest = desk.put(b"rlib");
        desk.store.blobs.learn(digest, Check::of(b"something else"));
        assert!(desk.store.restore(&digest, &desk.path("out")).unwrap(), "the digest has the last word");
        damage(&desk.blob(&digest), |it| *it = b"something else".to_vec());
        desk.store.blobs.learn(digest, Check::of(b"something else"));
        assert!(desk.store.restore(&digest, &desk.path("out")).unwrap(), "it read the content twice");
    }

    #[test]
    fn whoever_can_only_read_the_store_gets_answers_too() {
        let desk = Desk::new();
        let result = desk.result("key", b"rlib", 24);
        let folders = [desk.blob(&result.1), desk.records(&result.0)].map(|file| file.parent().unwrap().to_owned());
        folders.iter().for_each(|it| fs::set_permissions(it, Permissions::from_mode(0o500)).unwrap());
        assert!(desk.answers(result));
        folders.iter().for_each(|it| fs::set_permissions(it, Permissions::from_mode(0o700)).unwrap());
        assert_eq!(desk.left_half_way(), 0);
    }
}
