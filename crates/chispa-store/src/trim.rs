//! Making room.
//!
//! Blobs that no record needs go first. Then go the records that were used longest ago, each with the
//! blobs that only it needed. What was used a moment ago may be in use right now, so it stays.
//!
//! What counts is what would come back. A blob that somebody has a clone of gives nothing back, and it saves
//! work like any other, so it stays until they delete theirs.
//!
//! Everybody else goes on working meanwhile. So there are two steps: look at everything and choose,
//! without holding any lock, and then delete one by one what nobody has used since that look.

use std::collections::{HashMap, HashSet};
use std::io;
use std::time::{Duration, SystemTime};

use crate::blobs::Blobs;
use crate::records::{Line, Records};
use crate::shelf::{REMEMBER_EVERY, Seen};
use crate::{Digest, Trimmed};

/// How long something counts as being in use since the last use that we remember. Whoever has stored a
/// blob has that long to record it. Whoever has read a record has at least half of it to restore its
/// blobs, because a use that comes too soon after another is not remembered. For those who take longer it
/// is as if nobody had stored it.
pub(crate) const IN_USE: Duration = REMEMBER_EVERY.saturating_mul(2);

/// What to delete so that the rest fits.
pub(crate) struct Plan {
    in_use_since: SystemTime,
    total: u64,
    keys: HashMap<Digest, Seen>,
    blobs: HashMap<Digest, Seen>,
    /// How many bytes would come back with each blob.
    own: HashMap<Digest, u64>,
    /// The records to delete, by key. A key without any has a file that is of no use to anybody.
    records_to_go: HashMap<Digest, Vec<Line>>,
    /// The blobs that no record needs, or will not when those are gone.
    blobs_to_go: Vec<Digest>,
}

impl Plan {
    pub(crate) fn new(blobs: &Blobs, records: &Records, limit: u64, in_use_since: SystemTime) -> io::Result<Self> {
        let (keys, seen) = (records.shelf.list()?, blobs.shelf.list()?);
        let own: HashMap<_, _> = seen.keys().map(|blob| (*blob, blobs.shelf.own_size(blob))).collect();
        let total = keys.values().map(|file| file.size).chain(own.values().copied()).sum();
        let (records_to_go, blobs_to_go) = Default::default();
        let mut plan = Self { in_use_since, total, keys, blobs: seen, own, records_to_go, blobs_to_go };
        if total > limit {
            plan.choose(records, limit);
        }
        Ok(plan)
    }

    fn choose(&mut self, records: &Records, limit: u64) {
        let mut needed: HashMap<Digest, usize> = HashMap::new();
        let mut candidates = Vec::new();
        for (key, seen) in &self.keys {
            let lines = records.lines(key);
            if lines.is_empty() {
                self.records_to_go.insert(*key, lines);
                continue;
            }
            for line in lines {
                line.needs.iter().for_each(|blob| *needed.entry(*blob).or_default() += 1);
                // Using a record means restoring all its blobs, so it is as old as the oldest of them.
                // Without one of them it is of no use.
                let uses =
                    line.needs.iter().map(|blob| self.blobs.get(blob).map_or(SystemTime::UNIX_EPOCH, |it| it.used));
                candidates.push((uses.min().unwrap_or(seen.used), *key, line));
            }
        }

        let mut left = self.total;
        for (blob, seen) in self.blobs.iter().filter(|(blob, _)| !needed.contains_key(blob)) {
            // Recent ones stay, but they do not count: they were on their way out last time, or are
            // about to get their record.
            left = left.saturating_sub(self.own[blob]);
            if seen.used < self.in_use_since {
                self.blobs_to_go.push(*blob);
            }
        }

        candidates.sort_unstable_by_key(|(used, key, _)| (*used, *key));
        for (used, key, line) in candidates {
            if left <= limit || used >= self.in_use_since {
                break;
            }
            if self.gives_nothing_back(&line) {
                continue;
            }
            // Somebody can have added some since we listed the files.
            left = left.saturating_sub(line.size);
            for blob in &line.needs {
                let count = needed.get_mut(blob).expect("this very line was counted");
                *count -= 1;
                if let (0, Some(own)) = (*count, self.own.get(blob)) {
                    left = left.saturating_sub(*own);
                    self.blobs_to_go.push(*blob);
                }
            }
            self.records_to_go.entry(key).or_default().push(line);
        }
    }

    /// Whether others have all that a record needs.
    fn gives_nothing_back(&self, line: &Line) -> bool {
        !line.needs.is_empty() && line.needs.iter().all(|blob| self.own.get(blob) == Some(&0))
    }

    /// Deletes what was chosen, except what somebody has used meanwhile. What cannot be deleted stays,
    /// and does not keep the rest from going.
    pub(crate) fn carry_out(self, blobs: &Blobs, records: &Records) -> Trimmed {
        let mut freed = 0;
        let mut in_use: HashSet<&Digest> = HashSet::new();
        for (key, lines) in &self.records_to_go {
            let seen = &self.keys[key];
            let gone = records.forget(key, seen, lines).unwrap_or(None);
            freed += gone.unwrap_or(0);
            // Whoever read this key a moment ago may be about to restore any of its blobs.
            if gone.is_none() || seen.used >= self.in_use_since {
                in_use.extend(lines.iter().flat_map(|line| &line.needs));
            }
        }
        for blob in &self.blobs_to_go {
            let seen = &self.blobs[blob];
            if in_use.contains(blob) {
                // No record leads to it any more, so nobody else will use it. It goes some other time.
                let _ = blobs.touch(blob);
            } else if blobs.shelf.remove(blob, seen).unwrap_or(false) {
                freed += self.own[blob];
            }
        }
        Trimmed { freed, left: self.total - freed }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use std::thread;
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::desk::{Desk, age, age_by};
    use crate::shelf::Shelf;
    use crate::{Digest, Trimmed};

    #[test]
    fn nothing_goes_while_everything_fits() {
        let desk = Desk::new();
        let result = desk.result("key", &[1; 1000], 24);
        let size = desk.size();
        assert_eq!(desk.store.trim(size).unwrap(), Trimmed { freed: 0, left: size });
        assert!(desk.answers(result));
    }

    #[test]
    fn what_was_used_longest_ago_goes_first() {
        let desk = Desk::new();
        let results = [("one", 48), ("two", 72), ("three", 24)]
            .map(|(key, hours)| desk.result(key, &[hours; 1000], hours.into()));
        let before = desk.size();
        let trimmed = desk.store.trim(before - 1).unwrap();
        assert_eq!(trimmed, Trimmed { freed: before - desk.size(), left: desk.size() });
        assert_eq!(results.map(|it| desk.answers(it)), [true, false, true]);
        assert!(!desk.blob(&results[1].1).exists() && !desk.records(&results[1].0).exists());
        assert_eq!(desk.store.trim(0).unwrap().freed, 0, "the others have just been used");
    }

    #[test]
    fn using_it_saves_it() {
        let desk = Desk::new();
        let [old, new] = [72, 24].map(|hours| desk.result(&hours.to_string(), &[hours; 1000], hours.into()));
        assert!(desk.answers(old));
        desk.store.trim(desk.size() - 1).unwrap();
        assert_eq!([old, new].map(|it| desk.answers(it)), [true, false]);
    }

    #[test]
    fn a_use_is_remembered_and_most_of_them_write_nothing() {
        let desk = Desk::new();
        let result = desk.result("key", b"rlib", 0);
        let files = [desk.records(&result.0), desk.blob(&result.1)];
        for (seconds, writes) in [(20, false), (90, true)] {
            let last = SystemTime::now() - Duration::from_secs(seconds);
            files.iter().for_each(|file| File::open(file).unwrap().set_modified(last).unwrap());
            let before = files.each_ref().map(|file| fs::metadata(file).unwrap().modified().unwrap());
            assert!(desk.answers(result));
            let after = files.each_ref().map(|file| fs::metadata(file).unwrap().modified().unwrap());
            assert_eq!([after[0] != before[0], after[1] != before[1]], [writes; 2], "used {seconds} seconds ago");
        }
    }

    /// The clock was ahead when somebody used it, and then it was set right.
    #[test]
    fn what_was_used_on_a_day_to_come_does_not_stay_until_then() {
        let desk = Desk::new();
        let [ahead, unused, usual] =
            ["ahead", "unused", "usual"].map(|it| desk.result(it, it.repeat(99).as_bytes(), 1));
        let day_to_come = SystemTime::now() + Duration::from_secs(1000 * 24 * 3600);
        let files = |it: &(Digest, Digest)| [desk.records(&it.0), desk.blob(&it.1)];
        for file in [ahead, unused].iter().flat_map(files) {
            File::open(file).unwrap().set_modified(day_to_come).unwrap();
        }
        assert!(desk.answers(ahead));
        for file in files(&ahead) {
            assert!(fs::metadata(&file).unwrap().modified().unwrap() < day_to_come, "now somebody knows when");
        }
        desk.store.trim(desk.size() - 1).unwrap();
        assert_eq!([ahead, unused, usual].map(|it| desk.answers(it)), [true, false, true]);
    }

    #[test]
    fn a_blob_stays_while_a_record_needs_it() {
        let desk = Desk::new();
        let shared = desk.put(b"shared");
        let [old, new] = [72, 24].map(|hours: u8| {
            let (key, own) = (Digest::of(&[hours]), desk.put(&[hours; 1000]));
            desk.store.record(&key, &u64::from(hours), &[own, shared]).unwrap();
            age(&desk.blob(&own), hours.into());
            age(&desk.records(&key), hours.into());
            (key, own)
        });
        age(&desk.blob(&shared), 24);
        desk.store.trim(desk.size() - 1).unwrap();
        assert_eq!([old, new].map(|it| desk.answers(it)), [false, true]);
        assert!(desk.answers((new.0, shared)));
        [new.1, shared].iter().for_each(|blob| age(&desk.blob(blob), 1));
        age(&desk.records(&new.0), 1);
        assert_eq!(desk.store.trim(0).unwrap().left, 0, "and goes with the last one");
        assert_eq!(desk.size(), 0);
    }

    #[test]
    fn whoever_has_just_read_a_record_can_restore_its_blobs() {
        let desk = Desk::new();
        let (key, blob) = desk.result("key", b"rlib", 24);
        let reader = desk.reopened();
        assert_eq!(reader.records::<u64>(&key), [24]);
        desk.store.trim(0).unwrap();
        assert!(reader.restore(&blob, &desk.path("out")).unwrap());
    }

    /// Where many people edit, what they made in ten minutes can be more than the limit.
    #[test]
    fn what_was_used_some_minutes_ago_is_not_in_use_any_more() {
        let desk = Desk::new();
        let results = [180, 30].map(|seconds: u64| {
            let result = desk.result(&seconds.to_string(), &[seconds as u8; 1000], 0);
            let files = [desk.records(&result.0), desk.blob(&result.1)];
            files.iter().for_each(|file| age_by(file, Duration::from_secs(seconds)));
            result
        });
        desk.store.trim(0).unwrap();
        assert_eq!(results.map(|it| desk.answers(it)), [false, true]);
    }

    /// Somebody took so long that nobody could know that the result was in use.
    #[test]
    fn whoever_is_too_slow_hears_that_the_rest_is_gone() {
        let desk = Desk::new();
        let (key, blobs) = (Digest::of(b"key"), [desk.put(b"rmeta"), desk.put(b"rlib")]);
        desk.store.record(&key, &1, &blobs).unwrap();
        let reader = desk.reopened();
        assert_eq!(reader.records::<u64>(&key), [1]);
        let outputs = ["rmeta", "rlib"].map(|it| desk.file(it, b"before"));
        assert!(reader.restore(&blobs[0], &outputs[0]).unwrap());
        desk.store.trim_since(0, SystemTime::now() + Duration::from_secs(1)).unwrap();
        assert!(!reader.restore(&blobs[1], &outputs[1]).unwrap());
        assert_eq!(outputs.map(|it| fs::read(it).unwrap()), [&b"rmeta"[..], b"before"]);
        assert_eq!(desk.left_half_way(), 0);
    }

    #[test]
    fn a_blob_that_goes_while_somebody_copies_it_is_whole_or_gone() {
        let desk = Desk::new();
        let bytes: Vec<_> = (0..300_000).map(|it: u32| it as u8).collect();
        let (source, digest) = (desk.file("source", &bytes), Digest::of(&bytes));
        let (is_over, copied, gone) = (AtomicBool::new(false), AtomicUsize::new(0), AtomicUsize::new(0));
        thread::scope(|scope| {
            for reader in 0..2 {
                let (desk, bytes, is_over, copied, gone) = (&desk, &bytes, &is_over, &copied, &gone);
                scope.spawn(move || {
                    let out = desk.path(&format!("out{reader}"));
                    while !is_over.load(SeqCst) {
                        let is_there = desk.store.restore(&digest, &out).unwrap();
                        assert!(!is_there || fs::read(&out).unwrap() == *bytes);
                        if is_there { copied } else { gone }.fetch_add(1, SeqCst);
                    }
                });
            }
            for _ in 0..300 {
                desk.store.put(&source).unwrap();
                fs::remove_file(desk.blob(&digest)).unwrap();
            }
            is_over.store(true, SeqCst);
        });
        let (copied, gone) = (copied.into_inner(), gone.into_inner());
        assert!(copied > 0 && gone > 0, "{copied} copied and {gone} gone: nobody competed");
        assert_eq!(desk.left_half_way(), 0);
    }

    /// The disk gets nothing back for a blob while somebody has a clone of it.
    #[test]
    #[cfg(target_vendor = "apple")]
    fn what_somebody_else_has_too_stays_until_they_delete_theirs() {
        let desk = Desk::new();
        let [shared, alone] = [1, 2].map(|it| desk.result(&it.to_string(), &[it; 100_000], 72));
        let all = desk.size();
        assert!(desk.store.restore(&shared.1, &desk.path("clone")).unwrap());
        age(&desk.blob(&shared.1), 72);
        assert_eq!(desk.store.trim(u64::MAX).unwrap().left, all - 100_000);

        desk.store.trim(0).unwrap();
        let there = || [shared, alone].map(|it| desk.blob(&it.1).exists());
        assert_eq!(there(), [true, false]);

        fs::remove_file(desk.path("clone")).unwrap();
        assert_eq!(desk.store.trim(0).unwrap().left, 0);
        assert_eq!(there(), [false; 2]);
    }

    #[test]
    fn whoever_has_just_stored_a_blob_can_record_it() {
        let desk = Desk::new();
        let source = desk.file("source", b"new");
        age(&source, 24);
        let (key, new) = (Digest::of(b"key"), desk.store.put(&source).unwrap());
        let (_, old) = desk.result("other key", b"old", 24);
        desk.reopened().trim(0).unwrap();
        assert!(!desk.blob(&old).exists());
        desk.store.record(&key, &1, &[new]).unwrap();
        desk.store.trim(0).unwrap();
        assert!(desk.answers((key, new)));
    }

    #[test]
    fn an_old_blob_that_is_recorded_again_is_recent() {
        let desk = Desk::new();
        let (_, blob) = desk.result("old key", b"rlib", 24);
        let key = Digest::of(b"new key");
        desk.store.record(&key, &1, &[blob]).unwrap();
        desk.store.trim(0).unwrap();
        assert!(desk.answers((key, blob)));
    }

    #[test]
    fn old_versions_go_although_their_key_is_in_use() {
        let desk = Desk::new();
        let key = Digest::of(b"a crate that somebody edits");
        let versions = [72, 48, 24, 0].map(|hours: u8| {
            let blob = desk.put(&[hours; 1000]);
            desk.store.record(&key, &hours, &[blob]).unwrap();
            age(&desk.blob(&blob), hours.into());
            blob
        });
        let there = || versions.map(|blob| desk.blob(&blob).exists());
        let limit = desk.size() / 2 + 100;
        for time in ["first", "second"] {
            desk.store.trim(limit).unwrap();
            assert_eq!(desk.store.records::<u8>(&key), [0, 24], "{time}");
            assert_eq!(there(), [true; 4], "{time}: whoever read the key before can be restoring any of them");
        }
        versions[..2].iter().for_each(|blob| age(&desk.blob(blob), 1));
        assert!(desk.store.trim(limit).unwrap().left <= limit);
        assert_eq!(there(), [false, false, true, true]);
    }

    #[test]
    fn making_room_in_a_key_is_not_using_it() {
        let desk = Desk::new();
        let key = Digest::of(b"key");
        for hours in [72, 24] {
            let blob = desk.put(&[hours; 1000]);
            desk.store.record(&key, &hours, &[blob]).unwrap();
            age(&desk.blob(&blob), hours.into());
        }
        age(&desk.records(&key), 24);
        let used = || fs::metadata(desk.records(&key)).unwrap().modified().unwrap();
        let before = used();
        desk.store.trim(desk.size() - 1).unwrap();
        assert_eq!(desk.store.records.lines(&key).len(), 1);
        assert_eq!(used(), before);
        assert_eq!(desk.store.trim(0).unwrap().left, 0);
    }

    #[test]
    fn what_no_record_needs_goes_first() {
        let desk = Desk::new();
        let result = desk.result("key", &[1; 1000], 72);
        let forgotten = desk.put(&[2; 1000]);
        age(&desk.blob(&forgotten), 1);
        desk.store.trim(desk.size() - 1).unwrap();
        assert!(!desk.blob(&forgotten).exists());
        assert!(desk.answers(result));
    }

    #[test]
    fn what_is_used_after_looking_is_not_deleted() {
        let desk = Desk::new();
        let [read, recorded, stored, unused] = [1, 2, 3, 4].map(|it| desk.result(&it.to_string(), &[it; 1000], 24));
        let store = &desk.store;
        let plan = Plan::new(&store.blobs, &store.records, 0, SystemTime::now() - IN_USE).unwrap();

        let other = desk.reopened();
        assert_eq!(other.records::<u64>(&read.0), [24]);
        let new_key = Digest::of(b"new key");
        other.record(&new_key, &1, &[recorded.1]).unwrap();
        other.put(&desk.file("source", &[3; 1000])).unwrap();

        plan.carry_out(&store.blobs, &store.records);
        assert!(other.restore(&read.1, &desk.path("out")).unwrap());
        assert!(desk.answers((new_key, recorded.1)));
        assert!(desk.blob(&stored.1).exists());
        assert!(!desk.blob(&unused.1).exists());
    }

    #[test]
    fn a_file_without_whole_records_goes() {
        let desk = Desk::new();
        let (key, _) = desk.result("key", b"rlib", 24);
        fs::write(desk.records(&key), "damaged").unwrap();
        age(&desk.records(&key), 24);
        desk.store.trim(0).unwrap();
        assert_eq!(desk.size(), 0);
    }

    /// Somebody has built once with `sudo`, and only the system can enter the folders that this made.
    #[test]
    fn a_folder_that_we_may_not_enter_does_not_stop_it() {
        let desk = Desk::new();
        let [theirs, ours] = ["theirs", "ours"].map(|it| desk.result(it, it.as_bytes(), 24));
        let folders = |(key, blob)| [desk.records(&key), desk.blob(&blob)].map(|it| it.with_file_name(""));
        assert!(folders(theirs).iter().zip(&folders(ours)).all(|(one, other)| one != other));
        let allow = |mode| {
            folders(theirs).iter().for_each(|it| fs::set_permissions(it, Permissions::from_mode(mode)).unwrap());
        };
        allow(0);
        let trimmed = desk.store.trim(0);
        allow(0o700);
        assert!(trimmed.unwrap().freed > 0);
        assert!(!desk.records(&ours.0).exists() && !desk.blob(&ours.1).exists());
    }

    #[test]
    fn the_files_of_others_do_not_stop_it() {
        let desk = Desk::new();
        let (key, blob) = desk.result("key", b"rlib", 24);
        // Finder leaves one wherever somebody looks.
        for folder in
            [desk.root().join("blobs"), desk.blob(&blob).with_file_name(""), desk.records(&key).with_file_name("")]
        {
            fs::write(folder.join(".DS_Store"), "").unwrap();
        }
        desk.store.trim(0).unwrap();
        assert!(!desk.blob(&blob).exists());
    }

    #[test]
    fn it_cleans_up_after_the_dead_and_only_after_them() {
        let desk = Desk::new();
        let result = desk.result("key", b"rlib", 24);
        let _alive = desk.store.flight(&Digest::of(b"alive")).unwrap();
        let flights = desk.root().join("flights");
        fs::write(flights.join(Digest::of(b"dead").to_string()), "").unwrap();
        for file in [desk.blob(&result.1), desk.records(&result.0)] {
            fs::write(file.with_file_name(".chispa-1-1"), "half").unwrap();
        }
        desk.store.trim(u64::MAX).unwrap();
        assert_eq!(fs::read_dir(&flights).unwrap().count(), 1);
        assert_eq!(desk.left_half_way(), 2, "somebody can still be writing a recent file");
        desk.store.trim_since(u64::MAX, SystemTime::now() + Duration::from_secs(1)).unwrap();
        assert_eq!(desk.left_half_way(), 0);
        assert!(desk.answers(result));
    }

    #[test]
    fn nobody_loses_what_they_are_using_while_it_deletes() {
        let desk = Desk::new();
        let (used, gone) = (AtomicUsize::new(0), AtomicUsize::new(0));
        for round in 0..40 {
            // Everything is old, so whoever comes first decides: the one who uses it or the one who deletes it.
            let results =
                [0, 1, 2, 3, 4, 5, 6, 7].map(|it: u8| desk.result(&format!("{round} {it}"), &[round, it], 24));
            let start = Barrier::new(3);
            thread::scope(|scope| {
                scope.spawn(|| {
                    let store = desk.reopened();
                    let plan = Plan::new(&store.blobs, &store.records, 0, SystemTime::now() - IN_USE).unwrap();
                    start.wait();
                    plan.carry_out(&store.blobs, &store.records);
                });
                for user in 0..2 {
                    let (desk, start, results, used, gone) = (&desk, &start, &results, &used, &gone);
                    scope.spawn(move || {
                        let (store, out) = (desk.reopened(), desk.path(&format!("out{user}")));
                        start.wait();
                        for (key, blob) in results.iter().skip(user).step_by(2) {
                            if store.records::<u64>(key).is_empty() {
                                gone.fetch_add(1, SeqCst);
                            } else {
                                used.fetch_add(1, SeqCst);
                                assert!(store.restore(blob, &out).unwrap(), "its record was there");
                            }
                        }
                    });
                }
            });
        }
        let (used, gone) = (used.into_inner(), gone.into_inner());
        assert!(used > 0 && gone > 0, "{used} used and {gone} gone: nobody competed");
        println!("{used} used, {gone} gone");
    }

    /// Starts something, deletes a file as `trim` does, and says how it went. If it did not wait for the
    /// lock it was over before the file was deleted.
    fn while_deleting<T: Send>(shelf: &Shelf, name: &Digest, start: impl FnOnce() -> T + Send) -> T {
        let alone = shelf.lock(name).unwrap();
        thread::scope(|scope| {
            let started = scope.spawn(start);
            thread::sleep(Duration::from_millis(100));
            fs::remove_file(shelf.path(name)).unwrap();
            drop(alone);
            started.join().unwrap()
        })
    }

    #[test]
    fn whoever_comes_during_a_deletion_waits_for_it() {
        let desk = Desk::new();
        let (store, other) = (&desk.store, desk.reopened());

        let (key, blob) = desk.result("key", b"rlib", 24);
        let read = while_deleting(&store.records.shelf, &key, || other.records::<u64>(&key));
        assert_eq!(read, [0; 0], "it read a record that was going away");

        let recorded = while_deleting(&store.blobs.shelf, &blob, || other.record(&key, &1, &[blob]));
        assert!(recorded.is_err(), "it recorded a blob that was going away");

        let blob = desk.put(b"rlib");
        while_deleting(&store.blobs.shelf, &blob, || other.put(&desk.file("source", b"rlib"))).unwrap();
        assert!(desk.blob(&blob).exists(), "it stored a blob where another was going away");
    }
}
