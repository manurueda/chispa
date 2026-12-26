//! What it costs to ask stock Rust again, and what comes of it.
//!
//! The [ledger](crate::ledger) has only what was compared, because that is what trust is made of. The price also has
//! what did not get that far, almost always because there was a newer edit.
//!
//! There is one file for each month, so that old ones can go away as a whole.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::disk;
use crate::journal;
use crate::time::Time;
use crate::verdict::{Verdict, Word};

/// How far back the sums go.
const DAYS: u32 = 30;
const MONTH: Duration = Duration::from_secs(DAYS as u64 * 24 * 60 * 60);

/// Everything that was spent, for all the projects of one user, in a directory of its own.
#[derive(Debug, Clone)]
pub struct Costs {
    dir: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Line {
    at: Time,
    project: String,
    engine: String,
    cpu_seconds: f64,
    /// What came of it. Nothing, if it did not get to the end.
    word: Option<Word>,
}

/// What it cost to confirm the answers of one engine in one project, and what that found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Cost {
    /// How many days this is about.
    pub days: u32,
    /// Processor time, also of what had to run twice and of what did not get to the end.
    pub cpu_seconds: f64,
    /// Answers about which stock Rust has the last word.
    pub settled: u32,
    /// How many of them were wrong.
    pub wrong: u32,
    /// How many times it did not get to the end.
    pub unfinished: u32,
}

impl Costs {
    /// The costs in this directory, which does not have to exist.
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Stock Rust was asked about this answer, and that took so much processor time. `word` is what is known since
    /// then, if it got to the end.
    pub fn add(
        &self,
        project: &str,
        answer: &Verdict,
        word: Option<Word>,
        cpu_seconds: f64,
        at: Time,
    ) -> io::Result<()> {
        // If nobody had answered, there was nothing to confirm.
        let Some(who) = answer.engine().and_then(|it| it.engine.as_ref()) else { return Ok(()) };
        let line = Line { at, project: project.into(), engine: who.engine.clone(), cpu_seconds, word };
        journal::append(&self.file(at), &line)
    }

    /// What one engine has cost lately in one project, whatever its version.
    pub fn of(&self, project: &str, engine: &str, now: Time) -> io::Result<Cost> {
        let mut cost = Cost { days: DAYS, ..Cost::default() };
        for file in self.recent(now) {
            let lines = journal::read::<Line>(&file)?.into_iter();
            for line in lines.filter(|it| it.project == project && it.engine == engine && now.since(it.at) <= MONTH) {
                cost.cpu_seconds += line.cpu_seconds;
                cost.settled += u32::from(line.word.is_some());
                cost.wrong += u32::from(line.word == Some(Word::Contradicted));
                cost.unfinished += u32::from(line.word.is_none());
            }
        }
        Ok(cost)
    }

    /// Removes what is too old to count.
    pub fn forget(&self, now: Time) -> io::Result<()> {
        let recent = self.recent(now);
        let old = disk::list(&self.dir)?.into_iter().filter(|it| !recent.contains(it));
        old.into_iter().try_for_each(|it| disk::remove(&it))
    }

    /// The files where something may still count.
    fn recent(&self, now: Time) -> [PathBuf; 2] {
        [now - MONTH, now].map(|it| self.file(it))
    }

    fn file(&self, at: Time) -> PathBuf {
        let month = at.since(Time::default()).as_secs() / MONTH.as_secs();
        self.dir.join(month.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, thread};

    use super::*;
    use crate::examples::{about, at, says};

    fn day(number: u64) -> Time {
        at(number * 24 * 60 * 60)
    }

    fn answered(engine: &str) -> Verdict {
        Verdict::answered(about("test"), says(engine, "a+"), at(1))
    }

    #[test]
    fn it_adds_up_what_was_spent_and_what_was_found() {
        let dir = tempfile::tempdir().unwrap();
        let costs = Costs::open(dir.path().join("costs"));
        let nothing = Cost { days: 30, ..Cost::default() };
        assert_eq!(costs.of("here", "ohm", day(100)).unwrap(), nothing);
        let ohm = answered("ohm");
        costs.add("here", &ohm, Some(Word::ConfirmedPass), 2.0, day(99)).unwrap();
        costs.add("here", &ohm, Some(Word::Contradicted), 3.0, day(100)).unwrap();
        costs.add("here", &ohm, None, 0.5, day(100)).unwrap();
        costs.add("there", &ohm, None, 9.0, day(100)).unwrap();
        costs.add("here", &answered("forge"), None, 9.0, day(100)).unwrap();
        let nobody = Verdict::answered(about("test"), chispa_engine::read([""; 0]), at(1));
        costs.add("here", &nobody, None, 9.0, day(100)).unwrap();
        let expected = Cost { days: 30, cpu_seconds: 5.5, settled: 2, wrong: 1, unfinished: 1 };
        assert_eq!(costs.of("here", "ohm", day(100)).unwrap(), expected);
    }

    #[test]
    fn what_an_older_version_has_spent_counts() {
        let dir = tempfile::tempdir().unwrap();
        let costs = Costs::open(dir.path());
        let line =
            |word| format!(r#"{{"at":8640000000,"project":"here","engine":"ohm","cpu_seconds":2.5,"word":{word}}}"#);
        let lines = ["null", r#""confirmed_pass""#, r#""contradicted""#].map(line);
        fs::write(costs.file(day(100)), lines.join("\n")).unwrap();
        let expected = Cost { days: 30, cpu_seconds: 7.5, settled: 2, wrong: 1, unfinished: 1 };
        assert_eq!(costs.of("here", "ohm", day(100)).unwrap(), expected);
    }

    #[test]
    fn what_is_a_month_old_does_not_count_and_goes_away_in_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let costs = Costs::open(dir.path().join("costs"));
        costs.forget(day(100)).unwrap();
        let settled = |now| costs.of("here", "ohm", day(now)).unwrap().settled;
        (85..=145).for_each(|it| costs.add("here", &answered("ohm"), Some(Word::ConfirmedPass), 1.0, day(it)).unwrap());
        assert_eq!([145, 150, 200].map(settled), [31, 26, 0]);
        costs.forget(day(150)).unwrap();
        assert_eq!(settled(150), 26, "nothing that counts is gone");
        assert_eq!(fs::read_dir(dir.path().join("costs")).unwrap().count(), 1);
    }

    #[test]
    fn several_can_forget_the_same_at_the_same_time() {
        let dir = tempfile::tempdir().unwrap();
        let costs = Costs::open(dir.path());
        (0..300).for_each(|month| costs.add("here", &answered("ohm"), None, 1.0, day(30 * month)).unwrap());
        thread::scope(|scope| {
            let all: Vec<_> = (0..4).map(|_| scope.spawn(|| costs.forget(day(30 * 300)))).collect();
            all.into_iter().for_each(|it| it.join().unwrap().unwrap());
        });
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
