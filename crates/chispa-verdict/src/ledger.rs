//! Counts how often each engine was right about each repository, and what that is worth.
//!
//! After *n* comparisons without a contradiction, the true rate of wrong answers can still be about 3/*n*: that is
//! the [upper limit](Trust::error_limit) with 95% confidence. It chooses the engine, instead of a preference in a
//! file, and it decides [how often to confirm](Trust::confirm_every).
//!
//! It is a guide for decisions and not a measurement. Two answers about almost the same source are not two
//! independent experiments, so the real limit is higher than this one.
//!
//! - A new version of an engine is another engine: it starts from zero.
//! - After a contradiction the engine is not used for that repository until somebody [resolves](Ledger::resolve) it,
//!   or until there is a new version. And then it starts being confirmed always, as at the beginning.
//! - Confirmations that prove nothing (see [`Comparison::SameConclusion`]) are not counted.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::compare::Comparison;
use crate::journal;
use crate::time::Time;
use crate::verdict::Verdict;

/// The least that is confirmed, whatever the trust: one of this many edits. Beyond that there is little to save, and
/// a wrong answer would have more edits on top of it when it is found.
const AT_LEAST_ONE_IN: u32 = 5;

/// Between two confirmations, the chance that no answer was wrong has to be at least this one, even if the engine is
/// as bad as its upper limit.
const CONFIDENCE_BETWEEN: f64 = 0.9;

/// One engine, in one version, for one repository.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Candidate {
    /// Its name.
    pub engine: String,
    /// The version that really runs.
    pub version: String,
    /// What it is trusted with. On the disk it has the name that it had at first.
    #[serde(rename = "package")]
    pub repository: String,
}

/// What an engine has earned with one repository.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Trust {
    /// How many answers were compared with those of stock Rust.
    pub compared: u32,
    /// How many of them were wrong.
    pub contradicted: u32,
    /// How many have been right since the last wrong one.
    pub streak: u32,
    /// Whether nobody has explained the last wrong one yet.
    pub unresolved: bool,
}

impl Trust {
    /// The highest rate of wrong answers that fits what we have seen, with 95% confidence.
    pub fn error_limit(&self) -> f64 {
        upper_limit(self.compared, self.contradicted)
    }

    /// One of how many edits has to be confirmed.
    pub fn confirm_every(&self) -> u32 {
        // With a limit of 1 this is zero, and the clamp makes it always.
        let every = CONFIDENCE_BETWEEN.ln() / (-upper_limit(self.streak, 0)).ln_1p();
        (every as u32).clamp(1, AT_LEAST_ONE_IN)
    }
}

/// The rate at which seeing only `wrong` among `total`, or fewer, would be a coincidence of one in twenty.
fn upper_limit(total: u32, wrong: u32) -> f64 {
    if wrong >= total {
        return 1.0;
    }
    let (mut low, mut high) = (0.0, 1.0);
    // Each step halves what is left. After 60 there is nothing left that an `f64` can tell.
    for _ in 0..60 {
        let middle = (low + high) / 2.0;
        if at_most(wrong, total, middle) > 0.05 { low = middle } else { high = middle }
    }
    high
}

/// The probability of `wrong` or fewer among `total`, if this is the rate.
fn at_most(wrong: u32, total: u32, rate: f64) -> f64 {
    // The first terms may be too small for an `f64`, but not their logarithms.
    let mut term = f64::from(total) * (-rate).ln_1p();
    let mut sum = term.exp();
    for before in 0..wrong {
        term += (f64::from(total - before) / f64::from(before + 1) * rate / (1.0 - rate)).ln();
        sum += term.exp();
    }
    sum
}

/// All the counts, in a directory of their own. There is one file for each [`Candidate`], so that choosing an engine
/// reads only what matters, and what old versions did is never read again.
#[derive(Debug, Clone)]
pub struct Ledger {
    dir: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Line {
    at: Time,
    #[serde(flatten)]
    who: Candidate,
    what: What,
}

/// What happened, in the words of [`Comparison`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum What {
    Agreement,
    TooPermissive,
    TooStrict,
    DifferentBehaviour,
    Resolved,
}

impl Ledger {
    /// The ledger in this directory, which does not have to exist.
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Counts a verdict that has just been settled. Do it once for each one.
    pub fn record(&self, repository: &str, verdict: &Verdict) -> io::Result<()> {
        let what = match verdict.comparison() {
            Some(Comparison::Agreement) => What::Agreement,
            Some(Comparison::TooPermissive { .. }) => What::TooPermissive,
            Some(Comparison::TooStrict { .. }) => What::TooStrict,
            Some(Comparison::DifferentBehaviour { .. }) => What::DifferentBehaviour,
            Some(Comparison::SameConclusion { .. } | Comparison::NotComparable { .. }) | None => return Ok(()),
        };
        let engine = verdict.engine().and_then(|it| it.engine.as_ref());
        let (Some(at), Some(engine)) = (verdict.settled_at(), engine) else { return Ok(()) };
        let (engine, version) = (engine.engine.clone(), engine.version.clone());
        self.add(&Line { at, who: Candidate { engine, version, repository: repository.into() }, what })
    }

    /// Somebody has understood the last contradiction, and wants to use this engine again.
    pub fn resolve(&self, who: &Candidate, now: Time) -> io::Result<()> {
        self.add(&Line { at: now, who: who.clone(), what: What::Resolved })
    }

    /// Forgets the engines and the versions of which nobody has heard since then. A mistake that nobody has explained
    /// stays, because it keeps its engine from answering.
    pub fn forget(&self, before: Time) -> io::Result<()> {
        journal::forget(&self.dir, before, |file| Self::trust_in(file).is_ok_and(|it| !it.unresolved))
    }

    /// What it has earned.
    pub fn trust(&self, who: &Candidate) -> io::Result<Trust> {
        Self::trust_in(&self.file(who))
    }

    /// The same, from its file.
    fn trust_in(file: &Path) -> io::Result<Trust> {
        let mut trust = Trust::default();
        for Line { what, .. } in journal::read(file)? {
            match what {
                What::Resolved => trust.unresolved = false,
                What::Agreement => {
                    trust.compared += 1;
                    trust.streak += 1;
                }
                What::TooPermissive | What::TooStrict | What::DifferentBehaviour => {
                    trust.compared += 1;
                    trust.contradicted += 1;
                    trust.streak = 0;
                    trust.unresolved = true;
                }
            }
        }
        Ok(trust)
    }

    /// The one with the lowest limit, and the first one of those that are equal. Nobody, if all of them have a
    /// contradiction that nobody has resolved: then it is the turn of stock Rust.
    pub fn choose<'a>(&self, candidates: &'a [Candidate]) -> io::Result<Option<&'a Candidate>> {
        let mut best = None::<(f64, &Candidate)>;
        for who in candidates {
            let trust = self.trust(who)?;
            let limit = trust.error_limit();
            if !trust.unresolved && best.is_none_or(|(lowest, _)| limit < lowest) {
                best = Some((limit, who));
            }
        }
        Ok(best.map(|(_, who)| who))
    }

    fn add(&self, line: &Line) -> io::Result<()> {
        journal::append(&self.file(&line.who), line)
    }

    /// Versions may have any character in them, so the name is a hash. What it is about is in every line.
    fn file(&self, who: &Candidate) -> PathBuf {
        let mut hasher = blake3::Hasher::new();
        for part in [&who.engine, &who.version, &who.repository] {
            hasher.update(&(part.len() as u64).to_le_bytes()).update(part.as_bytes());
        }
        self.dir.join(hasher.finalize().to_hex().as_str())
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};

    use chispa_vandal::read_damaged;

    use super::*;
    use crate::examples::{about, at, says, settle};

    fn who(engine: &str, version: &str) -> Candidate {
        Candidate { engine: engine.into(), version: version.into(), repository: "leaf".into() }
    }

    fn settled(engine: &str, says_engine: &str, says_stock: &str) -> Verdict {
        settle(&Verdict::answered(about("test"), says(engine, says_engine), at(1)), says_stock)
    }

    fn trust(compared: u32, contradicted: u32) -> Trust {
        Trust { compared, contradicted, ..Trust::default() }
    }

    #[test]
    fn the_limit_is_exact() {
        // One-sided 95% limits of Clopper and Pearson, from their definition: the rate at which seeing so few wrong
        // answers has a probability of 5%.
        for (compared, contradicted, limit) in [
            (0, 0, 1.0),
            (1, 0, 0.95),
            (10, 0, 0.258_866),
            (100, 0, 0.029_513),
            (300, 0, 0.009_936),
            (30_000, 0, 0.000_099_853),
            (20, 1, 0.216_106),
            (100, 1, 0.046_560),
            (10, 5, 0.777_559),
            (1000, 800, 0.820_632),
            (7, 7, 1.0),
        ] {
            let found = trust(compared, contradicted).error_limit();
            assert!(
                (found - limit).abs() < 1e-5 * limit.max(0.1),
                "{contradicted} of {compared}: {found}, not {limit}"
            );
        }
    }

    #[test]
    fn with_none_wrong_it_is_about_three_divided_by_how_many() {
        for compared in [50_u32, 500, 5000] {
            let ratio = trust(compared, 0).error_limit() * f64::from(compared) / 3.0;
            assert!((0.95..=1.0).contains(&ratio), "{compared}: {ratio}");
        }
    }

    #[test]
    fn it_confirms_always_at_first_and_less_as_the_count_grows() {
        let every = |streak| Trust { compared: streak, streak, ..Trust::default() }.confirm_every();
        assert_eq!([0, 1, 56, 57, 85, 86, 114, 143, 100_000].map(every), [1, 1, 1, 2, 2, 3, 4, 5, 5]);
    }

    #[test]
    fn after_a_contradiction_it_confirms_always_again() {
        let trust = Trust { compared: 10_001, contradicted: 1, streak: 0, unresolved: false };
        assert_eq!(trust.confirm_every(), 1);
        assert_eq!(Trust { streak: 57, ..trust }.confirm_every(), 2);
    }

    #[test]
    fn it_counts_what_was_compared_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(dir.path().join("ledger"));
        assert_eq!(ledger.trust(&who("ohm", "1.0")).unwrap(), Trust::default());
        for (engine, stock) in [("a+", "a+"), ("a-", "a-"), ("a+", "a+ b+"), ("?crashed", "a+")] {
            ledger.record("leaf", &settled("ohm", engine, stock)).unwrap();
        }
        ledger.record("leaf", &Verdict::answered(about("test"), says("ohm", "a+"), at(1))).unwrap();
        let expected = Trust { compared: 2, contradicted: 0, streak: 2, unresolved: false };
        assert_eq!(ledger.trust(&who("ohm", "1.0")).unwrap(), expected);

        ledger.record("leaf", &settled("ohm", "a+", "E0502@lib.rs:9")).unwrap();
        let expected = Trust { compared: 3, contradicted: 1, streak: 0, unresolved: true };
        assert_eq!(ledger.trust(&who("ohm", "1.0")).unwrap(), expected);
        ledger.resolve(&who("ohm", "1.0"), at(3)).unwrap();
        ledger.record("leaf", &settled("ohm", "a+", "a+")).unwrap();
        let expected = Trust { compared: 4, contradicted: 1, streak: 1, unresolved: false };
        assert_eq!(ledger.trust(&who("ohm", "1.0")).unwrap(), expected);
    }

    #[test]
    fn trust_is_for_one_version_and_one_repository() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(dir.path());
        ledger.record("leaf", &settled("ohm", "a+", "a+")).unwrap();
        assert_eq!(ledger.trust(&who("ohm", "1.0")).unwrap().compared, 1);
        assert_eq!(ledger.trust(&who("ohm", "1.1")).unwrap(), Trust::default());
        let elsewhere = Candidate { repository: "root".into(), ..who("ohm", "1.0") };
        assert_eq!(ledger.trust(&elsewhere).unwrap(), Trust::default());
    }

    /// These words are on the disks of people, so writing others does not make them go away.
    #[test]
    fn what_an_older_version_has_counted_still_counts() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(dir.path());
        let line =
            |what| format!(r#"{{"at":1,"engine":"ohm","version":"1.0","package":"leaf","what":"{what}"}}"#) + "\n";
        let all = ["agreement", "too_permissive", "too_strict", "different_behaviour", "resolved", "agreement"];
        fs::write(ledger.file(&who("ohm", "1.0")), all.map(line).concat()).unwrap();
        let expected = Trust { compared: 5, contradicted: 3, streak: 1, unresolved: false };
        assert_eq!(ledger.trust(&who("ohm", "1.0")).unwrap(), expected);
    }

    #[test]
    fn the_engine_with_the_best_record_answers_first() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(dir.path());
        let both = [who("ohm", "1.0"), who("forge", "1.0")];
        let chosen = || ledger.choose(&both).unwrap().map(|it| it.engine.as_str());
        assert_eq!(chosen(), Some("ohm"), "the first one, while nobody has a record");
        ledger.record("leaf", &settled("forge", "a+", "a+")).unwrap();
        assert_eq!(chosen(), Some("forge"));
        ledger.record("leaf", &settled("forge", "a+", "E0502@lib.rs:9")).unwrap();
        assert_eq!(chosen(), Some("ohm"));
        ledger.record("leaf", &settled("ohm", "E0308@lib.rs:3", "a+")).unwrap();
        assert_eq!(chosen(), None, "stock Rust");
        ledger.resolve(&both[1], at(3)).unwrap();
        assert_eq!(chosen(), Some("forge"));
        assert_eq!(ledger.choose(&[]).unwrap(), None);
    }

    #[test]
    fn an_engine_that_nobody_uses_is_forgotten_unless_nobody_knows_why_it_was_wrong() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(dir.path());
        for (engine, stock) in [("right", "a+"), ("wrong", "E0502@lib.rs:9"), ("explained", "E0502@lib.rs:9")] {
            ledger.record("leaf", &settled(engine, "a+", stock)).unwrap();
        }
        ledger.resolve(&who("explained", "1.0"), at(3)).unwrap();
        // Somebody has a newer version of us too, and nobody here knows what this means.
        fs::write(ledger.file(&who("newer", "1.0")), "{\"what\":\"something else\"}\n").unwrap();
        let files = ["right", "wrong", "explained", "newer"].map(|it| ledger.file(&who(it, "1.0")));
        files.iter().for_each(|it| File::open(it).unwrap().set_modified(at(1000).into()).unwrap());
        let are_there = || files.each_ref().map(|it| it.exists());
        ledger.forget(at(1000)).unwrap();
        assert_eq!(are_there(), [true; 4], "it has been that long only from now on");
        ledger.forget(at(1001)).unwrap();
        assert_eq!(are_there(), [false, true, false, true]);
        assert!(ledger.trust(&who("wrong", "1.0")).unwrap().unresolved);
    }

    #[test]
    fn a_damaged_ledger_is_not_there_or_is_another_one() {
        let dir = tempfile::tempdir().unwrap();
        let (ledger, fast) = (Ledger::open(dir.path()), who("fast", "1.0"));
        for stock in ["a+", "a+", "E0502@lib.rs:9"] {
            ledger.record("leaf", &settled("fast", "a+", stock)).unwrap();
        }
        ledger.resolve(&fast, at(3)).unwrap();
        assert_eq!(ledger.trust(&fast).unwrap(), trust(3, 1));
        let file = ledger.file(&fast);
        read_damaged(&[fs::read(&file).unwrap()], move |text| {
            let _ = &dir;
            fs::write(&file, text).unwrap();
            match ledger.trust(&fast) {
                Ok(trust) => _ = (trust.confirm_every(), trust.error_limit()),
                Err(error) => assert_eq!(error.kind(), io::ErrorKind::InvalidData),
            }
        });
    }
}
