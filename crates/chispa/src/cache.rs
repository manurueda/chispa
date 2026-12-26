//! What the shared cache holds, what it was good for, and how to empty it. And what the rest of what we keep takes.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use chispa_cache::{Cause, Entry, Journal, Outcome, Waited, summary};
use serde::Serialize;

use crate::home::Home;
use crate::room;
use crate::sharing::variables;
use crate::show::ago;
use crate::targets::{self, Left};

/// How many reasons to say. The others take less.
const REASONS: usize = 5;

/// What the shared cache holds, and what it was good for.
#[derive(Debug, Serialize)]
pub struct Contents {
    schema: u32,
    #[serde(flatten)]
    reader: Reader,
    /// What would come back without it.
    bytes: u64,
    /// What `du` counts besides. Worktrees have it too.
    shared_bytes: u64,
    /// What it can take.
    limit: u64,
    /// What is apart from it.
    builds: Builds,
    /// What Cargo has left where nobody builds any more.
    left: Targets,
    /// When the first of these compiles was, in seconds since 1970.
    since: Option<u64>,
    /// How many compiles went each way.
    compiles: BTreeMap<&'static str, usize>,
    /// Processor time that nobody had to spend again.
    saved_ms: u64,
    /// How long all of them together waited for others.
    waited_ms: Waited,
    /// The time of what somebody had to do.
    spent_ms: u64,
    /// How many compiles started from what the compiler remembers in another worktree.
    resumed: usize,
    /// Why something was compiled, what took most first.
    why: Vec<Cause>,
    /// Why a result is not for everybody, what took most first.
    unshared: Vec<Cause>,
    /// How many of those that were there somebody has compiled again, to know whether the cache is right, and what came
    /// of it.
    checks: BTreeMap<&'static str, usize>,
    /// The same for the test programs that somebody wanted to run.
    tests: Tests,
}

/// Who is going to read it.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Reader {
    /// The person whose cache it is.
    Owner {
        /// Where it is.
        dir: PathBuf,
        /// Who uses it here, in a sentence.
        used: String,
    },
    /// Somebody else, who must not learn what things are called here.
    Other {
        /// What it was made with.
        versions: Vec<String>,
    },
}

/// What came of the test programs.
#[derive(Debug, Serialize)]
struct Tests {
    /// How many went each way.
    programs: BTreeMap<&'static str, usize>,
    /// How long they would have run, in milliseconds.
    saved_ms: u64,
    /// Why some have to run every time, what took most first.
    unshared: Vec<Cause>,
}

/// The copies where stock Rust confirms, and what our own engine builds.
#[derive(Debug, Serialize)]
struct Builds {
    bytes: u64,
    limit: u64,
}

/// Target directories that nobody needs any more.
#[derive(Debug, Serialize)]
struct Targets {
    folders: usize,
    bytes: u64,
}

/// Looks at the shared cache of this person.
pub fn contents(home: &Home, reader: Reader) -> Result<Contents, String> {
    let dir = &home.cache;
    let add_up = |entries: &[Entry]| match reader {
        Reader::Owner { .. } => summary(entries),
        Reader::Other { .. } => summary(entries).without_names(),
    };
    let entries = Journal::new(dir).entries();
    let (summary, tests) = (add_up(&entries), add_up(&Journal::of_tests(dir).entries()));
    let words = |all: BTreeMap<Outcome, usize>| all.into_iter().map(|(it, times)| (word(it), times)).collect();
    let size = chispa_cache::size(dir).map_err(|error| error.to_string())?;
    let left = targets::left(home, targets::DAYS)?;
    Ok(Contents {
        schema: 1,
        reader,
        bytes: size.own,
        shared_bytes: size.shared,
        limit: chispa_cache::limit(&variables()),
        builds: Builds { bytes: room::taken(home)?, limit: room::limit() },
        left: Targets { folders: left.len(), bytes: left.iter().map(Left::size).sum() },
        since: entries.first().map(|it| it.at),
        compiles: words(summary.outcomes),
        saved_ms: summary.saved,
        waited_ms: summary.waited,
        spent_ms: summary.spent,
        resumed: summary.resumed,
        why: summary.why,
        unshared: summary.unshared,
        checks: words(summary.checks),
        tests: Tests { programs: words(tests.outcomes), saved_ms: tests.saved, unshared: tests.unshared },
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
        let (cache, more) = match &self.reader {
            Reader::Owner { dir, used } => (dir.display().to_string(), used.clone()),
            Reader::Other { versions } => ("The shared cache".into(), format!("Versions: {}.", versions.join(", "))),
        };
        writeln!(f, "{cache} takes {} of {}. {more}", size(self.bytes), size(self.limit))?;
        if self.shared_bytes > 0 {
            writeln!(
                f,
                "`du` says {}, because it counts what your worktrees have too. That takes no room of its own, so nothing would come back for it.",
                size(self.bytes + self.shared_bytes)
            )?;
        }
        let Builds { bytes, limit } = self.builds;
        writeln!(
            f,
            "Apart from that, the copies where stock Rust confirms and what `quick` builds take {} of {}.",
            size(bytes),
            size(limit)
        )?;
        write!(f, "{}", self.left)?;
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
        if !Journal::has_scripts() {
            f.write_str(
                "Build scripts are not in these figures: on this kind of machine they run in every worktree.\n",
            )?;
        }
        let of_no_use = times("tied") + times("alone");
        write!(
            f,
            "The others took {:.0} seconds: {} are there now for everybody, {of_no_use} are not, {} failed, and {} were only linked, without the compiler. {} of them started from what the compiler remembers in another worktree.",
            self.spent_ms as f64 / 1000.0,
            times("kept"),
            times("failed"),
            times("linked"),
            self.resumed,
        )?;
        self.fmt_waited(f)?;
        self.fmt_checks(f)?;
        list(f, "Why something was compiled, with its seconds of processor and how many times", &self.why)?;
        list(f, "Why it is not for everybody, in the same way", &self.unshared)?;
        self.tests.fmt(f)
    }
}

impl fmt::Display for Targets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let folders = match self.folders {
            0 => return Ok(()),
            1 => "one folder".into(),
            several => format!("{several} folders"),
        };
        let size = size(self.bytes);
        writeln!(
            f,
            "Cargo has left {size} in {folders} where nothing has been compiled for a week, or whose worktree is gone: `chispa clean` says which."
        )
    }
}

impl Contents {
    /// The sum of what waited at the same time says little to whoever waited, but a lot about who is in the way.
    fn fmt_waited(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [turn, same] = [self.waited_ms.for_a_turn, self.waited_ms.for_the_same].map(|it| it as f64 / 1000.0);
        if turn + same < 1.0 {
            return Ok(());
        }
        write!(
            f,
            " Added up, they waited {turn:.0} seconds for their turn on this machine, and {same:.0} for somebody who was doing the same."
        )
    }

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
        list(f, "Why others run every time, with their seconds and how many times", &self.unshared)
    }
}

/// Some reasons below a title, if there are any.
fn list(f: &mut fmt::Formatter<'_>, title: &str, reasons: &[Cause]) -> fmt::Result {
    if !reasons.is_empty() {
        write!(f, "\n\n{title}:")?;
    }
    let line = |it: &Cause| write!(f, "\n  {:>6.0}  {:>6}  {}", it.cpu_ms as f64 / 1000.0, it.times, it.reason);
    reasons.iter().take(REASONS).try_for_each(line)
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
    use super::*;

    fn entry(what: &str, outcome: Outcome, why: Option<&str>, unshared: Option<&str>) -> Entry {
        let [why, unshared] = [why, unshared].map(|it| it.map(str::to_owned));
        let resumed = outcome == Outcome::Kept;
        let waited = Waited { for_a_turn: 2_000, for_the_same: if resumed { 3_000 } else { 0 } };
        let (what, here) = (what.into(), "/w".into());
        Entry { at: 1_000, what, here, outcome, why, unshared, took: 5, waited, cost: 1_500, resumed }
    }

    fn for_its_owner(home: &Home) -> Contents {
        let used = "Everybody uses it.".into();
        contents(home, Reader::Owner { dir: home.cache.clone(), used }).unwrap()
    }

    #[test]
    fn it_says_what_it_was_good_for_and_what_not() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().join("state"), dir.path().into());
        let nothing = for_its_owner(&home);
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
        assert!(!for_its_owner(&home).to_string().contains("test programs"));
        let tests = Journal::of_tests(dir.path());
        tests.add(&entry("leaf", Outcome::Reused, None, None)).unwrap();
        tests.add(&entry("net", Outcome::Alone, None, Some("it uses the network"))).unwrap();
        let contents = for_its_owner(&home);
        let text = contents.to_string();
        for part in [
            "Everybody uses it.",
            "what `quick` builds take 0 KB of",
            "2 compiles of 5 were there already",
            "3 seconds of processor",
            "The others took 3 seconds: 1 are there now for everybody, 1 are not, 0 failed, and 1 were only linked, without the compiler",
            "1 of them started from what the compiler remembers",
            "they waited 10 seconds for their turn on this machine, and 3 for somebody",
            "2       1  src/main.rs is not the same",
            "2       1  it has its directory inside",
            "1 test programs of 2 did not have to run",
            "That is 2 seconds that nobody waited for",
            "2       1  it uses the network",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        let sees_scripts = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        assert_eq!(text.contains("Build scripts are not in these figures"), !sees_scripts);
        let json = serde_json::to_value(&contents).unwrap();
        assert_eq!(
            (&json["compiles"]["reused"], &json["saved_ms"], &json["resumed"]),
            (&2.into(), &3_000.into(), &1.into())
        );
        assert_eq!(json["waited_ms"], serde_json::json!({ "for_a_turn": 10_000, "for_the_same": 3_000 }));
        let why = serde_json::json!({ "reason": "src/main.rs is not the same", "times": 1, "cpu_ms": 1_500 });
        assert_eq!((&json["why"][0], &json["spent_ms"]), (&why, &3_000.into()));
        assert_eq!(json["tests"]["programs"], serde_json::json!({ "reused": 1, "alone": 1 }));
        assert_eq!((&json["dir"], &json["used"]), (&dir.path().to_str().into(), &"Everybody uses it.".into()));
        assert!(json.get("versions").is_none(), "`chispa doctor` has them");
    }

    #[test]
    fn somebody_else_hears_what_happened_and_no_name() {
        let dir = tempfile::TempDir::with_prefix("quokka").unwrap();
        let home = Home::new(dir.path().join("state"), dir.path().into());
        let (journal, tests) = (Journal::new(dir.path()), Journal::of_tests(dir.path()));
        for why in ["quokka/src/lib.rs changed", "/Our Quokkas/key.pem changed", "the variable QUOKKA_KEY changed"] {
            journal.add(&entry("quokka", Outcome::Kept, Some(why), None)).unwrap();
        }
        journal.add(&entry("quokka", Outcome::Alone, None, Some("a macro runs /bin/quokka"))).unwrap();
        for unshared in
            ["looks for quokka.example in the network", "calls `quokka`, and we do not know what that looks at"]
        {
            tests.add(&entry("quokka", Outcome::Alone, None, Some(unshared))).unwrap();
        }
        let versions = vec!["Chispa 0.1.0".into(), "Rust 1.100.1".into()];
        let contents = contents(&home, Reader::Other { versions }).unwrap();
        let (text, json) = (contents.to_string(), serde_json::to_value(&contents).unwrap());
        for said in [&text, &json.to_string()] {
            assert!(!said.to_lowercase().contains("quokka"), "{said}");
        }
        for part in [
            "The shared cache takes ",
            "Versions: Chispa 0.1.0, Rust 1.100.1.",
            "0 compiles of 4 were there already",
            "2  … changed",
            "1  the variable … changed",
            "1  a macro runs …",
            "1  looks for … in the network",
            "1  calls …, and we do not know what that looks at",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert_eq!(json["versions"], serde_json::json!(["Chispa 0.1.0", "Rust 1.100.1"]));
        assert!(["dir", "used"].iter().all(|it| json.get(it).is_none()), "{json}");
    }

    #[test]
    fn it_says_what_cargo_has_left() {
        let says = |folders, bytes| Targets { folders, bytes }.to_string();
        assert_eq!(says(0, 0), "");
        assert!(
            says(1, 5 << 20)
                .starts_with("Cargo has left 5.0 MB in one folder where nothing has been compiled for a week")
        );
        let several = says(6, 84 << 30);
        assert!(several.starts_with("Cargo has left 84 GB in 6 folders where") && several.contains("`chispa clean`"));
    }

    /// To delete that here would win nothing.
    #[test]
    fn it_says_apart_what_a_worktree_has_too() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().join("state"), dir.path().join("cache"));
        let blobs = home.cache.join("store/blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        for (name, megabytes) in [("one", 3), ("two", 5)] {
            std::fs::write(blobs.join(name), vec![7_u8; megabytes << 20]).unwrap();
        }
        let says = |part: &str| for_its_owner(&home).to_string().contains(part);
        assert!(says("takes 8.0 MB of") && !says("worktrees"));
        std::fs::hard_link(blobs.join("two"), dir.path().join("in a worktree")).unwrap();
        assert!(says("takes 3.0 MB of") && says("`du` says 8.0 MB, because it counts what your worktrees have too"));
    }

    #[test]
    fn sizes_are_for_people() {
        let said: Vec<_> = [0, 2_048, 5 << 20, 700 << 20, 3_435_973_836, 30 << 30].into_iter().map(size).collect();
        assert_eq!(said, ["0 KB", "2 KB", "5.0 MB", "700 MB", "3.2 GB", "30 GB"]);
    }
}
