//! What the system says of a file.

use std::os::fd::AsFd;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustix::fs::{AtFlags, FileType, statat};
use rustix::io::Errno;

/// Seconds since 1970, and nanoseconds.
pub(crate) type Time = (i64, u32);

/// How far [`clock`] has to go until another change has another time. In Linux it moves with each tick, and no tick is
/// shorter than this. On a Mac it always moves.
const STEP: Duration = if cfg!(target_os = "linux") { Duration::from_millis(1) } else { Duration::ZERO };

/// No tick is longer than this. Since 6.13, Linux gives the exact time to what changes after somebody has asked about
/// it, and [`clock`] only gets there with the next tick.
const TICK: Duration = Duration::from_millis(10);

/// The clock that gives files their times.
#[cfg(target_os = "linux")]
fn clock() -> SystemTime {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::RealtimeCoarse);
    UNIX_EPOCH + Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

/// The clock that gives files their times.
#[cfg(not(target_os = "linux"))]
fn clock() -> SystemTime {
    SystemTime::now()
}

/// The next time that the same disk can write. Some round what they write: exFAT to hundredths of a second, Mac OS
/// Extended to whole seconds, and FAT to every other one. A time does not say where it comes from, but it is as exact
/// as its last digit that is not a zero.
fn next((seconds, rest): Time) -> Time {
    if rest == 0 {
        return (seconds.saturating_add(2), 0);
    }
    let mut step = 1;
    while rest % (10 * step) == 0 {
        step *= 10;
    }
    if rest + step == 1_000_000_000 { (seconds.saturating_add(1), 0) } else { (seconds, rest + step) }
}

pub(crate) fn moment((seconds, rest): Time) -> SystemTime {
    UNIX_EPOCH + Duration::new(seconds.max(0) as u64, rest)
}

/// Waits until any other change of these files would have another time. All of them are on the same disk.
pub(crate) fn settle(files: impl Iterator<Item = Stat>) {
    if let Some(last) = files.max_by_key(|it| it.changed) {
        last.settle();
    }
}

/// What the system says of a file. While it says the same, nobody has changed the file: every
/// change moves `changed`, and programs cannot set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stat {
    pub mode: u32,
    pub size: u64,
    pub inode: u64,
    /// When its content changed, or what a program said about it.
    pub modified: Time,
    /// When anything about it changed.
    pub changed: Time,
}

impl Stat {
    /// Asks about a path, without following it if it is a link. There may be nothing.
    pub fn at(dir: impl AsFd, path: &[u8]) -> rustix::io::Result<Option<Self>> {
        match statat(dir, path, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => Ok(Some(stat.into())),
            Err(Errno::NOENT | Errno::NOTDIR) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Whether it came to its place after somebody had written it, as `mv` and `rsync` leave it. For a directory, that
    /// is after somebody had put the last thing in it.
    pub fn came_later(&self) -> bool {
        self.modified < self.changed
    }

    pub fn kind(&self) -> FileType {
        FileType::from_raw_mode(self.mode as _)
    }

    /// Who may do what with it.
    pub fn permissions(&self) -> u32 {
        self.mode & 0o777
    }

    /// The same for a file, if it is not what Git gives. All that Git knows is whether somebody may execute the file,
    /// and a program may want that nobody else can read its key.
    pub fn unusual(&self) -> Option<u32> {
        let is_usual = matches!(self.permissions(), 0o644 | 0o664 | 0o755 | 0o775);
        (self.kind() == FileType::RegularFile && !is_usual).then(|| self.permissions())
    }

    /// Waits until any other change would have another time.
    pub fn settle(&self) {
        // A tick may come late, so what counts is what the clock says after waiting.
        loop {
            let wait = self.unsettled(clock());
            if wait.is_zero() {
                return;
            }
            thread::sleep(wait);
        }
    }

    /// How long to wait at least, if the clock says this.
    fn unsettled(&self, now: SystemTime) -> Duration {
        let changed = moment(self.changed);
        // It is from another clock, and the next change will have another time.
        if changed >= now + TICK {
            return Duration::ZERO;
        }
        let settled = moment(next(self.changed)).max(changed + STEP);
        settled.duration_since(now).unwrap_or_default()
    }

    /// Whether nobody has changed it since something else was written that has this time. That can be on another disk,
    /// which does not round its times as this one does.
    pub fn is_older_than(&self, time: Time) -> bool {
        next(self.changed) <= time && next(self.modified) <= time
    }
}

// The types of these fields are not the same in every system.
#[allow(clippy::unnecessary_cast, clippy::cast_lossless)]
impl From<rustix::fs::Stat> for Stat {
    fn from(it: rustix::fs::Stat) -> Self {
        Self {
            mode: it.st_mode as u32,
            size: it.st_size as u64,
            inode: it.st_ino as u64,
            modified: (it.st_mtime as i64, it.st_mtime_nsec as u32),
            changed: (it.st_ctime as i64, it.st_ctime_nsec as u32),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use rustix::fs::CWD;
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn files_get_their_times_from_this_clock() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("file");
        for round in 0..200 {
            let before = clock();
            fs::write(&path, "").unwrap();
            let changed = Stat::at(CWD, path.as_os_str().as_encoded_bytes()).unwrap().unwrap().changed;
            let changed = UNIX_EPOCH + Duration::new(changed.0 as u64, changed.1);
            assert!(before <= changed && changed <= SystemTime::now(), "round {round}: {before:?}, {changed:?}");
        }
    }

    #[test]
    fn a_change_that_would_not_show_yet_is_waited_for() {
        let now = (100, 995_000_001);
        let wait = |changed| at(changed).unsettled(moment(now));
        let step = STEP.max(Duration::from_nanos(1));
        assert_eq!([wait((100, 1)), wait((90, 0)), wait((200, 1))], [Duration::ZERO; 3]);
        // However long ago it was, if the clock has not moved since then.
        assert_eq!(wait(now), step);
        assert_eq!(wait((100, 998_000_001)), Duration::from_millis(3) + step);
        // What rounds to seconds, or to every other one, and to hundredths.
        assert_eq!(wait((100, 0)), Duration::new(1, 4_999_999));
        assert_eq!(wait((100, 990_000_000)), Duration::from_nanos(4_999_999));
        assert_eq!(wait((100, 980_000_000)), Duration::ZERO);
    }

    fn at(changed: Time) -> Stat {
        Stat { mode: 0, size: 0, inode: 0, modified: (0, 0), changed }
    }

    #[test]
    fn what_another_disk_wrote_right_after_a_change_can_be_before_the_next_one() {
        // At 7.123 somebody writes a file, and at 7.125 we write down what it says, on a disk that rounds nothing. At
        // 7.129 they write it again, and the first disk rounds down both times.
        for (first, written) in [((7, 120_000_000), (7, 125_000_001)), ((6, 0), (7, 125_000_001))] {
            assert!(!at(first).is_older_than(written), "{first:?}");
        }
        assert!(at((7, 120_000_000)).is_older_than((7, 130_000_000)));
        assert!(at((6, 0)).is_older_than((8, 0)));
        // If neither of them rounds, any time that comes later is after it.
        let exact = (7, 123_456_789);
        assert!(at(exact).is_older_than((7, 123_456_790)) && !at(exact).is_older_than(exact));
        assert!(at((7, 999_999_999)).is_older_than((8, 0)));
        assert!(!Stat { modified: (9, 1), ..at(exact) }.is_older_than((9, 0)));
    }

    #[test]
    fn after_waiting_every_change_shows() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("file");
        let stat = || Stat::at(CWD, path.as_os_str().as_encoded_bytes()).unwrap().unwrap();
        for round in 0..200 {
            fs::write(&path, "one").unwrap();
            let before = stat();
            before.settle();
            fs::write(&path, "two").unwrap();
            assert_ne!(stat(), before, "round {round}");
        }
    }
}
