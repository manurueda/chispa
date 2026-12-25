//! What tells whether a file may have changed, without reading it.

use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{beside, sys};

const SECOND: i64 = 1_000_000_000;

/// In seconds.
const DAY: i64 = 24 * 60 * 60;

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

/// A moment by the clock that files get their times from. What changes after it never gets an earlier time, but the
/// disk may round that down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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

    /// Whether its content is from before that moment, whatever happened to its names since then.
    pub fn was_written_before(&self, moment: Moment) -> bool {
        self.modified < moment.0
    }

    /// Whether it has been like this since before that moment.
    pub fn is_older_than(&self, moment: Moment) -> bool {
        let last = self.changed.max(self.modified);
        last <= moment.0 - step(last)
    }
}

/// Whether a path leads to what it led to at that moment, if nobody has moved a folder. When somebody has a link lead
/// to another file, only the link is new.
pub(crate) fn has_same_links(path: &Path, moment: Moment) -> bool {
    have_not_changed(path, moment, LINKS)
}

/// How many links that lead to each other we follow. There are almost never two.
const LINKS: u32 = 8;

fn have_not_changed(path: &Path, moment: Moment, left: u32) -> bool {
    let is_old = |it: &Metadata| Stamp::new(it).is_older_than(moment);
    let Some(link) = fs::symlink_metadata(path).ok().filter(Metadata::is_symlink) else { return true };
    let Ok(place) = fs::read_link(path).map(|it| path.with_file_name(it)) else { return false };
    // The folders on the way to that place can be links too.
    left > 0 && is_old(&link) && place.ancestors().all(|it| have_not_changed(it, moment, left - 1))
}

/// How far the next time is that the same disk can write. exFAT only writes hundredths of a second, and the disks of
/// Windows 100 nanoseconds. A time does not say where it comes from, but it is as exact as its last digit that is not a
/// zero.
fn step(time: i64) -> i64 {
    // Old formats, such as Mac OS Extended, only write whole seconds, and FAT every other one.
    if time % SECOND == 0 {
        return 2 * SECOND;
    }
    let mut step = 1;
    while time % (10 * step) == 0 {
        step *= 10;
    }
    step
}

impl Moment {
    pub fn now() -> Self {
        sys::clock_of_files().into()
    }

    /// This moment, also for the disk of a folder. That one can be in another computer, such as the Mac around a
    /// container or a server. Then its files have the time of a clock that may be behind ours, and what changes from
    /// now on would look older than now.
    pub fn on_disk_of(folder: &Path) -> Self {
        Self::now().or_when_in(folder)
    }

    /// This one, or the time of a file that is made now in a folder, if that is earlier.
    fn or_when_in(self, folder: &Path) -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let file = folder.join(format!(".chispa-{}-{}", process::id(), NUMBER.fetch_add(1, Ordering::Relaxed)));
        let made = beside::create(&file).and_then(|it| it.metadata());
        let _ = fs::remove_file(file);
        made.map_or(self, |it| Self(Stamp::new(&it).modified).min(self))
    }

    /// It as a word, for another process of ours.
    pub fn to_word(self) -> String {
        self.0.to_string()
    }

    pub fn from_word(word: &str) -> Option<Self> {
        word.parse().ok().map(Self)
    }

    /// The date in UTC and the one of whoever is here, in days since 1970. A program can go by either of them.
    pub fn dates(self) -> [i64; 2] {
        let seconds = self.0 / SECOND;
        dates(seconds, sys::ahead_of_utc(seconds))
    }

    #[cfg(test)]
    pub fn a_day_later(self) -> Self {
        Self(self.0 + DAY * SECOND)
    }
}

/// The same from the seconds since 1970, where the clocks are so many ahead of UTC.
fn dates(seconds: i64, ahead: i64) -> [i64; 2] {
    [seconds, seconds + ahead].map(|it| it / DAY)
}

/// The time since 1970.
impl From<Duration> for Moment {
    fn from(time: Duration) -> Self {
        Self(time.as_nanos() as i64)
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

    /// In Linux the usual clock is ahead of the one of the files, and with that one this fails at once.
    #[test]
    fn what_changes_after_a_moment_is_never_older() {
        let dir = tempfile::tempdir().unwrap();
        for round in 0..500 {
            // Since 6.13, Linux gives an exact time to a file that somebody has asked about, and that of the last tick
            // to a new one.
            for name in ["lib.rs", &round.to_string()] {
                let (path, moment) = (dir.path().join(name), Moment::now());
                fs::write(&path, "text").unwrap();
                let stamp = Stamp::of(&path).unwrap();
                assert!(!stamp.is_older_than(moment), "{name}, {round}: {stamp:?}, {moment:?}");
            }
        }
    }

    /// Here it is our clock that is not right, and for a disk in another computer it is the same.
    #[test]
    fn what_changes_on_a_disk_with_a_clock_behind_ours_is_never_older() {
        let dir = tempfile::tempdir().unwrap();
        let in_an_hour = Moment(Moment::now().0 + 3600 * SECOND);
        let moment = in_an_hour.or_when_in(dir.path());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0, "nothing of ours stays there");
        let path = dir.path().join("lib.rs");
        fs::write(&path, "text").unwrap();
        let stamp = Stamp::of(&path).unwrap();
        assert!(stamp.is_older_than(in_an_hour) && !stamp.is_older_than(moment), "{stamp:?}, {moment:?}");
        // There can be files of other disks too.
        assert_eq!(Moment(SECOND).or_when_in(dir.path()), Moment(SECOND));
        assert_eq!(in_an_hour.or_when_in(&dir.path().join("none")), in_an_hour);
    }

    #[test]
    fn on_a_disk_that_rounds_times_nobody_knows_what_was_first() {
        let is_older = |last: i64, moment: i64| Stamp::from([1, 2, last, last]).is_older_than(Moment(moment));
        let (fat, mac_os_extended, exfat, windows, others) = (2 * SECOND, SECOND, 10_000_000, 100, 1);
        for unit in [fat, mac_os_extended, exfat, windows, others] {
            let last = 123_456_789 * unit;
            assert!(!is_older(last, last + unit - 1), "it can be from after that moment, if it rounds to {unit}");
            assert!(is_older(last, last + 2 * unit), "{unit}");
        }
    }

    #[test]
    fn there_is_another_date_after_midnight_here_and_after_midnight_in_utc() {
        let eight_hours_behind = |hours: i64| dates(hours * 3600, -8 * 3600);
        assert_eq!([23, 24, 31, 32, 48].map(eight_hours_behind), [[0, 0], [1, 0], [1, 0], [1, 1], [2, 1]]);
        assert_eq!(Moment(86_400_000_000_000).dates()[0], 1, "that is after the first day");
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
    fn a_link_that_leads_elsewhere_is_new_even_if_all_the_files_are_old() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        for folder in ["one", "two"] {
            fs::create_dir(path(folder)).unwrap();
            fs::write(path(folder).join("lib.rs"), folder).unwrap();
        }
        let link = |to: &str, name: &str| {
            let _ = fs::remove_file(path(name));
            std::os::unix::fs::symlink(to, path(name)).unwrap();
        };
        for (name, to) in [("now", "one"), ("lib.rs", "now/lib.rs"), ("first.rs", "./lib.rs"), ("lost.rs", "none/x")] {
            link(to, name);
        }
        let of_others = ["one/lib.rs", "none", "lost.rs"];
        for (changed, to) in [("now", "two"), ("lib.rs", "two/lib.rs"), ("first.rs", "one/lib.rs")] {
            sleep(Duration::from_millis(20));
            let moment = Moment::now();
            sleep(Duration::from_millis(20));
            assert!(has_same_links(&path("first.rs"), moment), "nobody has changed anything");
            link(to, changed);
            assert!(Stamp::of(&path("first.rs")).unwrap().is_older_than(moment), "the file is old");
            assert!(!has_same_links(&path("first.rs"), moment), "{changed}");
            assert!(of_others.iter().all(|it| has_same_links(&path(it), moment)), "{changed}");
        }
        // As when somebody makes a mistake, and it does not go round for ever.
        link("circle", "circle");
        sleep(Duration::from_millis(20));
        assert!(!has_same_links(&path("circle"), Moment::now()));
    }

    #[test]
    fn it_is_written_in_few_bytes() {
        let stamp = Stamp::from([1, 2, 3, 4]);
        assert_eq!(serde_json::to_string(&stamp).unwrap(), "[1,2,3,4]");
        assert_eq!(serde_json::from_str::<Stamp>("[1,2,3,4]").unwrap(), stamp);
    }
}
