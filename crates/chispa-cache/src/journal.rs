//! What happened with every compile, one line each, for whoever asks why something was compiled again. And the same for
//! every test program, in a file of its own.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// When the file is larger than this it becomes the old one, and a new one starts.
const LIMIT: u64 = 16 << 20;

/// What happened with one compile, or with one test program.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Seconds since 1970, when it was over.
    pub at: u64,
    /// The name of the crate, or what was asked.
    pub what: String,
    /// The directory where Cargo ran the compiler, or the worktree of a test program.
    pub here: PathBuf,
    /// How it went.
    pub outcome: Outcome,
    /// Why there was nothing to reuse, in words.
    pub why: Option<String>,
    /// Why nobody else can use the result, in words.
    pub unshared: Option<String>,
    /// How long Cargo waited for us, in milliseconds. That includes waiting for a turn, but not a build script that we
    /// left alone. Of a test program, how long it was until we knew what it says.
    pub took: u64,
    /// Processor time that the compiler or the build script needed, now or when somebody saw it, in milliseconds. 0 if
    /// nobody has. Of a test program, how long it ran.
    pub cost: u64,
    /// Whether it started from what it remembers in another worktree.
    #[serde(default)]
    pub resumed: bool,
}

/// How a compile went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Outcome {
    /// It was there already.
    Reused,
    /// It is a program, and only its libraries had changed. The compiler did not run, and the linker did.
    Linked,
    /// It was compiled, and now it is there for the others.
    Kept,
    /// It was compiled, and it is only good for the worktree where it was made.
    Tied,
    /// It was compiled, and it is not good for anybody else, not even there.
    Alone,
    /// The compiler found errors.
    Failed,
    /// Cargo did not ask for it. What was in the cache was compiled once more, and it was right.
    Checked,
    /// The same, for something that never comes out the same, so nobody can tell. `why` says in what.
    Restless,
    /// The same, and the cache was wrong. `why` says in what.
    Wrong,
}

impl Outcome {
    /// Whether it only looked whether the cache is right.
    fn is_check(self) -> bool {
        matches!(self, Self::Checked | Self::Restless | Self::Wrong)
    }
}

/// Everything that a cache wrote down.
pub struct Journal(PathBuf);

/// What the journal says when added up.
#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    /// How many compiles went each way.
    pub outcomes: BTreeMap<Outcome, usize>,
    /// The same for what was compiled once more to see whether the cache is right.
    pub checks: BTreeMap<Outcome, usize>,
    /// Processor time that nobody had to spend again, in milliseconds.
    pub saved: u64,
    /// How many compiles started from what the compiler remembers in another worktree.
    pub resumed: usize,
    /// Why crates were compiled, the most common reason first.
    pub why: Vec<(String, usize)>,
    /// Why results were not shared, the most common reason first.
    pub unshared: Vec<(String, usize)>,
}

impl Journal {
    /// The journal of the cache in a directory.
    pub fn new(cache: &Path) -> Self {
        Self(cache.join("journal"))
    }

    /// The one of the test programs.
    pub fn of_tests(cache: &Path) -> Self {
        Self(cache.join("tests"))
    }

    /// Adds a line. Many processes do it at once, and the system keeps each line whole.
    pub fn add(&self, entry: &Entry) -> io::Result<()> {
        let mut line = serde_json::to_vec(entry)?;
        line.push(b'\n');
        let mut file = File::options().append(true).create(true).mode(0o600).open(&self.0)?;
        if file.metadata()?.len() > LIMIT {
            fs::rename(&self.0, self.old())?;
        }
        file.write_all(&line)
    }

    /// The entries that are left, the oldest first. Lines we do not understand are skipped.
    pub fn entries(&self) -> Vec<Entry> {
        let read = |file: &Path| fs::read(file).unwrap_or_default();
        let text = [read(&self.old()), read(&self.0)].concat();
        text.split(|it| *it == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect()
    }

    /// Forgets everything.
    pub(crate) fn clear(&self) -> io::Result<()> {
        [self.0.clone(), self.old()].into_iter().try_for_each(|file| match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        })
    }

    fn old(&self) -> PathBuf {
        self.0.with_extension("old")
    }
}

/// Adds up some entries.
pub fn summary(entries: &[Entry]) -> Summary {
    let mut summary = Summary {
        why: most_common(entries.iter().filter(|it| !it.outcome.is_check()).filter_map(|it| it.why.as_ref())),
        unshared: most_common(entries.iter().filter_map(|it| it.unshared.as_ref())),
        ..Summary::default()
    };
    for entry in entries {
        let all = if entry.outcome.is_check() { &mut summary.checks } else { &mut summary.outcomes };
        *all.entry(entry.outcome).or_default() += 1;
        summary.resumed += usize::from(entry.resumed);
        if entry.outcome == Outcome::Reused {
            summary.saved = summary.saved.saturating_add(entry.cost);
        }
    }
    summary
}

fn most_common<'a>(reasons: impl Iterator<Item = &'a String>) -> Vec<(String, usize)> {
    let mut times = BTreeMap::new();
    reasons.for_each(|it| *times.entry(it.clone()).or_default() += 1);
    let mut reasons: Vec<_> = times.into_iter().collect();
    reasons.sort_by_key(|(_, times)| Reverse(*times));
    reasons
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    fn entry(what: &str, outcome: Outcome, reason: &str) -> Entry {
        let reason = Some(reason.to_owned());
        let (why, unshared) = if outcome == Outcome::Alone { (None, reason) } else { (reason, None) };
        let resumed = outcome == Outcome::Kept;
        Entry { at: 1, what: what.into(), here: "/w".into(), outcome, why, unshared, took: 5, cost: 1000, resumed }
    }

    #[test]
    fn what_was_written_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::new(dir.path());
        assert_eq!(journal.entries(), []);
        let entries = [entry("leaf", Outcome::Reused, ""), entry("mid", Outcome::Kept, "leaf\nis not the same")];
        entries.iter().for_each(|it| journal.add(it).unwrap());
        fs::OpenOptions::new().append(true).open(dir.path().join("journal")).unwrap().write_all(b"garbage\n").unwrap();
        journal.add(&entries[0]).unwrap();
        assert_eq!(journal.entries(), [&entries[..], &entries[..1]].concat());
    }

    #[test]
    fn a_damaged_journal_breaks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::new(dir.path());
        journal.add(&entry("leaf", Outcome::Reused, "")).unwrap();
        journal.add(&entry("mid", Outcome::Reused, "leaf is not the same")).unwrap();
        read_damaged(&[fs::read(&journal.0).unwrap()], move |bytes| {
            fs::write(&journal.0, bytes).unwrap();
            let _ = summary(&journal.entries());
            let _ = &dir;
        });
    }

    #[test]
    fn it_does_not_grow_without_end() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::new(dir.path());
        // Without so many lines, because to read all of them takes longer than everything else.
        fs::write(dir.path().join("journal"), [vec![b' '; LIMIT as usize], b"\n".into()].concat()).unwrap();
        for what in ["last of the old", "first of the new"] {
            journal.add(&entry(what, Outcome::Reused, "")).unwrap();
        }
        assert!(fs::metadata(dir.path().join("journal")).unwrap().len() < 1000);
        assert_eq!(journal.entries().len(), 2, "both files count");
    }

    #[test]
    fn a_summary_says_what_was_saved_and_what_was_not_and_why() {
        let found = summary(&[
            Entry { why: None, ..entry("leaf", Outcome::Reused, "") },
            Entry { why: None, ..entry("mid", Outcome::Reused, "") },
            entry("app", Outcome::Kept, "app/src/main.rs is not the same"),
            entry("here", Outcome::Alone, "it has its directory inside"),
            entry("there", Outcome::Alone, "it has its directory inside"),
            entry("leaf", Outcome::Checked, ""),
            entry("mid", Outcome::Wrong, "libmid.rlib is not the same"),
        ]);
        assert_eq!(found.outcomes, [(Outcome::Reused, 2), (Outcome::Kept, 1), (Outcome::Alone, 2)].into());
        assert_eq!(found.checks, [(Outcome::Checked, 1), (Outcome::Wrong, 1)].into());
        assert_eq!((found.saved, found.resumed), (2000, 1));
        assert_eq!(found.why, [("app/src/main.rs is not the same".into(), 1)]);
        assert_eq!(found.unshared, [("it has its directory inside".into(), 2)]);
    }
}
