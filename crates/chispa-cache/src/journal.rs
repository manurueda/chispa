//! What happened with every compile, one line each, for whoever asks why something was compiled again. And the same for
//! every test program, in a file of its own.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::nameless::without_names;
use crate::room;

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
    /// Why nobody else can use the result, or not everybody, in words.
    pub unshared: Option<String>,
    /// How long Cargo waited for us, in milliseconds. That includes waiting for a turn, but not a build script that we
    /// left alone. Of a test program, how long it was until we knew what it says.
    pub took: u64,
    /// How much of that was only waiting for others.
    pub waited: Waited,
    /// Processor time that the compiler or the build script needed, now or when somebody saw it, in milliseconds. 0 if
    /// nobody has. Of a test program, how long it ran.
    pub cost: u64,
    /// Whether it started from what it remembers in another worktree.
    pub resumed: bool,
}

/// How long something waited for others, in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waited {
    /// For its turn, because the builds of this machine had enough to do.
    pub for_a_turn: u64,
    /// For somebody who was doing the same, or who had to find out first how much memory it takes.
    pub for_the_same: u64,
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

impl Entry {
    /// What somebody spent on it now, in milliseconds.
    fn work(&self) -> u64 {
        if self.outcome.is_work() { self.cost } else { 0 }
    }

    /// One of its reasons, if there is one, with what that took.
    fn cause(&self, reason: &Option<String>) -> Option<Cause> {
        Some(Cause { reason: reason.clone()?, times: 1, cpu_ms: self.work() })
    }
}

impl Outcome {
    /// Whether it only looked whether the cache is right.
    fn is_check(self) -> bool {
        matches!(self, Self::Checked | Self::Restless | Self::Wrong)
    }

    /// Whether somebody did the work now. If not, what it cost is what it had cost whoever did it.
    fn is_work(self) -> bool {
        matches!(self, Self::Kept | Self::Tied | Self::Alone | Self::Failed)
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
    /// How long all of them together waited for others.
    pub waited: Waited,
    /// The time of what somebody had to do, in milliseconds.
    pub spent: u64,
    /// How many compiles started from what the compiler remembers in another worktree.
    pub resumed: usize,
    /// Why crates were compiled, what took most first.
    pub why: Vec<Cause>,
    /// Why results were not shared, what took most first.
    pub unshared: Vec<Cause>,
}

/// Why something had to be done, and how much that is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cause {
    /// In words.
    pub reason: String,
    /// How often.
    pub times: usize,
    /// The processor time that it took, in milliseconds. Of a test program, how long it ran.
    pub cpu_ms: u64,
}

impl Journal {
    /// Whether what build scripts do is in it. Where nobody can look into programs we leave them alone, and then nobody
    /// knows here that they have run.
    pub const fn has_scripts() -> bool {
        chispa_witness::can_look()
    }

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
        [&self.0, &self.old()].into_iter().try_for_each(|it| room::forget(it))
    }

    fn old(&self) -> PathBuf {
        self.0.with_extension("old")
    }
}

impl Summary {
    /// The same for somebody who must not learn what things are called here.
    pub fn without_names(self) -> Self {
        let hidden_one = |it: Cause| Cause { reason: without_names(&it.reason), ..it };
        let hidden = |all: Vec<Cause>| causes(all.into_iter().map(hidden_one));
        Self { why: hidden(self.why), unshared: hidden(self.unshared), ..self }
    }
}

/// Adds up some entries.
pub fn summary(entries: &[Entry]) -> Summary {
    let compiles = entries.iter().filter(|it| !it.outcome.is_check());
    let mut summary = Summary {
        why: causes(compiles.filter_map(|it| it.cause(&it.why))),
        unshared: causes(entries.iter().filter_map(|it| it.cause(&it.unshared))),
        ..Summary::default()
    };
    for entry in entries {
        let all = if entry.outcome.is_check() { &mut summary.checks } else { &mut summary.outcomes };
        *all.entry(entry.outcome).or_default() += 1;
        summary.resumed += usize::from(entry.resumed);
        summary.waited.for_a_turn = summary.waited.for_a_turn.saturating_add(entry.waited.for_a_turn);
        summary.waited.for_the_same = summary.waited.for_the_same.saturating_add(entry.waited.for_the_same);
        if entry.outcome == Outcome::Reused {
            summary.saved = summary.saved.saturating_add(entry.cost);
        }
        summary.spent = summary.spent.saturating_add(entry.work());
    }
    summary
}

/// Adds up those with the same reason. A hundred small crates can take less than a large one, so what took most goes
/// first, and not what happened most often.
fn causes(all: impl Iterator<Item = Cause>) -> Vec<Cause> {
    let mut sums = BTreeMap::<String, (usize, u64)>::new();
    for Cause { reason, times, cpu_ms } in all {
        let sum = sums.entry(reason).or_default();
        *sum = (sum.0 + times, sum.1.saturating_add(cpu_ms));
    }
    let cause = |(reason, (times, cpu_ms))| Cause { reason, times, cpu_ms };
    let mut causes: Vec<_> = sums.into_iter().map(cause).collect();
    causes.sort_by_key(|it| Reverse((it.cpu_ms, it.times)));
    causes
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use chispa_vandal::read_damaged;

    use super::*;

    fn entry(what: &str, outcome: Outcome, reason: &str) -> Entry {
        let reason = Some(reason.to_owned());
        let (why, unshared) = if outcome == Outcome::Alone { (None, reason) } else { (reason, None) };
        let resumed = outcome == Outcome::Kept;
        let waited = Waited { for_a_turn: 3, for_the_same: 1 };
        Entry {
            at: 1,
            what: what.into(),
            here: "/w".into(),
            outcome,
            why,
            unshared,
            took: 5,
            waited,
            cost: 1000,
            resumed,
        }
    }

    #[test]
    fn what_was_written_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::new(dir.path());
        assert_eq!(journal.entries(), []);
        let entries = [entry("leaf", Outcome::Reused, ""), entry("mid", Outcome::Kept, "leaf\nis not the same")];
        entries.iter().for_each(|it| journal.add(it).unwrap());
        // The second one is of a version that wrote down less.
        let others = b"garbage\n{\"at\":1,\"what\":\"leaf\"}\n";
        fs::OpenOptions::new().append(true).open(dir.path().join("journal")).unwrap().write_all(others).unwrap();
        journal.add(&entries[0]).unwrap();
        assert_eq!(journal.entries(), [&entries[..], &entries[..1]].concat());
        let mode = fs::metadata(&journal.0).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "it says what somebody works on");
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
            entry("tool", Outcome::Alone, "a macro asked for the time"),
            entry("there", Outcome::Alone, "it has its directory inside"),
            entry("leaf", Outcome::Checked, ""),
            entry("mid", Outcome::Wrong, "libmid.rlib is not the same"),
        ]);
        assert_eq!(found.outcomes, [(Outcome::Reused, 2), (Outcome::Kept, 1), (Outcome::Alone, 3)].into());
        assert_eq!(found.checks, [(Outcome::Checked, 1), (Outcome::Wrong, 1)].into());
        assert_eq!(found.waited, Waited { for_a_turn: 24, for_the_same: 8 });
        assert_eq!(
            (found.saved, found.spent, found.resumed),
            (2000, 4000, 1),
            "who looks whether it is right is apart"
        );
        let cause = |reason: &str, times, cpu_ms| Cause { reason: reason.into(), times, cpu_ms };
        assert_eq!(found.why, [cause("app/src/main.rs is not the same", 1, 1000)]);
        let unshared = [cause("it has its directory inside", 2, 2000), cause("a macro asked for the time", 1, 1000)];
        assert_eq!(found.unshared, unshared);
    }

    #[test]
    fn what_takes_most_goes_before_what_happens_most() {
        let kept = |reason, cost| Entry { cost, ..entry("app", Outcome::Kept, reason) };
        let linked = Entry { cost: 9000, ..entry("app", Outcome::Linked, "its libraries") };
        let all =
            [kept("small", 10), kept("small", 10), kept("large", 21), linked, kept("other", 0), kept("another", 0)];
        let found = summary(&all).why.into_iter().map(|it| (it.reason, it.times, it.cpu_ms)).collect::<Vec<_>>();
        let expected =
            [("large", 1, 21), ("small", 2, 20), ("another", 1, 0), ("its libraries", 1, 0), ("other", 1, 0)];
        assert_eq!(found, expected.map(|(reason, times, cpu)| (reason.to_owned(), times, cpu)));
    }

    #[test]
    fn without_names_two_reasons_can_be_the_same_one() {
        let found = summary(&[
            entry("app", Outcome::Kept, "app/src/main.rs changed"),
            entry("leaf", Outcome::Kept, "nobody had compiled this yet"),
            entry("mid", Outcome::Kept, "mid/src/lib.rs changed"),
            entry("odd", Outcome::Alone, "it looks at /odd"),
        ]);
        let hidden = found.without_names();
        let cause = |reason: &str, times, cpu_ms| Cause { reason: reason.into(), times, cpu_ms };
        assert_eq!(hidden.why, [cause("… changed", 2, 2000), cause("nobody had compiled this yet", 1, 1000)]);
        assert_eq!(hidden.unshared, [cause("it looks at …", 1, 1000)]);
        assert_eq!(hidden.outcomes, [(Outcome::Kept, 3), (Outcome::Alone, 1)].into());
    }
}
