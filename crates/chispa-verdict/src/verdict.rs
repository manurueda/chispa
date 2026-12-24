//! What is known about one version of the source, and how sure it is.
//!
//! | From | To | Because |
//! |---|---|---|
//! | | Provisional | An engine answered |
//! | | Unanswered | It could not |
//! | | Confirmed | Only stock Rust was asked |
//! | Provisional | Confirmed | Stock Rust agrees |
//! | Provisional | Contradicted | It does not |
//! | Provisional | Superseded | A newer version of the source matters more |
//! | Unanswered | Confirmed | Stock Rust answered alone |
//!
//! Everything else is [refused](Refused), and nothing leaves the last three. If stock Rust is asked again about the
//! same source, that is a new verdict. The rules behind the types:
//!
//! - Only a [`Stock`] answer confirms. An [`Answer`] is not one, so confirming with it does not compile.
//! - From provisional to confirmed or contradicted there is one way, [`judge`](crate::trial::judge), because a test
//!   that differs has to run again before anybody is alarmed.
//! - A verdict has no `passed()`. It has a [`Word`] that also says how sure it is, so nobody can read half of it.
//! - A [`Verdict`] cannot be serialized. For programs there is [`Message`](crate::message::Message), which has the
//!   word, and for our own files the [`Book`](crate::book::Book).
//!
//! *Confirmed* is about trust and not about quality: what is confirmed may be that it fails. And after a contradiction
//! it may be that only the engine failed, and that nothing has to be fixed. So [a commit](Verdict::allows_commit)
//! does not go by the word. It needs that stock Rust had the last word about that source and that it passes, like the
//! hook with `cargo test` that people have today.

use std::fmt;
use std::str::FromStr;

use chispa_engine::{Action, Answer, Outcome, TestResult};
use serde::{Deserialize, Serialize};

use crate::compare::{Comparison, TestName, says_nothing};
use crate::kept::Kept;
use crate::time::Time;

/// How the engine whose answers are final calls itself.
pub const STOCK: &str = "stock";

/// The name of something by its content: 64 hexadecimal digits that somebody else computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Digest(blake3::Hash);

impl FromStr for Digest {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        blake3::Hash::from_hex(text).map(Self).map_err(|_| format!("`{text}` is not a name of 64 hexadecimal digits"))
    }
}

impl TryFrom<String> for Digest {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<Digest> for String {
    fn from(it: Digest) -> Self {
        it.to_string()
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.to_hex())
    }
}

/// What a verdict is about. If any of this changes, it is about something else.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Subject {
    /// The exact version of the source.
    pub snapshot: Digest,
    /// The tools and settings around it.
    pub environment: Digest,
    /// What was asked about it.
    pub command: Command,
}

/// A command as somebody typed it, and where.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Command {
    /// The directory inside the worktree, and nothing for its root. Cargo chooses packages by it.
    pub dir: String,
    /// The words, from `test` on.
    pub args: Vec<String>,
}

/// Options of `cargo test` that take the next word, if it is not another option.
///
/// If one is missing here, what follows it looks like the name of a test. Then something is confirmed that did not
/// have to be, and nothing worse.
pub(crate) const WITH_A_VALUE: [&str; 17] = [
    "-F",
    "-Z",
    "-j",
    "-p",
    "--bench",
    "--bin",
    "--color",
    "--config",
    "--example",
    "--exclude",
    "--features",
    "--jobs",
    "--manifest-path",
    "--package",
    "--profile",
    "--target",
    "--test",
];
/// The same for the test programs, which get what comes after `--`.
const OF_THE_PROGRAMS: [&str; 7] =
    ["-Z", "--color", "--format", "--logfile", "--shuffle-seed", "--skip", "--test-threads"];

impl Command {
    /// Whether this is about running tests, and not only about compiling.
    pub fn is_test(&self) -> bool {
        self.args.first().is_some_and(|it| it == Action::Test.name())
    }

    /// Whether it runs every test of the programs that it is about. If somebody chooses them by name, perhaps none
    /// has that name.
    pub fn runs_every_test(&self) -> bool {
        let words = self.args.get(1..).unwrap_or_default();
        let (cargo, programs) = words.split_at(words.iter().position(|it| it == "--").unwrap_or(words.len()));
        let is_a_part = |it: &String| matches!(it.as_str(), "--no-run" | "--list" | "--ignored" | "--help" | "-h");
        self.is_test()
            && !words.iter().any(is_a_part)
            // Before `--` this is the name of a program.
            && !programs.iter().any(|it| it == "--bench")
            && !has_names(cargo, &WITH_A_VALUE)
            && !has_names(programs.get(1..).unwrap_or_default(), &OF_THE_PROGRAMS)
    }

    /// The same command, only with these tests and as few others as possible. Whole programs do not have a name to
    /// choose them by.
    pub fn only(&self, tests: &[TestName]) -> Self {
        let mut command = self.clone();
        let Some(names) = tests.iter().map(|it| it.name.as_deref()).collect::<Option<Vec<_>>>() else { return command };
        if !command.args.iter().any(|it| it == "--") {
            command.args.push("--".into());
        }
        // The names of doc tests have spaces, and rustdoc cuts them there. Their first word is the file where they are.
        let are_whole = names.iter().all(|it| !it.contains(' '));
        // Test programs do not take it twice.
        if are_whole && !command.args.iter().any(|it| it == "--exact") {
            command.args.push("--exact".into());
        }
        command.args.extend(names.iter().filter_map(|it| it.split(' ').next()).map(Into::into));
        command
    }
}

/// Whether there is a word that is neither an option nor the value of one.
fn has_names(words: &[String], with_a_value: &[&str]) -> bool {
    let is_option = |it: &String| it.starts_with('-');
    let before = std::iter::once(None).chain(words.iter().map(Some));
    let is_value = |before: Option<&String>| before.is_some_and(|it| with_a_value.contains(&it.as_str()));
    words.iter().zip(before).any(|(word, before)| !is_option(word) && !is_value(before))
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.args.join(" "))?;
        if self.dir.is_empty() { Ok(()) } else { write!(f, " (in {})", self.dir) }
    }
}

/// What stock Rust said about something. Only this confirms.
#[derive(Debug, Clone)]
pub struct Stock {
    pub(crate) subject: Subject,
    pub(crate) answer: Answer,
}

impl Stock {
    /// Takes an answer of the toolchain that the project pins, unmodified. `pinned` is its version, as that toolchain
    /// says it.
    ///
    /// The name and the version are checked, against mistakes. They are what the answer says about itself, so the
    /// caller must know that it did run that toolchain.
    pub fn new(subject: Subject, answer: Answer, pinned: &str) -> Result<Self, Refused> {
        match &answer.engine {
            Some(it) if it.engine != STOCK || it.version != pinned => {
                Err(Refused::NotStock { who: format!("{} {}", it.engine, it.version), pinned: pinned.into() })
            }
            // Without a name it has not answered, so it cannot confirm either.
            _ => Ok(Self { subject, answer }),
        }
    }
}

/// A whole verdict in one word, so that nobody can read half of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Word {
    /// A fast engine says that it passes.
    ProvisionalPass,
    /// A fast engine says that it does not.
    ProvisionalFail,
    /// Stock Rust says that it passes.
    ConfirmedPass,
    /// Stock Rust says that it does not.
    ConfirmedFail,
    /// A fast engine was wrong.
    Contradicted,
    /// The source has changed since.
    Superseded,
    /// Nobody can tell yet.
    Unanswered,
}

impl Word {
    /// What it means for whoever asked: what they may do now, and what they may not.
    pub fn advice(self) -> &'static str {
        match self {
            Self::ProvisionalPass => "Keep working. Do not commit, push or release until it is confirmed.",
            Self::ProvisionalFail => "Look at what fails. Stock Rust has not confirmed it yet.",
            Self::ConfirmedPass => "You can commit this.",
            Self::ConfirmedFail => "Fix what fails: stock Rust says so.",
            Self::Contradicted => "Stop: the first answer was wrong. Go by what stock Rust says here.",
            Self::Superseded => "Ask again: the source has changed since.",
            Self::Unanswered => "Nothing is known yet. Ask stock Rust here, with `--engine stock`.",
        }
    }
}

impl fmt::Display for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.serialize(f)
    }
}

/// Why a verdict did not change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Whoever answered is not the toolchain that the project pins.
    NotStock {
        /// Who it was.
        who: String,
        /// Who it had to be.
        pinned: String,
    },
    /// The answer is about another source, other tools or another command.
    SomethingElse,
    /// It was already over, or not where this can happen.
    NotFrom(Word),
}

impl std::error::Error for Refused {}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotStock { who, pinned } => write!(f, "only stock Rust {pinned} confirms, and this was {who}"),
            Self::SomethingElse => f.write_str("the answer is about something else"),
            Self::NotFrom(word) => write!(f, "a verdict that is `{word}` cannot change like that"),
        }
    }
}

/// What is known about one [`Subject`].
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict(pub(crate) Box<Record>);

/// The inside of a [`Verdict`], as the book writes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Record {
    pub subject: Subject,
    /// When somebody answered first.
    pub at: Time,
    pub state: State,
}

/// How sure it is, with what each state needs to exist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub(crate) enum State {
    Provisional {
        engine: Kept,
    },
    Unanswered {
        engine: Kept,
    },
    Confirmed {
        engine: Option<Kept>,
        stock: Kept,
        comparison: Option<Comparison>,
        unstable: Vec<TestName>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        failed_only_in_copy: Vec<TestName>,
        at: Time,
    },
    Contradicted {
        engine: Kept,
        stock: Kept,
        comparison: Comparison,
        at: Time,
    },
    Superseded {
        engine: Kept,
        by: Digest,
        at: Time,
    },
}

impl State {
    /// Where every verdict begins.
    pub fn waiting(answer: Answer) -> Self {
        let unanswered = matches!(answer.outcome, Outcome::Unanswered(_));
        let engine = Kept(answer);
        if unanswered { Self::Unanswered { engine } } else { Self::Provisional { engine } }
    }
}

impl Verdict {
    pub(crate) fn new(record: Record) -> Self {
        Self(Box::new(record))
    }

    /// What an engine answered.
    pub fn answered(subject: Subject, answer: Answer, at: Time) -> Self {
        let mut answer = answer;
        if answer.engine.as_ref().is_some_and(|it| it.engine == STOCK) {
            let reason = format!("an engine that is not stock Rust calls itself `{STOCK}`");
            answer.outcome = Outcome::Unanswered(reason);
        }
        Self::new(Record { subject, at, state: State::waiting(answer) })
    }

    /// What stock Rust answered when nobody else had. There is nothing to confirm.
    pub fn by_stock(stock: Stock, at: Time) -> Self {
        let Stock { subject, mut answer } = stock;
        let state = if let Some(reason) = says_nothing(&answer) {
            answer.outcome = Outcome::Unanswered(reason);
            State::waiting(answer)
        } else {
            let (unstable, failed_only_in_copy) = (Vec::new(), Vec::new());
            State::Confirmed { engine: None, stock: Kept(answer), comparison: None, unstable, failed_only_in_copy, at }
        };
        Self::new(Record { subject, at, state })
    }

    /// A newer version of the source matters more.
    pub fn superseded(self, by: Digest, at: Time) -> Result<Self, Refused> {
        let word = self.word();
        let Record { subject, at: first, state } = *self.0;
        let State::Provisional { engine } = state else { return Err(Refused::NotFrom(word)) };
        Ok(Self::new(Record { subject, at: first, state: State::Superseded { engine, by, at } }))
    }

    /// All of it in one word.
    pub fn word(&self) -> Word {
        let passed = self.last().outcome == Outcome::Passed;
        match &self.0.state {
            State::Provisional { .. } if passed => Word::ProvisionalPass,
            State::Provisional { .. } => Word::ProvisionalFail,
            State::Unanswered { .. } => Word::Unanswered,
            State::Confirmed { .. } if passed => Word::ConfirmedPass,
            State::Confirmed { .. } => Word::ConfirmedFail,
            State::Contradicted { .. } => Word::Contradicted,
            State::Superseded { .. } => Word::Superseded,
        }
    }

    /// Whether this is enough to commit that source, or to push or release it. That it compiles is not, and neither
    /// is that some of the tests pass.
    pub fn allows_commit(&self, source: &Digest) -> bool {
        let Subject { snapshot, command, .. } = &self.0.subject;
        self.belief() == Word::ConfirmedPass && snapshot == source && command.runs_every_test()
    }

    /// What whoever hears this believes from then on: whether it passes, and who says so.
    pub(crate) fn belief(&self) -> Word {
        match self.word() {
            Word::Contradicted if self.last().outcome == Outcome::Passed => Word::ConfirmedPass,
            Word::Contradicted => Word::ConfirmedFail,
            word => word,
        }
    }

    /// Whether somebody who believes this about it has to be interrupted.
    pub(crate) fn misled(&self, belief: Word) -> bool {
        match (belief, self.belief()) {
            // Also if no engine was wrong and a test is unstable: nobody should go on believing that it passes.
            (Word::ProvisionalPass | Word::ConfirmedPass, Word::ConfirmedFail) => true,
            // They are fixing what is not broken. That is not dangerous, so an unstable test is not reason enough: with
            // an alarm for each of those, nobody would read the others.
            (Word::ProvisionalFail, Word::ConfirmedPass) => self.unstable().is_empty(),
            // It fails, and not where they are looking.
            (Word::ProvisionalFail, Word::ConfirmedFail) => self.word() == Word::Contradicted,
            _ => false,
        }
    }

    /// What it is about.
    pub fn subject(&self) -> &Subject {
        &self.0.subject
    }

    /// When somebody answered first.
    pub fn answered_at(&self) -> Time {
        self.0.at
    }

    /// When it stopped waiting for something.
    pub fn settled_at(&self) -> Option<Time> {
        match &self.0.state {
            State::Provisional { .. } | State::Unanswered { .. } => None,
            State::Confirmed { at, .. } | State::Contradicted { at, .. } | State::Superseded { at, .. } => Some(*at),
        }
    }

    /// What the engine said, if one was asked.
    pub fn engine(&self) -> Option<&Answer> {
        match &self.0.state {
            State::Confirmed { engine, .. } => engine.as_ref().map(|it| &it.0),
            State::Provisional { engine }
            | State::Unanswered { engine }
            | State::Contradicted { engine, .. }
            | State::Superseded { engine, .. } => Some(&engine.0),
        }
    }

    /// What stock Rust said, once it has.
    pub fn stock(&self) -> Option<&Answer> {
        match &self.0.state {
            State::Confirmed { stock, .. } | State::Contradicted { stock, .. } => Some(&stock.0),
            _ => None,
        }
    }

    /// The answer of whoever spoke last. Show it only next to the [word](Self::word).
    pub fn last(&self) -> &Answer {
        match &self.0.state {
            State::Confirmed { stock: last, .. }
            | State::Contradicted { stock: last, .. }
            | State::Provisional { engine: last }
            | State::Unanswered { engine: last }
            | State::Superseded { engine: last, .. } => &last.0,
        }
    }

    /// What both answers mean together, if there were two.
    pub fn comparison(&self) -> Option<&Comparison> {
        match &self.0.state {
            State::Confirmed { comparison, .. } => comparison.as_ref(),
            State::Contradicted { comparison, .. } => Some(comparison),
            _ => None,
        }
    }

    /// Tests that change their mind on this same source, so they did not count.
    pub fn unstable(&self) -> &[TestName] {
        if let State::Confirmed { unstable, .. } = &self.0.state { unstable } else { &[] }
    }

    /// Tests that passed where somebody asked, and that stock Rust has only seen fail in a copy of the source. They fail,
    /// and whoever looks for the reason has to know where.
    pub fn failed_only_in_copy(&self) -> &[TestName] {
        if let State::Confirmed { failed_only_in_copy, .. } = &self.0.state { failed_only_in_copy } else { &[] }
    }

    /// Whether nothing else fails.
    pub fn only_fails_in_copy(&self) -> bool {
        let tests = self.failed_only_in_copy();
        let mut failed = self.last().tests.iter().filter(|it| it.result == TestResult::Failed);
        !tests.is_empty() && failed.all(|it| tests.iter().any(|name| name.covers(it)))
    }

    /// Tests of which the engine only said what it remembered, and that was wrong.
    pub fn badly_remembered(&self) -> Vec<TestName> {
        let (Some(engine), Some(Comparison::DifferentBehaviour { tests })) = (self.engine(), self.comparison()) else {
            return Vec::new();
        };
        tests.iter().map(|it| &it.test).filter(|it| it.was_remembered_in(engine)).cloned().collect()
    }

    /// The reason for its state in a sentence, when there is something to explain.
    pub fn why(&self) -> Option<String> {
        if let (State::Unanswered { .. }, Outcome::Unanswered(reason)) = (&self.0.state, &self.last().outcome) {
            return Some(reason.clone());
        }
        let engine = self.engine().and_then(|it| it.engine.as_ref()).map_or("the engine", |it| &it.engine);
        self.comparison()?.explain(engine)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::examples::{about, at, says, settle};
    use crate::trial::{Ruling, judge};

    fn stock(words: &str) -> Stock {
        Stock::new(about("test"), says(STOCK, words), "1.0").unwrap()
    }

    fn answered(words: &str) -> Verdict {
        Verdict::answered(about("test"), says("fast", words), at(1))
    }

    fn word(words: &str) -> Word {
        answered(words).word()
    }

    #[test]
    fn some_of_the_tests_are_not_all_of_them() {
        let runs_all = |words: &str| {
            let args = words.split(' ').map(Into::into).collect();
            Command { dir: String::new(), args }.runs_every_test()
        };
        for words in [
            "test",
            "test --workspace --exclude leaf -j 4 --features a,b",
            "test -p leaf --lib --package=other --test outside",
            "test -- --skip network --test-threads 1 --include-ignored",
            "test --bench speed",
        ] {
            assert!(runs_all(words), "{words}");
        }
        for words in [
            "test adds",
            "test -p leaf adds",
            "test --lib adds",
            "test --no-run",
            "test -- adds",
            "test -- --exact adds",
            "test -- --ignored",
            "test -p leaf -- --list",
            "test -- --help",
            "test -- -h",
            "test -- --bench",
            "test --unknown value",
            "check",
        ] {
            assert!(!runs_all(words), "{words}");
        }
    }

    #[test]
    fn only_the_tests_in_doubt_run_again() {
        let command = |words: &str| Command { dir: "leaf".into(), args: words.split(' ').map(Into::into).collect() };
        let test =
            |name: Option<&str>| TestName { program: Some("leaf/src/lib.rs".into()), name: name.map(Into::into) };
        let two = [test(Some("one")), test(Some("two"))];
        assert_eq!(command("test -p leaf").only(&two), command("test -p leaf -- --exact one two"));
        assert_eq!(command("test -- --nocapture").only(&two), command("test -- --nocapture --exact one two"));
        assert_eq!(command("test -- --exact one").only(&two[..1]), command("test -- --exact one one"));
        let doc = [test(Some("one")), test(Some("leaf/src/lib.rs - add (line 3)"))];
        assert_eq!(command("test").only(&doc), command("test -- one leaf/src/lib.rs"));
        let program = [test(Some("one")), test(None)];
        assert_eq!(command("test").only(&program), command("test"), "nobody knows how to choose a whole program");
    }

    #[test]
    fn an_engine_can_only_say_something_provisional() {
        assert_eq!(word("a+"), Word::ProvisionalPass);
        assert_eq!(word("a+ b-"), Word::ProvisionalFail);
        assert_eq!(word("E0308@lib.rs:3"), Word::ProvisionalFail);
        assert_eq!(word("a+ ?killed"), Word::Unanswered);
    }

    #[test]
    fn stock_alone_needs_no_confirmation() {
        for (words, expected) in [("a+", Word::ConfirmedPass), ("a-", Word::ConfirmedFail)] {
            let verdict = Verdict::by_stock(stock(words), at(1));
            assert_eq!(verdict.word(), expected);
            assert_eq!((verdict.engine(), verdict.comparison()), (None, None));
            assert_eq!(verdict.last(), &says(STOCK, words));
        }
        let silent = Verdict::by_stock(stock("?killed"), at(1));
        assert_eq!(
            (silent.word(), silent.why().as_deref()),
            (Word::Unanswered, Some("stock Rust did not answer: killed"))
        );
        assert_eq!(Verdict::by_stock(stock("a="), at(1)).word(), Word::Unanswered, "nobody has run it now");
    }

    #[test]
    fn only_the_pinned_toolchain_is_stock() {
        let refused = |answer, pinned| Stock::new(about("test"), answer, pinned).unwrap_err().to_string();
        assert_eq!(refused(says("ohm", "a+"), "1.0"), "only stock Rust 1.0 confirms, and this was ohm 1.0");
        assert_eq!(refused(says(STOCK, "a+"), "1.1"), "only stock Rust 1.1 confirms, and this was stock 1.0");
        assert!(Stock::new(about("test"), chispa_engine::read([""; 0]), "1.0").is_ok(), "it died, and says nothing");
    }

    #[test]
    fn nobody_can_pose_as_stock() {
        let verdict = Verdict::answered(about("test"), says(STOCK, "a+"), at(1));
        assert_eq!(verdict.word(), Word::Unanswered);
        assert_eq!(verdict.why().as_deref(), Some("an engine that is not stock Rust calls itself `stock`"));
        assert_eq!(verdict.word().to_string(), "unanswered", "people see the same word as programs");
    }

    #[test]
    fn only_what_is_provisional_can_be_superseded() {
        let newer = about("test").environment;
        let verdict = |words| Verdict::answered(about("test"), says("fast", words), at(1));
        let superseded = verdict("a+").superseded(newer, at(2)).unwrap();
        assert_eq!(superseded.word(), Word::Superseded);
        assert_eq!(superseded.settled_at(), Some(at(2)));
        assert_eq!(superseded.superseded(newer, at(3)), Err(Refused::NotFrom(Word::Superseded)));
        assert_eq!(verdict("?killed").superseded(newer, at(2)), Err(Refused::NotFrom(Word::Unanswered)));
        let confirmed = Verdict::by_stock(stock("a+"), at(1));
        assert_eq!(confirmed.superseded(newer, at(2)), Err(Refused::NotFrom(Word::ConfirmedPass)));
    }

    #[test]
    fn a_commit_needs_that_stock_rust_had_the_last_word_and_that_it_passes() {
        let allows = |verdict: Verdict| verdict.allows_commit(&about("test").snapshot);
        assert!(allows(Verdict::by_stock(stock("a+"), at(1))));
        assert!(!allows(Verdict::by_stock(stock("a-"), at(1))));
        for words in ["a+", "a-", "?killed"] {
            assert!(!allows(answered(words)), "{words}");
        }
        let elsewhere = about("test").environment;
        assert!(!Verdict::by_stock(stock("a+"), at(1)).allows_commit(&elsewhere), "another source");

        let too_strict = settle(&answered("E0308@lib.rs:3"), "a+");
        assert_eq!(too_strict.word(), Word::Contradicted);
        assert!(allows(too_strict), "only the engine was wrong, so nothing has to be fixed");
        assert!(!allows(settle(&answered("E0308@lib.rs:3"), "a-")));
        assert!(!allows(settle(&answered("a+"), "E0502@lib.rs:9")));
    }

    #[test]
    fn whoever_believes_something_wrong_is_interrupted() {
        use Word::*;
        let known = BTreeSet::from([TestName { program: None, name: Some("a".into()) }]);
        let unstable = match judge(&answered("a-"), &stock("a+"), &[], &known, at(2)).unwrap() {
            Ruling::Settled { verdict, .. } => verdict,
            other => panic!("{other:?}"),
        };
        for (name, verdict, expected) in [
            ("nobody knows yet", answered("a+"), &[][..]),
            ("nobody can tell", answered("?killed"), &[]),
            ("it passes", settle(&answered("a+"), "a+"), &[ProvisionalFail]),
            ("it passes, and a test is unstable", unstable, &[]),
            ("it fails", settle(&answered("a-"), "a-"), &[ProvisionalPass, ConfirmedPass]),
            ("only the engine fails", settle(&answered("E0308@lib.rs:3"), "a+"), &[ProvisionalFail]),
            (
                "only the engine passes",
                settle(&answered("a+"), "E0502@lib.rs:9"),
                &[ProvisionalPass, ProvisionalFail, ConfirmedPass],
            ),
        ] {
            let all = [ProvisionalPass, ProvisionalFail, ConfirmedPass, ConfirmedFail, Superseded, Unanswered];
            let misled: Vec<_> = all.into_iter().filter(|it| verdict.misled(*it)).collect();
            assert_eq!(misled, expected, "{name}");
        }
    }

    #[test]
    fn a_digest_has_64_hexadecimal_digits() {
        let text = "7f3a".repeat(16);
        assert_eq!(text.parse::<Digest>().unwrap().to_string(), text);
        assert_eq!(serde_json::from_value::<Digest>(text.clone().into()).unwrap().to_string(), text);
        for wrong in ["", "7f3a", &text[1..], &text.replace('7', "x"), &format!("{text}0")] {
            assert!(wrong.parse::<Digest>().is_err(), "{wrong}");
        }
    }
}
