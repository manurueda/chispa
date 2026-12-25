//! What programs read about a verdict.
//!
//! Agents believe what a program prints, so the state cannot be missed: the word in `verdict` holds it together with
//! the result, no field says only that it passed, and there is no shorter form.
//!
//! **For whoever reads it.** Ignore the fields that you do not know: there will be more. Take a `verdict` that you do
//! not know as one that is not confirmed. `schema` changes only when something that exists changes its meaning.

use chispa_engine::{Answer, CompileError, TestResult};
use serde::{Serialize, Serializer};

use crate::command::Command;
use crate::compare::{TestName, that_ran};
use crate::time::Time;
use crate::verdict::{Digest, Verdict, Word};

/// What [`Message::schema`] says today.
const SCHEMA: u32 = 1;

/// A verdict for programs.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Message {
    /// The version of the meaning of these fields.
    pub schema: u32,
    /// How it went and how sure that is, in one word.
    pub verdict: Word,
    /// Whether this is enough to commit the source as it is now: stock Rust had the last word about it, and it passes.
    /// That can also be so after a contradiction, if only the engine failed. It is never so where a commit has
    /// something else than the worktree, because Git was told not to look at all of it: at some files, or at who can
    /// execute them.
    pub may_commit: bool,
    /// What to do now.
    pub next: String,
    /// Earlier answers to this worktree that turned out to be wrong, whatever this one is about. They matter more.
    pub alarms: Vec<Message>,
    /// The reason, when there is something to explain.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The version of the source, by the beginning of its name.
    #[serde(serialize_with = "briefly")]
    pub snapshot: Digest,
    /// The tools and settings around it, in the same way.
    #[serde(serialize_with = "briefly")]
    pub environment: Digest,
    /// What was asked.
    pub command: Command,
    /// Who answered first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<Speaker>,
    /// Stock Rust, once it has spoken. Until then this is not here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stock: Option<Speaker>,
    /// What happened to the tests, in the words of whoever spoke last.
    pub tests: Tests,
    /// What does not compile, in the words of whoever spoke last.
    pub errors: Vec<CompileError>,
    /// How many things the compiler warned about, as far as whoever spoke last says.
    pub warnings: usize,
    /// When somebody answered first.
    pub answered_at: Time,
    /// When stock Rust had the last word, or a newer source took its place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<Time>,
}

/// Enough of a name to see whether two messages are about the same. When all is well, the whole ones were a quarter of
/// what an agent had to read.
fn briefly<S: Serializer>(name: &Digest, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&name.to_string()[..16])
}

/// Who said something.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Speaker {
    /// Its name.
    pub name: String,
    /// The version that really ran.
    pub version: String,
    /// What it spent, in thousandths of a second of processor.
    pub cpu_ms: u64,
}

/// What happened to the tests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Tests {
    /// How many have a result, reused ones included.
    pub ran: usize,
    /// How many of those have an earlier result.
    pub reused: usize,
    /// How many did not run because their author asked for that.
    pub ignored: usize,
    /// The ones that failed.
    pub failed: Vec<TestName>,
    /// The ones that change their mind on the same source. They did not count, unless they are in `failed` too: stock
    /// Rust never passed those.
    pub unstable: Vec<TestName>,
    /// Those of `failed` that passed where somebody asked. Stock Rust has only seen them fail in its copy of the
    /// source, which has another path, and of what Git ignores only what is not too large.
    pub failed_only_in_copy: Vec<TestName>,
}

impl Message {
    /// Says a verdict to somebody whose source is `current`, with the alarms that they have not heard yet. About any
    /// other source it says that it is superseded, whatever it was. If theirs `lacks_files` that a commit has, nothing
    /// that is known about it is enough for one.
    pub fn new(verdict: &Verdict, current: &Digest, lacks_files: bool, alarms: &[Verdict]) -> Self {
        let is_current = verdict.subject().snapshot == *current;
        let with = |it: &Verdict, word| Self::with(it, word, current, lacks_files);
        let this = with(verdict, if is_current { verdict.word() } else { Word::Superseded });
        if alarms.is_empty() {
            return this;
        }
        // Whatever each one says, what this worktree believed was wrong.
        let next = Word::Contradicted.advice();
        let alarms = alarms.iter().map(|it| Self { next: next.into(), ..with(it, it.word()) });
        Self {
            next: format!("Stop: an earlier answer was wrong. Look at `alarms` first. About this one: {}", this.next),
            alarms: alarms.collect(),
            ..this
        }
    }

    fn with(verdict: &Verdict, word: Word, current: &Digest, lacks_files: bool) -> Self {
        let subject = verdict.subject().clone();
        let (is_enough, tests) = (verdict.allows_commit(current), Tests::of(verdict));
        let may_commit = is_enough && !lacks_files;
        let next = match word {
            Word::Contradicted if may_commit => {
                "Stop: the first answer was wrong, and there is nothing to fix. You can commit this."
            }
            Word::Contradicted if is_enough => {
                "Stop: the first answer was wrong, and there is nothing to fix. A commit may have something else than \
                 what is here, because Git was told not to look at all of it. Before you make one, stage it and ask \
                 `chispa guard`."
            }
            Word::ConfirmedPass if lacks_files => {
                "This is right about what is here. A commit may have something else, because Git was told not to look \
                 at all of it. Before you make one, stage it and ask `chispa guard`."
            }
            Word::ConfirmedPass if verdict.is_unasked() => {
                "This is right, but nobody has asked for it since the last edit, and it leaves out the other packages. \
                 Before you commit, ask for all of them with `--workspace`, or for these again."
            }
            Word::ConfirmedPass if !may_commit => "This is right. Before you commit, every test has to pass too.",
            Word::ConfirmedFail if verdict.only_fails_in_copy() => {
                "It passes where somebody asked. Look for what the copy does not have, such as a file that Git ignores \
                 or a shorter path. Stock Rust has the last word here, with `--engine stock`."
            }
            // Nobody will ever know more, however long they wait.
            Word::Unanswered if verdict.last().exit_code.is_some() => {
                "Look at the command: Cargo does not do that, so this says nothing about the source."
            }
            _ => word.advice(),
        };
        Self {
            schema: SCHEMA,
            verdict: word,
            may_commit,
            next: next.into(),
            alarms: Vec::new(),
            why: verdict.why(),
            snapshot: subject.snapshot,
            environment: subject.environment,
            command: subject.command,
            engine: verdict.engine().and_then(Speaker::of),
            stock: verdict.stock().and_then(Speaker::of),
            tests,
            errors: verdict.last().errors.clone(),
            warnings: verdict.last().warnings,
            answered_at: verdict.answered_at(),
            settled_at: verdict.settled_at(),
        }
    }
}

impl Speaker {
    fn of(answer: &Answer) -> Option<Self> {
        let it = answer.engine.as_ref()?;
        let cpu_ms = (answer.cpu_seconds * 1000.0) as u64;
        Some(Self { name: it.engine.clone(), version: it.version.clone(), cpu_ms })
    }
}

impl Tests {
    fn of(verdict: &Verdict) -> Self {
        let answer = verdict.last();
        let ran = that_ran(answer).count();
        let failed = answer.tests.iter().filter(|it| it.result == TestResult::Failed);
        Self {
            ran,
            reused: that_ran(answer).filter(|it| it.cached).count(),
            ignored: answer.tests.len() - ran,
            failed: failed.map(TestName::from).collect(),
            unstable: verdict.unstable().to_vec(),
            failed_only_in_copy: verdict.failed_only_in_copy().to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::{Value, json};

    use super::*;
    use crate::examples::{about, at, says, settle};
    use crate::trial::{ROUNDS, Rerun, Ruling, judge};
    use crate::verdict::{STOCK, Stock};

    fn verdict(engine: &str) -> Verdict {
        Verdict::answered(about("test"), says("fast", engine), at(1))
    }

    fn confirmed(words: &str) -> Verdict {
        Verdict::by_stock(Stock::new(about("test"), says(STOCK, words), "1.0").unwrap(), at(2))
    }

    fn said(verdict: &Verdict) -> Value {
        serde_json::to_value(Message::new(verdict, &about("test").snapshot, false, &[])).unwrap()
    }

    #[test]
    fn everything_a_program_needs_is_there() {
        let expected = json!({
            "schema": 1,
            "verdict": "provisional_fail",
            "may_commit": false,
            "next": "Look at what fails. Stock Rust has not confirmed it yet.",
            "snapshot": about("test").snapshot.to_string()[..16],
            "environment": about("test").environment.to_string()[..16],
            "command": {"dir": "", "args": ["test"]},
            "engine": {"name": "fast", "version": "1.0", "cpu_ms": 1000},
            "tests": {
                "ran": 3, "reused": 1, "ignored": 2, "failed": [{"program": "lib", "name": "b"}], "unstable": [],
                "failed_only_in_copy": []
            },
            "errors": [],
            "warnings": 0,
            "answered_at": 1000,
            "alarms": []
        });
        assert_eq!(said(&verdict("a+ lib/b- c= d~ e~=")), expected, "nobody can reuse what never ran");
    }

    #[test]
    fn the_word_comes_first() {
        let text = serde_json::to_string(&Message::new(&verdict("a+"), &about("test").snapshot, false, &[])).unwrap();
        assert!(text.starts_with(r#"{"schema":1,"verdict":"provisional_pass","may_commit":false,"next":"#), "{text}");
        assert!(text.find("alarms") < text.find("snapshot"), "some read only the beginning: {text}");
    }

    #[test]
    fn nothing_says_only_that_it_passed() {
        let newer = about("test").environment;
        for verdict in [
            verdict("a+ b="),
            verdict("a+ b-"),
            verdict("?killed"),
            verdict("a+").superseded(newer, at(3)).unwrap(),
            confirmed("a+"),
        ] {
            let text = said(&verdict).to_string();
            assert!(!text.contains("\"passed\"") && !text.contains("\"pass\""), "{text}");
        }
    }

    #[test]
    fn what_passes_with_stock_rust_may_be_committed() {
        assert_eq!(said(&confirmed("a+"))["may_commit"], true);
        assert_eq!(said(&confirmed("a+"))["stock"]["name"], "stock");
        for verdict in [confirmed("a-"), verdict("a+"), verdict("?killed")] {
            assert_eq!(said(&verdict)["may_commit"], false);
        }
        let wrong = said(&settle(&verdict("E0308@lib.rs:3"), "a+"));
        assert_eq!((&wrong["verdict"], &wrong["may_commit"]), (&json!("contradicted"), &json!(true)));
        assert_eq!(
            wrong["next"],
            "Stop: the first answer was wrong, and there is nothing to fix. You can commit this."
        );
        let wrong = said(&settle(&verdict("a+"), "E0502@lib.rs:9"));
        assert_eq!((&wrong["may_commit"], &wrong["next"]), (&json!(false), &json!(Word::Contradicted.advice())));
        assert_eq!(said(&verdict("a+")).get("stock"), None, "it has not spoken");
        assert_eq!(said(&verdict("?killed"))["why"], "killed");
    }

    #[test]
    fn what_only_compiles_may_not_be_committed() {
        let check = Verdict::by_stock(Stock::new(about("check"), says(STOCK, ""), "1.0").unwrap(), at(2));
        let said = said(&check);
        assert_eq!((&said["verdict"], &said["may_commit"]), (&json!("confirmed_pass"), &json!(false)));
        assert!(said["next"].as_str().unwrap().contains("every test has to pass too"), "{said}");
    }

    /// Nothing that anybody asks there is about all that a commit has.
    #[test]
    fn where_files_are_missing_only_the_guard_can_say_yes() {
        let (engine_was_wrong, compiles) = (settle(&verdict("E0308@lib.rs:3"), "a+"), confirmed("a+").unasked());
        for (verdict, word) in [
            (confirmed("a+"), Word::ConfirmedPass),
            (compiles, Word::ConfirmedPass),
            (engine_was_wrong.clone(), Word::Contradicted),
        ] {
            let message = Message::new(&verdict, &about("test").snapshot, true, &[]);
            assert_eq!((message.verdict, message.may_commit), (word, false));
            assert!(message.next.ends_with("stage it and ask `chispa guard`."), "{}", message.next);
        }
        let failed = Message::new(&confirmed("a-"), &about("test").snapshot, true, &[engine_was_wrong]);
        assert!(failed.next.ends_with(Word::ConfirmedFail.advice()) && !failed.alarms[0].may_commit);
    }

    #[test]
    fn whoever_has_not_asked_hears_what_is_missing_for_a_commit() {
        let said = said(&confirmed("a+").unasked());
        assert_eq!((&said["verdict"], &said["may_commit"]), (&json!("confirmed_pass"), &json!(false)));
        let next = said["next"].as_str().unwrap();
        assert!(next.contains("nobody has asked") && next.contains("`--workspace`"), "{next}");
    }

    #[test]
    fn what_to_do_about_a_failure_depends_on_where_it_fails() {
        let next = |verdict: &Verdict| said(verdict)["next"].as_str().unwrap().to_owned();
        assert_eq!(next(&confirmed("a-")), Word::ConfirmedFail.advice());
        let only_in_copy = |engine: &str, stock: &str, again: &str| {
            let (subject, stock) = (about("test"), says(STOCK, stock));
            let stock = Stock::new(subject.clone(), stock, "1.0").unwrap();
            let again = Rerun { engine: says("fast", again), stock: stock.clone(), where_asked: None };
            let verdict = Verdict::answered(subject, says("fast", engine), at(1));
            match judge(&verdict, &stock, &vec![again; ROUNDS], &BTreeSet::new(), at(2)).unwrap() {
                Ruling::Settled { verdict, .. } => verdict,
                other => panic!("{other:?}"),
            }
        };
        let alone = only_in_copy("a+ b+", "a+ b-", "a+ b-");
        assert!(next(&alone).starts_with("It passes where somebody asked"), "{}", next(&alone));
        let with_another = only_in_copy("a- b+", "a- b-", "a- b-");
        assert_eq!(with_another.word(), Word::ConfirmedFail);
        assert_eq!(next(&with_another), Word::ConfirmedFail.advice(), "the other one fails everywhere");
    }

    #[test]
    fn whoever_has_no_answer_hears_whether_to_ask_again() {
        assert_eq!(said(&verdict("?killed"))["next"], Word::Unanswered.advice());
        let refused = Answer { exit_code: Some(101), ..says("fast", "?no-such-option") };
        let verdict = Verdict::answered(about("test"), refused, at(1));
        assert!(said(&verdict)["next"].as_str().unwrap().starts_with("Look at the command"));
    }

    #[test]
    fn a_verdict_about_another_source_is_never_current() {
        let current = about("test").environment;
        for verdict in [confirmed("a+"), confirmed("a-"), verdict("a+"), verdict("?killed")] {
            let message = Message::new(&verdict, &current, false, &[]);
            assert_eq!(message.verdict, Word::Superseded);
            assert!(!message.may_commit);
            assert_eq!(message.next, Word::Superseded.advice());
        }
    }

    #[test]
    fn alarms_travel_with_any_answer_and_keep_their_own_word() {
        let old = Verdict::by_stock(Stock::new(about("check"), says(STOCK, "E0502@lib.rs:9"), "1.0").unwrap(), at(2));
        let current = about("test").snapshot;
        let message = serde_json::to_value(Message::new(&verdict("a+"), &current, false, &[old])).unwrap();
        assert_eq!(message["verdict"], "provisional_pass");
        assert!(message["next"].as_str().unwrap().starts_with("Stop: an earlier answer was wrong. Look at `alarms`"));
        assert_eq!(message["alarms"][0]["verdict"], "confirmed_fail");
        assert_eq!(message["alarms"][0]["errors"][0]["code"], "E0502");
        assert_eq!(message["alarms"][0]["command"]["args"], json!(["check"]));

        let message = Message::new(&verdict("a+"), &about("test").environment, false, &[confirmed("a+")]);
        assert_eq!(message.alarms[0].verdict, Word::ConfirmedPass, "they had been told that it fails");
        assert_eq!(message.alarms[0].next, Word::Contradicted.advice(), "and not that they can commit an old source");

        let wrong = settle(&verdict("E0308@lib.rs:3"), "a+");
        for (current, may_commit) in [(current, true), (about("test").environment, false)] {
            let message = Message::new(&verdict("a+"), &current, false, std::slice::from_ref(&wrong));
            assert_eq!(message.alarms[0].verdict, Word::Contradicted);
            assert_eq!(message.alarms[0].may_commit, may_commit, "it says what can be done with the source of now");
        }
    }
}
