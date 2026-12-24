//! What tells whether a file may have changed, without reading it.

use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// How far behind the clock the time of a file can be. Linux writes the time of its last tick.
const TICK: i64 = if cfg!(target_os = "linux") { 10_000_000 } else { 0 };

const SECOND: i64 = 1_000_000_000;

/// Size, inode and times. Two equal ones for the same path mean the same content: nobody can put the time
/// of the last change back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "[i64; 4]", into = "[i64; 4]")]
pub(crate) struct Stamp {
    pub size: i64,
    inode: i64,
    /// When the content changed, in nanoseconds since 1970. Programs can set it.
    pub modified: i64,
    /// When anything about it changed, its name included.
    changed: i64,
}

/// A moment by the clock that files get their times from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Moment(i64);

impl Stamp {
    /// The stamp of what a path leads to.
    pub fn of(path: &Path) -> io::Result<Self> {
        Ok(Self::new(&fs::metadata(path)?))
    }

    pub fn new(it: &Metadata) -> Self {
        let nanoseconds = |seconds: i64, rest: i64| seconds.saturating_mul(SECOND).saturating_add(rest);
        Self {
            size: it.size() as i64,
            inode: it.ino() as i64,
            modified: nanoseconds(it.mtime(), it.mtime_nsec()),
            changed: nanoseconds(it.ctime(), it.ctime_nsec()),
        }
    }

    /// The part that only changes with the content of what rustc makes. Cargo gives some of those files one more name,
    /// and that changes the rest.
    pub fn of_output(&self) -> [i64; 4] {
        [self.size, self.inode, self.modified, 0]
    }

    /// Whether it has been like this since before that moment.
    pub fn is_older_than(&self, moment: Moment) -> bool {
        let last = self.changed.max(self.modified);
        // Disks with an old format, such as Mac OS Extended, only write whole seconds, and FAT every other one.
        let behind = if last % SECOND == 0 { 2 * SECOND } else { TICK };
        last < moment.0 - behind
    }
}

impl Moment {
    pub fn now() -> Self {
        Self(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as i64)
    }

    /// The day, counted from 1970.
    pub fn day(self) -> i64 {
        self.0 / 86_400_000_000_000
    }
}

impl From<[i64; 4]> for Stamp {
    fn from([size, inode, modified, changed]: [i64; 4]) -> Self {
        Self { size, inode, modified, changed }
    }
}

impl From<Stamp> for [i64; 4] {
    fn from(it: Stamp) -> Self {
        [it.size, it.inode, it.modified, it.changed]
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::thread::sleep;
    use std::time::Duration;

    use super::*;

    #[test]
    fn it_changes_with_the_content_even_if_the_time_is_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lib.rs");
        fs::write(&path, "one").unwrap();
        let (before, time) = (Stamp::of(&path).unwrap(), fs::metadata(&path).unwrap().modified().unwrap());
        assert_eq!(Stamp::of(&path).unwrap(), before);
        sleep(Duration::from_millis(20));
        fs::write(&path, "two").unwrap();
        File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        let after = Stamp::of(&path).unwrap();
        assert_eq!((after.size, after.modified, after.inode), (before.size, before.modified, before.inode));
        assert_ne!(after, before);
    }

    #[test]
    fn an_old_file_moved_into_place_is_new() {
        let dir = tempfile::tempdir().unwrap();
        let (path, other) = (dir.path().join("lib.rs"), dir.path().join("other.rs"));
        fs::write(&path, "one").unwrap();
        fs::write(&other, "two").unwrap();
        sleep(Duration::from_millis(20));
        let moment = Moment::now();
        assert!(Stamp::of(&path).unwrap().is_older_than(moment));
        assert!(Stamp::of(&other).unwrap().is_older_than(moment));
        fs::rename(&other, &path).unwrap();
        assert!(!Stamp::of(&path).unwrap().is_older_than(moment));
    }

    #[test]
    fn on_a_disk_that_writes_whole_seconds_nobody_knows_what_was_first() {
        let is_older = |last: i64, moment: i64| Stamp::from([1, 2, last, last]).is_older_than(Moment(moment));
        assert!(!is_older(7 * SECOND, 7 * SECOND + 900_000_000), "it can be from after that moment");
        assert!(is_older(7 * SECOND, 9 * SECOND + 1));
        assert!(is_older(7 * SECOND + 1, 7 * SECOND + 900_000_000), "this disk writes more than seconds");
    }

    #[test]
    fn a_link_has_the_stamp_of_what_it_leads_to() {
        let dir = tempfile::tempdir().unwrap();
        let (path, link) = (dir.path().join("lib.rs"), dir.path().join("link.rs"));
        fs::write(&path, "one").unwrap();
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert_eq!(Stamp::of(&link).unwrap(), Stamp::of(&path).unwrap());
        assert_eq!(Stamp::of(&dir.path().join("none")).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn it_is_written_in_few_bytes() {
        let stamp = Stamp::from([1, 2, 3, 4]);
        assert_eq!(serde_json::to_string(&stamp).unwrap(), "[1,2,3,4]");
        assert_eq!(serde_json::from_str::<Stamp>("[1,2,3,4]").unwrap(), stamp);
    }
}
