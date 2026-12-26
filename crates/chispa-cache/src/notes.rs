//! What a crate looked like the last time that somebody compiled it here.
//!
//! It spares us reading again the files that are as they were, and it says what is not. Every crate of the
//! worktree has a small file of its own for this, next to its outputs.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use crate::beside;
use crate::roots::PROFILE;
use crate::stamp::{Moment, Stamp};

/// How something was. Only files and folders have a stamp, and only if it is good for the next time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Note(Option<Stamp>, Digest);

/// By the words that we would use to tell a person.
type All = BTreeMap<String, Note>;

/// Without a file, they only last as long as we do.
#[derive(Default)]
pub(crate) struct Notes {
    file: Option<PathBuf>,
    before: All,
    now: RefCell<All>,
}

impl Notes {
    /// Those of a crate, given the folder of its outputs and how their names start. Whoever wants them asks here. Our
    /// linker does too, which is another process and only hears what to make.
    pub fn of(out_dir: &Path, stem: &str) -> Self {
        Self::new(beside::ours(out_dir).join(format!("{stem}.chispa")))
    }

    /// Reads what somebody wrote in a file, if it can be understood.
    pub fn new(file: PathBuf) -> Self {
        let before = fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        Self { file: Some(file), before, now: RefCell::default() }
    }

    /// Whether this crate has been compiled here before.
    pub fn exist(&self) -> bool {
        !self.before.is_empty()
    }

    /// The digest of a file or folder that has this stamp now. It is only read if that is news.
    pub fn digest(&self, what: &str, stamp: Stamp, read: impl FnOnce() -> io::Result<Digest>) -> io::Result<Digest> {
        let is_known = |all: &All| all.get(what).filter(|it| it.0 == Some(stamp)).copied();
        let known = is_known(&self.now.borrow()).or_else(|| is_known(&self.before));
        let note = match known {
            Some(note) => note,
            None => {
                let now = Moment::now();
                let digest = read()?;
                // One that is as new as this can change again and not show it.
                Note(Some(stamp).filter(|it| it.is_older_than(now)), digest)
            }
        };
        self.now.borrow_mut().insert(what.into(), note);
        Ok(note.1)
    }

    /// Writes down something that has no stamp.
    pub fn add(&self, what: &str, digest: Digest) {
        self.now.borrow_mut().insert(what.into(), Note(None, digest));
    }

    /// The stamp and the digest of something that was looked at now.
    pub fn stamped(&self, what: &str) -> Option<(Stamp, Digest)> {
        let Note(stamp, digest) = *self.now.borrow().get(what)?;
        Some((stamp?, digest))
    }

    /// How everything was that somebody looked at now.
    pub fn all(&self) -> BTreeMap<String, Digest> {
        self.now.borrow().iter().map(|(what, note)| (what.clone(), note.1)).collect()
    }

    /// Something that is not as it was the last time.
    pub fn difference(&self) -> Option<String> {
        let now = self.now.borrow();
        let changed = now.iter().filter(|(what, now)| self.before.get(*what).is_some_and(|before| before.1 != now.1));
        // What Cargo makes only changes because of something else.
        let most_telling = changed.map(|(what, _)| what).min_by_key(|it| it.starts_with(PROFILE));
        most_telling.cloned()
    }

    /// Leaves everything that was looked at now for the next time.
    pub fn save(&self) -> io::Result<()> {
        let now = self.now.borrow();
        match &self.file {
            Some(file) if *now != self.before => beside::write(file, serde_json::to_vec(&*now)?),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;
    use tempfile::TempDir;

    use super::*;

    fn stamp(modified: i64) -> Stamp {
        Stamp::from([1, 2, modified, 4])
    }

    fn unread() -> io::Result<Digest> {
        panic!("nobody has to read this")
    }

    /// The notes of a crate after somebody has compiled it once.
    fn compiled() -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("leaf.chispa");
        let notes = Notes::new(file.clone());
        assert_eq!(notes.digest("src/lib.rs", stamp(1), || Ok(Digest::of(b"one"))).unwrap(), Digest::of(b"one"));
        assert_eq!(notes.digest("src/lib.rs", stamp(1), unread).unwrap(), Digest::of(b"one"));
        notes.add("$CC", Digest::of(b"clang"));
        assert_eq!(notes.difference(), None, "there is nothing to compare it with");
        notes.save().unwrap();
        (dir, file)
    }

    #[test]
    fn a_file_is_read_again_only_if_it_changed() {
        let (_dir, file) = compiled();
        let notes = Notes::new(file.clone());
        assert_eq!(notes.digest("src/lib.rs", stamp(1), unread).unwrap(), Digest::of(b"one"));
        assert_eq!(notes.digest("src/lib.rs", stamp(5), || Ok(Digest::of(b"two"))).unwrap(), Digest::of(b"two"));
        assert_eq!(notes.digest("src/lib.rs", stamp(5), unread).unwrap(), Digest::of(b"two"));
        notes.save().unwrap();
        assert_eq!(Notes::new(file).digest("src/lib.rs", stamp(5), unread).unwrap(), Digest::of(b"two"));
        let gone = Notes::new(PathBuf::from("/nowhere")).digest("x", stamp(1), || Err(io::ErrorKind::NotFound.into()));
        assert!(gone.is_err());
    }

    #[test]
    fn a_file_that_can_change_again_with_the_same_stamp_is_read_the_next_time_too() {
        let (_dir, file) = compiled();
        // It is as if somebody were writing it at this moment.
        let now = stamp(i64::MAX);
        for content in [b"one", b"two"] {
            let notes = Notes::new(file.clone());
            assert_eq!(notes.digest("src/lib.rs", now, || Ok(Digest::of(content))).unwrap(), Digest::of(content));
            notes.save().unwrap();
        }
    }

    #[test]
    fn they_say_what_is_not_the_same() {
        let (_dir, file) = compiled();
        let same = Notes::new(file.clone());
        same.digest("src/lib.rs", stamp(5), || Ok(Digest::of(b"one"))).unwrap();
        same.digest("src/new.rs", stamp(5), || Ok(Digest::of(b"new"))).unwrap();
        same.add("$CC", Digest::of(b"clang"));
        assert_eq!(same.difference(), None, "only its date changed");
        for (name, digest) in [("src/lib.rs", "two"), ("$CC", "gcc")] {
            let notes = Notes::new(file.clone());
            notes.add(name, Digest::of(digest.as_bytes()));
            assert_eq!(notes.difference().as_deref(), Some(name));
        }
    }

    #[test]
    fn what_somebody_did_is_said_before_what_came_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tool.chispa");
        let notes = |digest: &[u8], names: &[&str]| {
            let notes = Notes::new(file.clone());
            names.iter().for_each(|it| notes.add(it, Digest::of(digest)));
            notes.save().unwrap();
            notes.difference()
        };
        let names = ["<profile>/build/leaf/out/libleaf.rlib", "the library leaf"];
        assert_eq!(notes(b"one", &names), None);
        assert_eq!(notes(b"two", &names).as_deref(), Some(names[1]));
        assert_eq!(notes(b"three", &names[..1]).as_deref(), Some(names[0]));
    }

    #[test]
    fn damaged_ones_are_like_none() {
        let (_dir, file) = compiled();
        for damage in ["", "{", "[]", "{\"src/lib.rs\":3}"] {
            fs::write(&file, damage).unwrap();
            let notes = Notes::new(file.clone());
            assert_eq!(notes.digest("src/lib.rs", stamp(1), || Ok(Digest::of(b"read"))).unwrap(), Digest::of(b"read"));
        }
    }

    #[test]
    fn damaged_ones_break_nothing() {
        let (dir, file) = compiled();
        read_damaged(&[fs::read(&file).unwrap()], move |bytes| {
            fs::write(&file, bytes).unwrap();
            let notes = Notes::new(file.clone());
            assert!(notes.digest("src/lib.rs", stamp(1), || Ok(Digest::of(b"read"))).is_ok());
            let _ = (notes.exist(), notes.difference(), &dir);
        });
    }

    #[test]
    fn nothing_is_written_if_nothing_is_new() {
        let (_dir, file) = compiled();
        let written = Stamp::of(&file).unwrap();
        let notes = Notes::new(file.clone());
        notes.digest("src/lib.rs", stamp(1), unread).unwrap();
        notes.add("$CC", Digest::of(b"clang"));
        notes.save().unwrap();
        assert_eq!(Stamp::of(&file).unwrap(), written);
    }
}
