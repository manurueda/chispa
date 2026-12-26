//! What was recorded under each key: one file per key, with one line per record, the newest first.
//!
//! A line is the check of the rest of the line, and then the record and what it needs as JSON. The
//! file is never changed. Whoever adds a record writes a new file and puts it in place of the old one.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::time::SystemTime;

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};

use crate::Digest;
use crate::content::Check;
use crate::shelf::{Seen, Shelf};
use crate::temp::Temp;

/// A key that gets more records than this loses the oldest. ccache keeps as many.
const MOST: usize = 100;

#[derive(Debug)]
pub(crate) struct Records {
    pub(crate) shelf: Shelf,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Entry<R> {
    /// The blobs that the record needs, each with its check if we knew it.
    pub(crate) needs: Vec<(Digest, Option<Check>)>,
    pub(crate) record: R,
}

/// A record as [`crate::trim`] sees it, without knowing what it says.
pub(crate) struct Line {
    check: Check,
    pub(crate) size: u64,
    pub(crate) needs: Vec<Digest>,
}

impl Records {
    /// Everything under a key that is whole and has this shape, the newest first.
    pub(crate) fn read<R: DeserializeOwned>(&self, key: &Digest) -> Vec<Entry<R>> {
        let text = self.text(key).unwrap_or_default();
        whole_lines(&text).filter_map(|line| serde_json::from_slice(json(line)).ok()).collect()
    }

    pub(crate) fn add<R: Serialize>(&self, key: &Digest, entry: &Entry<R>) -> io::Result<()> {
        self.put(key, entry, MOST)
    }

    /// Records something in the place of all that there was under a key.
    pub(crate) fn replace<R: Serialize>(&self, key: &Digest, entry: &Entry<R>) -> io::Result<()> {
        self.put(key, entry, 1)
    }

    /// Records something, and keeps no more than `most` records under that key.
    fn put<R: Serialize>(&self, key: &Digest, entry: &Entry<R>, most: usize) -> io::Result<()> {
        let json = serde_json::to_vec(entry)?;
        let new = [seal(&json).as_bytes(), &json].concat();

        // Those who add at once take turns. Otherwise the last one would drop what the others added.
        let _alone = self.shelf.lock(key)?;
        let earlier = fs::read(self.shelf.path(key)).unwrap_or_default();
        let others = whole_lines(&earlier).filter(|line| *line != new).take(most - 1);
        self.write(key, &join([new.as_slice()].into_iter().chain(others)), SystemTime::now())
    }

    /// The whole records of a key. Looking at them is not using them.
    pub(crate) fn lines(&self, key: &Digest) -> Vec<Line> {
        let text = fs::read(self.shelf.path(key)).unwrap_or_default();
        let lines = whole_lines(&text).filter_map(|line| {
            let entry: Entry<IgnoredAny> = serde_json::from_slice(json(line)).ok()?;
            let needs = entry.needs.into_iter().map(|(blob, _)| blob).collect();
            Some(Line { check: Check::of(line), size: line.len() as u64 + 1, needs })
        });
        lines.collect()
    }

    /// Deletes some records of a key and says how many bytes that was. None if somebody used the key or
    /// added to it after it was `seen`.
    pub(crate) fn forget(&self, key: &Digest, seen: &Seen, gone: &[Line]) -> io::Result<Option<u64>> {
        let _alone = self.shelf.lock(key)?;
        if !self.shelf.is_as(key, seen) {
            return Ok(None);
        }
        let text = fs::read(self.shelf.path(key))?;
        let is_gone = |line: &[u8]| gone.iter().any(|gone| gone.check == Check::of(line));
        let left = join(whole_lines(&text).filter(|line| !is_gone(line)));
        // If the disk is so full that the shorter file does not fit, every record of the key goes.
        if left.is_empty() || self.write(key, &left, seen.used).is_err() {
            fs::remove_file(self.shelf.path(key))?;
            return Ok(Some(seen.size));
        }
        Ok(Some(seen.size.saturating_sub(left.len() as u64)))
    }

    fn write(&self, key: &Digest, text: &[u8], used: SystemTime) -> io::Result<()> {
        let temp = Temp::create(&self.shelf.make_folder(key)?, |path| File::create_new(path)?.write_all(text))?;
        temp.set_modified(used)?;
        temp.publish(&self.shelf.path(key))
    }

    /// The whole file of a key. Who asks for it is about to use it, and that is worth remembering.
    fn text(&self, key: &Digest) -> io::Result<Vec<u8>> {
        let path = self.shelf.path(key);
        let mut file = File::open(&path)?;
        let mut seen = Seen::of(&file.metadata()?)?;
        if seen.is_idle() {
            // Nobody replaces or deletes it while we hold the lock. Before that, somebody may have. Without it somebody
            // can delete now what this names, and then it is as if nobody had stored it.
            let _alone = self.shelf.lock(key);
            file = File::open(&path)?;
            seen = Seen::of(&file.metadata()?)?;
            // An answer is good even if we cannot remember that somebody asked for it.
            let _ = file.set_modified(SystemTime::now());
        }
        let mut text = vec![0; seen.size as usize];
        file.read_exact(&mut text)?;
        Ok(text)
    }
}

/// What a line starts with if the rest of it is this.
fn seal(json: &[u8]) -> String {
    format!("{} ", Check::of(json))
}

fn json(line: &[u8]) -> &[u8] {
    &line[seal(b"").len()..]
}

fn join<'a>(lines: impl Iterator<Item = &'a [u8]>) -> Vec<u8> {
    lines.flat_map(|line| [line, b"\n"]).collect::<Vec<_>>().concat()
}

/// Only the lines that are as they were written.
fn whole_lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.split(|byte| *byte == b'\n').filter(|line| {
        line.split_at_checked(seal(b"").len()).is_some_and(|(start, json)| start == seal(json).as_bytes())
    })
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use chispa_vandal::read_damaged;

    use super::*;
    use crate::desk::Desk;

    #[test]
    fn records_come_back_newest_first() {
        let desk = Desk::new();
        let (key, other) = (Digest::of(b"key"), Digest::of(b"other"));
        assert_eq!(desk.store.records::<String>(&key), [""; 0]);
        for record in ["one", "two\nlines", "three"] {
            desk.store.record(&key, &record, &[]).unwrap();
        }
        assert_eq!(desk.reopened().records::<String>(&key), ["three", "two\nlines", "one"]);
        assert_eq!(desk.store.records::<String>(&other), [""; 0]);
    }

    #[test]
    fn a_repeated_record_is_kept_once_and_the_oldest_of_many_go() {
        let desk = Desk::new();
        let key = Digest::of(b"key");
        for record in [1, 2, 1] {
            desk.store.record(&key, &record, &[]).unwrap();
        }
        assert_eq!(desk.store.records::<u32>(&key), [1, 2]);
        for record in 3..=120 {
            desk.store.record(&key, &record, &[]).unwrap();
        }
        assert_eq!(desk.store.records::<u32>(&key), (21..=120).rev().collect::<Vec<_>>());
    }

    #[test]
    fn a_record_can_take_the_place_of_all_the_others() {
        let desk = Desk::new();
        let (key, blob) = (Digest::of(b"key"), desk.put(b"rlib"));
        for record in [1, 2] {
            desk.store.record(&key, &record, &[]).unwrap();
        }
        desk.store.replace(&key, &3, &[blob]).unwrap();
        assert_eq!(desk.store.records::<u32>(&key), [3]);
        assert!(desk.store.replace(&key, &4, &[Digest::of(b"another rlib")]).is_err());
        assert_eq!(desk.store.records::<u32>(&key), [3], "without its blobs it is worse than the one that was there");
        desk.store.record(&key, &5, &[]).unwrap();
        assert_eq!(desk.store.records::<u32>(&key), [5, 3]);
    }

    #[test]
    fn a_damaged_record_is_skipped_and_the_others_stay() {
        let desk = Desk::new();
        let key = Digest::of(b"key");
        let all = ["three", "two", "one"];
        for record in all.iter().rev() {
            desk.store.record(&key, record, &[]).unwrap();
        }
        let path = desk.records(&key);
        let whole = fs::read(&path).unwrap();
        for bit in 0..whole.len() * 8 {
            let mut damaged = whole.clone();
            damaged[bit / 8] ^= 1 << (bit % 8);
            fs::write(&path, damaged).unwrap();
            let left = desk.store.records::<String>(&key);
            // Without its end of line, a line takes the next one with it.
            assert!((1..=2).contains(&left.len()), "bit {bit}: {left:?}");
            assert!(left.iter().all(|it| all.contains(&it.as_str())), "bit {bit}: {left:?}");
        }
        for cut in 0..whole.len() {
            fs::write(&path, &whole[..cut]).unwrap();
            let left = desk.store.records::<String>(&key);
            assert!(all.iter().zip(&left).all(|(it, left)| it == left), "cut at {cut}: {left:?}");
        }
        desk.store.record(&key, &"four", &[]).unwrap();
        assert_eq!(desk.store.records::<String>(&key)[0], "four", "a damaged file does not stop new ones");
    }

    #[test]
    fn a_damaged_file_breaks_nothing() {
        let desk = Desk::new();
        let (key, blob) = (Digest::of(b"key"), desk.put(b"rlib"));
        let all = ["one", "two", "three"];
        for record in all {
            desk.store.record(&key, &record, &[blob]).unwrap();
        }
        let path = desk.records(&key);
        read_damaged(&[fs::read(&path).unwrap()], move |bytes| {
            fs::write(&path, bytes).unwrap();
            assert!(desk.store.records::<String>(&key).iter().all(|it| all.contains(&it.as_str())));
            // And now as if somebody had written it on purpose.
            let lines = bytes.split(|it| *it == b'\n').filter_map(|it| it.get(seal(b"").len()..));
            fs::write(
                &path,
                join(lines.map(|it| [seal(it).as_bytes(), it].concat()).collect::<Vec<_>>().iter().map(|it| &it[..])),
            )
            .unwrap();
            let _ = desk.store.records::<String>(&key);
            for line in desk.store.records.lines(&key) {
                assert!(line.size <= bytes.len() as u64 + 1);
            }
        });
    }

    #[test]
    fn a_record_of_another_shape_is_skipped() {
        let desk = Desk::new();
        let key = Digest::of(b"key");
        desk.store.record(&key, &"text", &[]).unwrap();
        desk.store.record(&key, &7, &[]).unwrap();
        assert_eq!(desk.store.records::<u32>(&key), [7]);
        assert_eq!(desk.store.records::<String>(&key), ["text"]);
    }

    #[test]
    fn a_record_without_its_blobs_is_not_recorded() {
        let desk = Desk::new();
        let (key, there) = (Digest::of(b"key"), desk.put(b"rlib"));
        let missing = Digest::of(b"never stored");
        let error = desk.store.record(&key, &1, &[there, missing]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains(&missing.to_string()), "{error}");
        assert_eq!(desk.store.records::<u32>(&key), [0; 0]);
    }

    #[test]
    fn whoever_reads_a_record_can_check_its_blobs_quickly() {
        let desk = Desk::new();
        let (key, blob) = (Digest::of(b"key"), desk.put(b"rlib"));
        desk.store.record(&key, &1, &[blob]).unwrap();
        let later = desk.reopened();
        assert_eq!(later.blobs.check(&blob), None);
        assert_eq!(later.records::<u32>(&key), [1]);
        assert_eq!(later.blobs.check(&blob), Some(Check::of(b"rlib")));
    }

    #[test]
    fn those_who_add_at_once_take_turns() {
        let desk = Desk::new();
        let key = Digest::of(b"key");
        desk.store.record(&key, &"one", &[]).unwrap();
        // As if somebody were still adding the first one when we come with the second.
        let (path, aside) = (desk.records(&key), desk.path("aside"));
        let alone = desk.store.records.shelf.lock(&key).unwrap();
        fs::rename(&path, &aside).unwrap();
        thread::scope(|scope| {
            scope.spawn(|| desk.reopened().record(&key, &"two", &[]).unwrap());
            thread::sleep(Duration::from_millis(100));
            fs::rename(&aside, &path).unwrap();
            drop(alone);
        });
        assert_eq!(desk.store.records::<String>(&key), ["two", "one"]);
    }

    #[test]
    fn whoever_is_reading_does_not_see_the_file_change() {
        let desk = Desk::new();
        let key = Digest::of(b"key");
        desk.store.record(&key, &"one", &[]).unwrap();
        let before = fs::read(desk.records(&key)).unwrap();
        let mut reader = File::open(desk.records(&key)).unwrap();
        desk.store.record(&key, &"two", &[]).unwrap();
        let mut read = Vec::new();
        reader.read_to_end(&mut read).unwrap();
        assert_eq!(read, before);
    }
}
