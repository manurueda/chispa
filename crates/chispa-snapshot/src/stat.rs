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

/// The same for file systems that only keep whole seconds, or pairs of them.
const LONG_STEP: Duration = Duration::from_secs(2);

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

/// Waits until any other change of these files would have another time.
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

    pub fn kind(&self) -> FileType {
        FileType::from_raw_mode(self.mode as _)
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
        let changed = UNIX_EPOCH + Duration::new(self.changed.0.max(0) as u64, self.changed.1);
        let step = if self.changed.1 == 0 { LONG_STEP } else { STEP };
        match now.duration_since(changed) {
            Ok(age) => step.saturating_sub(age),
            Err(ahead) if ahead.duration() < TICK => ahead.duration() + step,
            // It is from another clock, and the next change will have another time.
            Err(_) => Duration::ZERO,
        }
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
        let stat = |changed| Stat { mode: 0, size: 0, inode: 0, modified: (0, 0), changed };
        let now = UNIX_EPOCH + Duration::new(100, 5_000_000);
        assert_eq!(stat((100, 0)).unsettled(now), Duration::from_millis(1995));
        assert_eq!(stat((90, 0)).unsettled(now), Duration::ZERO);
        assert_eq!(stat((100, 1)).unsettled(now), Duration::ZERO);
        // However long ago it was, if the clock has not moved since then.
        assert_eq!(stat((100, 5_000_000)).unsettled(now), STEP);
        assert_eq!(stat((100, 8_000_000)).unsettled(now), Duration::from_millis(3) + STEP);
        assert_eq!(stat((200, 1)).unsettled(now), Duration::ZERO);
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
