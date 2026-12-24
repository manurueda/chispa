//! What the shared cache holds, what it was good for, and how to empty it. And what the rest of what we keep takes.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use chispa_cache::{Journal, Outcome, summary};
use serde::Serialize;

use crate::home::Home;
use crate::room;
use crate::sharing::variables;
use crate::show::ago;

/// How many reasons to say. The others are rare.
const REASONS: usize = 5;

/// What the shared cache holds, and what it was good for.
#[derive(Debug, Serialize)]
pub struct Contents {
    schema: u32,
    dir: PathBuf,
    /// Who uses it here, in a sentence.
    used: String,
    /// What it takes on the disk.
    bytes: u64,
    /// What it can take.
    limit: u64,
    /// What is apart from it.
    builds: Builds,
    /// When the first of these compiles was, in seconds since 1970.
    since: Option<u64>,
    /// How many compiles went each way.
    compiles: BTreeMap<&'static str, usize>,
    /// Processor time that nobody had to spend again.
    saved_ms: u64,
    /// How many compiles started from what the compiler remembers in another worktree.
    resumed: usize,
    /// Why something was compiled, the most common first.
    why: Vec<Reason>,
    /// Why a result is not for everybody, the most common first.
    unshared: Vec<Reason>,
    /// How many of those that were there somebody has compiled again, to know whether the cache is right, and what came
    /// of it.
    checks: BTreeMap<&'static str, usize>,
    /// The same for the test programs that somebody wanted to run.
    tests: Tests,
}

/// What came of the test programs.
#[derive(Debug, Serialize)]
struct Tests {
    /// How many went each way.
    programs: BTreeMap<&'static str, usize>,
    /// How long they would have run, in milliseconds.
    saved_ms: u64,
    /// Why some have to run every time, the most common first.
    unshared: Vec<Reason>,
}

/// The copies where stock Rust confirms, and what our own engine builds.
#[derive(Debug, Serialize)]
struct Builds {
    bytes: u64,
    limit: u64,
}

#[derive(Debug, Serialize)]
struct Reason {
    reason: String,
    times: usize,
}

/// Looks at the shared cache of this person. `used` says who uses it.
pub fn contents(home: &Home, used: String) -> Result<Contents, String> {
    let dir = &home.cache;
    let entries = Journal::new(dir).entries();
    let (summary, tests) = (summary(&entries), summary(&Journal::of_tests(dir).entries()));
    let reasons = |all: Vec<(String, usize)>| all.into_iter().map(|(reason, times)| Reason { reason, times }).collect();
    let words = |all: BTreeMap<Outcome, usize>| all.into_iter().map(|(it, times)| (word(it), times)).collect();
    Ok(Contents {
        schema: 1,
        dir: dir.to_owned(),
        used,
        bytes: chispa_cache::size(dir).map_err(|error| error.to_string())?,
        limit: chispa_cache::limit(&variables()),
        builds: Builds { bytes: room::taken(home)?, limit: room::limit() },
        since: entries.first().map(|it| it.at),
        compiles: words(summary.outcomes),
        saved_ms: summary.saved,
        resumed: summary.resumed,
        why: reasons(summary.why),
        unshared: reasons(summary.unshared),
        checks: words(summary.checks),
        tests: Tests { programs: words(tests.outcomes), saved_ms: tests.saved, unshared: reasons(tests.unshared) },
    })
}

fn word(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Reused => "reused",
        Outcome::Linked => "linked",
        Outcome::Kept => "kept",
        Outcome::Tied => "tied",
        Outcome::Alone => "alone",
        Outcome::Failed => "failed",
        Outcome::Checked => "right",
        Outcome::Wrong => "wrong",
        Outcome::Restless => "never the same",
    }
}

impl fmt::Display for Contents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{} takes {} of {}. {}", self.dir.display(), size(self.bytes), size(self.limit), self.used)?;
        let Builds { bytes, limit } = self.builds;
        writeln!(
            f,
            "Apart from that, the copies where stock Rust confirms and what `quick` builds take {} of {}.",
            size(bytes),
            size(limit)
        )?;
        let times = |word: &str| self.compiles.get(word).copied().unwrap_or_default();
        let Some(since) = self.since else { return f.write_str("Nobody has compiled anything with it yet.") };
        let now = crate::desk::now().since(std::time::SystemTime::UNIX_EPOCH.into());
        writeln!(
            f,
            "Since {}, {} compiles of {} were there already. That is {:.0} seconds of processor that nobody spent again.",
            ago(now.saturating_sub(Duration::from_secs(since))),
            times("reused"),
            self.compiles.values().sum::<usize>(),
            self.saved_ms as f64 / 1000.0,
        )?;
        let of_no_use = times("tied") + times("alone");
        write!(
            f,
            "The others: {} are there now for everybody, {of_no_use} are not, {} failed, and {} were only linked, without the compiler. {} of them started from what the compiler remembers in another worktree.",
            times("kept"),
            times("failed"),
            times("linked"),
            self.resumed,
        )?;
        self.fmt_checks(f)?;
        list(f, "Why something was compiled", &self.why)?;
        list(f, "Why it is not for everybody", &self.unshared)?;
        self.tests.fmt(f)
    }
}

impl Contents {
    fn fmt_checks(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let times = |word: &str| self.checks.get(word).copied().unwrap_or_default();
        let (right, wrong) = (times("right"), times("wrong"));
        match (right + wrong, wrong) {
            (0, _) => Ok(()),
            (all, 0) => write!(f, " To check the cache, {all} were compiled again, and it was always right."),
            (all, _) => write!(
                f,
                " To check the cache, {all} were compiled again, and IT WAS WRONG {wrong} times: `chispa doctor` says about what."
            ),
        }
    }
}

impl fmt::Display for Tests {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let times = |word: &str| self.programs.get(word).copied().unwrap_or_default();
        let all = self.programs.values().sum::<usize>();
        if all == 0 {
            return Ok(());
        }
        write!(
            f,
            "\n\n{} test programs of {all} did not have to run, because they would do the same as before. That is {:.0} seconds that nobody waited for.",
            times("reused"),
            self.saved_ms as f64 / 1000.0,
        )?;
        list(f, "Why others run every time", &self.unshared)
    }
}

/// Some reasons below a title, if there are any.
fn list(f: &mut fmt::Formatter<'_>, title: &str, reasons: &[Reason]) -> fmt::Result {
    if !reasons.is_empty() {
        write!(f, "\n\n{title}:")?;
    }
    reasons.iter().take(REASONS).try_for_each(|it| write!(f, "\n  {:>6}  {}", it.times, it.reason))
}

/// For people: `3.2 GB`.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let (mut amount, mut unit) = (bytes as f64 / 1024.0, 0);
    while amount >= 1000.0 && unit + 1 < UNITS.len() {
        amount /= 1024.0;
        unit += 1;
    }
    let digits = usize::from(amount < 10.0 && unit > 0);
    format!("{amount:.digits$} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use chispa_cache::Entry;

    use super::*;

    fn entry(what: &str, outcome: Outcome, why: Option<&str>, unshared: Option<&str>) -> Entry {
        let [why, unshared] = [why, unshared].map(|it| it.map(str::to_owned));
        let resumed = outcome == Outcome::Kept;
        Entry { at: 1_000, what: what.into(), here: "/w".into(), outcome, why, unshared, took: 5, cost: 1_500, resumed }
    }

    #[test]
    fn it_says_what_it_was_good_for_and_what_not() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().join("state"), dir.path().into());
        let nothing = contents(&home, "Everybody uses it.".into()).unwrap();
        assert!(nothing.to_string().contains("Nobody has compiled anything with it yet"), "{nothing}");

        let journal = Journal::new(dir.path());
        for entry in [
            entry("leaf", Outcome::Reused, None, None),
            entry("mid", Outcome::Reused, None, None),
            entry("app", Outcome::Kept, Some("src/main.rs is not the same"), None),
            entry("odd", Outcome::Alone, None, Some("it has its directory inside")),
            entry("tests", Outcome::Linked, None, None),
        ] {
            journal.add(&entry).unwrap();
        }
        assert!(!contents(&home, String::new()).unwrap().to_string().contains("test programs"));
        let tests = Journal::of_tests(dir.path());
        tests.add(&entry("leaf", Outcome::Reused, None, None)).unwrap();
        tests.add(&entry("net", Outcome::Alone, None, Some("it uses the network"))).unwrap();
        let contents = contents(&home, "Everybody uses it.".into()).unwrap();
        let text = contents.to_string();
        for part in [
            "Everybody uses it.",
            "what `quick` builds take 0 KB of",
            "2 compiles of 5 were there already",
            "3 seconds of processor",
            "1 are there now for everybody, 1 are not, 0 failed, and 1 were only linked, without the compiler",
            "1 of them started from what the compiler remembers",
            "1  src/main.rs is not the same",
            "1  it has its directory inside",
            "1 test programs of 2 did not have to run",
            "That is 2 seconds that nobody waited for",
            "1  it uses the network",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        let json = serde_json::to_value(&contents).unwrap();
        assert_eq!(
            (&json["compiles"]["reused"], &json["saved_ms"], &json["resumed"]),
            (&2.into(), &3_000.into(), &1.into())
        );
        assert_eq!(json["why"][0], serde_json::json!({ "reason": "src/main.rs is not the same", "times": 1 }));
        assert_eq!(json["tests"]["programs"], serde_json::json!({ "reused": 1, "alone": 1 }));
    }

    #[test]
    fn sizes_are_for_people() {
        let said: Vec<_> = [0, 2_048, 5 << 20, 700 << 20, 3_435_973_836, 30 << 30].into_iter().map(size).collect();
        assert_eq!(said, ["0 KB", "2 KB", "5.0 MB", "700 MB", "3.2 GB", "30 GB"]);
    }
}
