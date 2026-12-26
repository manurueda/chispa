//! How much memory a job will need, going by the last times.

use std::fs::{File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::PathBuf;

use crate::Permit;

/// Jobs that fit in the file. Two that fall in the same place take it from each other, and the one that has lost it is
/// unknown again. One machine has some thousands of jobs, and of so few hardly any two meet.
const PLACES: u64 = 1 << 17;

/// The memory that each job took at its peak, in a file that never has more than two megabytes.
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

    /// Bytes to ask for. Nothing for a job that is not known, or if the file is not usable.
    pub fn expected(&self, name: &str) -> Option<u64> {
        let last = File::open(&self.path).and_then(|file| last(&file, name)).ok().flatten();
        last.map(|peak| peak.saturating_add(peak / 4))
    }

    /// Learns from a job that has ended. More than last time counts at once, and less counts little by little: an edit
    /// takes less than the whole crate, and the next one may be all of it again.
    fn record(&self, name: &str, peak: u64) -> io::Result<()> {
        let mut options = OpenOptions::new();
        let file = options.read(true).write(true).create(true).truncate(false).mode(0o600).open(&self.path)?;
        let peak = last(&file, name)?.map_or(peak, |last| peak.max(last - last / 8));
        let (place, tag) = slot(name);
        file.write_all_at([tag, peak].map(u64::to_le_bytes).as_flattened(), place)
    }
}

impl Permit {
    /// Remembers for the next time what a job took at its peak while it had this permit. If it has not done all its
    /// work, because it failed or somebody stopped it, what takes the most may have been still to come. So that only
    /// counts if it took more than we thought.
    pub fn remember(&self, peaks: &Peaks, job: &str, peak: u64, is_done: bool) -> io::Result<()> {
        if is_done || peak > self.bytes() { peaks.record(job, peak) } else { Ok(()) }
    }
}

/// What the file says about a job, if that place is its own.
fn last(file: &File, name: &str) -> io::Result<Option<u64>> {
    let (place, tag) = slot(name);
    let mut bytes = [[0; 8]; 2];
    // Beyond the end of the file there is nothing to read, and the zeroes stay.
    file.read_at(bytes.as_flattened_mut(), place)?;
    let [whose, peak] = bytes.map(u64::from_le_bytes);
    Ok((whose == tag).then_some(peak))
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
    use std::time::Duration;

    use super::*;
    use crate::{Capacity, Permits, Priority, Request, Turn};

    const GB: u64 = 1 << 30;

    fn peaks() -> (tempfile::TempDir, Peaks) {
        let dir = tempfile::tempdir().unwrap();
        let peaks = Peaks::new(dir.path().join("peaks"));
        (dir, peaks)
    }

    #[test]
    fn it_asks_for_what_the_last_one_took_and_some_more() {
        let (_dir, peaks) = peaks();
        assert_eq!(peaks.expected("serde"), None);
        peaks.record("serde", 4 * GB).unwrap();
        assert_eq!(peaks.clone().expected("serde"), Some(5 * GB));
        assert_eq!(peaks.expected("syn"), None);
    }

    #[test]
    fn it_goes_up_at_once_and_comes_down_slowly() {
        let (_dir, peaks) = peaks();
        peaks.record("app", GB).unwrap();
        peaks.record("app", 8 * GB).unwrap();
        assert_eq!(peaks.expected("app"), Some(10 * GB));
        peaks.record("app", GB / 100).unwrap();
        assert!(peaks.expected("app") > Some(8 * GB), "one that had little to do says little");
        for _ in 0..30 {
            peaks.record("app", GB).unwrap();
        }
        assert_eq!(peaks.expected("app"), Some(GB + GB / 4));
    }

    #[test]
    fn what_is_cut_short_says_only_that_it_takes_more() {
        let (dir, peaks) = peaks();
        let permits = Permits::new(dir.path().join("permits"), Capacity { cores: 4, bytes: 16 * GB });
        let request =
            Request { name: "app".into(), client: 1, cores: 1, bytes: Some(4 * GB), priority: Priority::Answer };
        let Turn::Now(permit) = permits.ask(request, Duration::ZERO).unwrap() else { panic!("there is room") };
        let after = |peak, is_done| {
            permit.remember(&peaks, "app", peak, is_done).unwrap();
            peaks.expected("app")
        };
        assert_eq!(after(GB, false), None, "what takes the most may have been still to come");
        assert_eq!(after(4 * GB, true), Some(5 * GB));
        assert_eq!(after(GB, false), Some(5 * GB));
        assert_eq!(after(8 * GB, false), Some(10 * GB));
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
        assert_eq!(peaks.expected(other), None);
        peaks.record(other, 2 * GB).unwrap();
        assert_eq!((peaks.expected(one), peaks.expected(other)), (None, Some(2 * GB + GB / 2)));
        assert!(std::fs::metadata(dir.path().join("peaks")).unwrap().len() <= 1 << 21);
    }

    #[test]
    fn whatever_there_is_in_the_file_it_is_a_number() {
        let (_dir, peaks) = peaks();
        for peak in [u64::MAX, 0] {
            peaks.record("serde", peak).unwrap();
            assert_eq!(peaks.expected("serde"), Some(u64::MAX));
        }
    }

    #[test]
    fn without_a_usable_file_nothing_is_known() {
        let (dir, _) = peaks();
        let peaks = Peaks::new(dir.path());
        assert!(peaks.record("serde", GB).is_err());
        assert_eq!(peaks.expected("serde"), None);
    }
}
