//! How much memory a job will need, going by the last times.

use std::fs::{File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::PathBuf;

/// What to expect of a job that nobody has seen before, in bytes. Large compilations and links take about
/// this much. To expect too much makes a job wait, and to expect too little makes the whole Mac wait.
const UNKNOWN: u64 = 5 << 29;

/// Jobs that fit in the file. Two that fall in the same place take it from each other, and the one that
/// has lost it is unknown again.
const PLACES: u64 = 1 << 14;

/// The memory that each job took at its peak, in a small file that never grows.
///
/// Reading and writing are one system call each, without locks: every job has its own sixteen bytes, and
/// if two processes learn about the same one at once, either of them is right.
#[derive(Debug, Clone)]
pub struct Peaks {
    path: PathBuf,
}

impl Peaks {
    /// The ones kept in this file, which need not exist yet.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Bytes to ask for. It is a cautious guess for a job that is not known, or if the file is not usable.
    pub fn expected(&self, name: &str) -> u64 {
        let last = File::open(&self.path).and_then(|file| last(&file, name)).ok().flatten();
        last.map_or(UNKNOWN, |peak| peak.saturating_add(peak / 4))
    }

    /// Learns from a job that has ended. More than last time counts at once, and less counts little by
    /// little, because a job that failed at the start says nothing about the next one.
    pub fn record(&self, name: &str, peak: u64) -> io::Result<()> {
        let mut options = OpenOptions::new();
        let file = options.read(true).write(true).create(true).truncate(false).mode(0o600).open(&self.path)?;
        let peak = last(&file, name)?.map_or(peak, |last| peak.max(last - last / 8));
        let (place, tag) = slot(name);
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&tag.to_le_bytes());
        bytes[8..].copy_from_slice(&peak.to_le_bytes());
        file.write_all_at(&bytes, place)
    }
}

/// What the file says about a job, if that place is its own.
fn last(file: &File, name: &str) -> io::Result<Option<u64>> {
    let (place, tag) = slot(name);
    let mut bytes = [0; 16];
    // Beyond the end of the file there is nothing to read, and the zeroes stay.
    file.read_at(&mut bytes, place)?;
    let (whose, peak) = bytes.split_at(8);
    Ok((whose == tag.to_le_bytes()).then(|| peak.iter().rev().fold(0, |sum, byte| sum << 8 | u64::from(*byte))))
}

/// Where a job goes in the file, and what tells it from others that go there too.
fn slot(name: &str) -> (u64, u64) {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    let tag = hasher.finish();
    (tag % PLACES * 16, tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn peaks() -> (tempfile::TempDir, Peaks) {
        let dir = tempfile::tempdir().unwrap();
        let peaks = Peaks::new(dir.path().join("peaks"));
        (dir, peaks)
    }

    #[test]
    fn it_asks_for_what_the_last_one_took_and_some_more() {
        let (_dir, peaks) = peaks();
        assert_eq!(peaks.expected("serde"), UNKNOWN);
        peaks.record("serde", 4 * GB).unwrap();
        assert_eq!(peaks.clone().expected("serde"), 5 * GB);
        assert_eq!(peaks.expected("syn"), UNKNOWN);
    }

    #[test]
    fn it_goes_up_at_once_and_comes_down_slowly() {
        let (_dir, peaks) = peaks();
        peaks.record("app", GB).unwrap();
        peaks.record("app", 8 * GB).unwrap();
        assert_eq!(peaks.expected("app"), 10 * GB);
        peaks.record("app", GB / 100).unwrap();
        assert!(peaks.expected("app") > 8 * GB, "one that failed at once says little");
        for _ in 0..30 {
            peaks.record("app", GB).unwrap();
        }
        assert_eq!(peaks.expected("app"), GB + GB / 4);
    }

    #[test]
    fn two_names_in_one_place_are_never_taken_for_each_other() {
        let (dir, peaks) = peaks();
        let place = |name: &str| slot(name).0;
        let names: Vec<_> = (0..2000).map(|it| it.to_string()).collect();
        let (one, other) = names
            .iter()
            .enumerate()
            .find_map(|(at, one)| names[..at].iter().find(|it| place(it) == place(one)).map(|it| (one, it)))
            .expect("so many names have to meet somewhere");
        peaks.record(one, GB).unwrap();
        assert_eq!(peaks.expected(other), UNKNOWN);
        peaks.record(other, 2 * GB).unwrap();
        assert_eq!((peaks.expected(one), peaks.expected(other)), (UNKNOWN, 2 * GB + GB / 2));
        assert!(std::fs::metadata(dir.path().join("peaks")).unwrap().len() <= 1 << 18);
    }

    #[test]
    fn whatever_there_is_in_the_file_it_is_a_number() {
        let (_dir, peaks) = peaks();
        for peak in [u64::MAX, 0] {
            peaks.record("serde", peak).unwrap();
            assert_eq!(peaks.expected("serde"), u64::MAX);
        }
    }

    #[test]
    fn without_a_usable_file_it_is_cautious() {
        let (dir, _) = peaks();
        let peaks = Peaks::new(dir.path());
        assert!(peaks.record("serde", GB).is_err());
        assert_eq!(peaks.expected("serde"), UNKNOWN);
    }
}
