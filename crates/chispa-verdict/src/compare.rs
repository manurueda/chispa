//! Two answers to the same question, and what it means when they are not the same.
//!
//! | Engine | Stock Rust | Meaning |
//! |---|---|---|
//! | Passed | Passed, same tests | [`Comparison::Agreement`] |
//! | Failed | Failed, same tests or same error | [`Comparison::Agreement`] |
//! | Passed | Does not compile | [`Comparison::TooPermissive`], the most dangerous one |
//! | Does not compile | Passed | [`Comparison::TooStrict`] |
//! | A test passes | It fails, or the reverse | [`Comparison::DifferentBehaviour`], if it persists |
//! | Any | Could not run | [`Comparison::NotComparable`]: we know nothing |
//!
//! The table leaves some cases open. These are the rules for them, and why:
//!
//! - **Both refuse the program, for different reasons.** What was claimed, that it does not build, is true. Whoever
//!   acted on it did right, so it confirms, with the words of stock Rust. But a compiler often stops before it
//!   reaches what the other one reports, so this proves neither that the engine was right nor that it was wrong. That
//!   is [`Comparison::SameConclusion`]: it teaches nothing about the engine. One error in common is enough to call it
//!   agreement.
//! - **An error in common** has the same place and the same code, whatever its words. An engine without codes of its
//!   own is compared by place alone.
//! - **A test that only one side ran.** If both conclude the same, it is `SameConclusion` too: an engine that quietly
//!   runs fewer tests earns no trust for it. If they conclude differently and that test is the reason, it is
//!   different behaviour.
//! - **Ignored tests** did not run, so they claim nothing. Ignored and absent are the same.
//! - **Two tests with the same name in the same program** stand together: the name fails if one of them fails. If
//!   there are more of them on one side, the tests are not the same.
//! - **A test without a name** stands for its whole program. If one side knows only the program, both are compared at
//!   that level. If one side does not say in which program its tests live, both are compared by name alone.
//! - **Results the engine reused** (`cached`) are claims like any other, and claims are what we want to check. Stock
//!   Rust has to run everything: what it reused was not checked now.
//! - **Stock Rust does not find a file or a variable that the engine found.** It ran in another place, a copy without
//!   the files that Git ignores. That says something about the place and nothing about the engine.
//! - **Exit codes** are for people and scripts. Two answers that differ only in that are the same.
//!
//! Whether a difference between tests persists is decided by whoever runs them again. Here every answer is taken at
//! its word.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use chispa_engine::{Answer, CompileError, Outcome, Test, TestResult};
use serde::{Deserialize, Serialize};

/// The name of a test in any answer. Without a name it is a whole program, and without a program
/// either, everything that ran.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TestName {
    /// The test program, by its source.
    pub program: Option<String>,
    /// The full name inside it.
    pub name: Option<String>,
}

impl TestName {
    const EVERYTHING: Self = Self { program: None, name: None };

    /// Whether this is everything that ran, and not one test or one program.
    pub(crate) fn is_everything(&self) -> bool {
        *self == Self::EVERYTHING
    }

    /// Whether this test is the one with this name, or one of them.
    pub(crate) fn covers(&self, test: &Test) -> bool {
        let fits = |mine: &Option<String>, its| mine.is_none() || mine == its;
        fits(&self.program, &test.program) && fits(&self.name, &test.name)
    }

    /// Whether they are the same, or one of them is the whole program where the other one is.
    pub(crate) fn meets(&self, other: &Self) -> bool {
        let is_whole = self.program.is_some() && (self.name.is_none() || other.name.is_none());
        self == other || is_whole && self.program == other.program
    }

    /// Whether this answer says how it ended some other time.
    pub(crate) fn was_remembered_in(&self, answer: &Answer) -> bool {
        that_ran(answer).any(|it| it.cached && self.covers(it))
    }

    /// How it ended in this answer, if it ran.
    pub(crate) fn result_in(&self, answer: &Answer) -> Option<TestResult> {
        let end = ended(answer).filter(|_| answer.errors.is_empty())?;
        if self.is_everything() {
            return Some(end);
        }
        let worst = |one, other| if one == TestResult::Failed { one } else { other };
        // A program that crashes gives no names, so its end is the end of every test that is missing.
        let elsewhere = |it: &Test| it.program.is_some() && self.program.is_some() && it.program != self.program;
        let whole = |it: &&Test| it.name.is_none() && !elsewhere(it);
        let mine = that_ran(answer).filter(|it| self.covers(it)).map(|it| it.result).reduce(worst);
        mine.or_else(|| that_ran(answer).filter(whole).map(|it| it.result).reduce(worst))
    }
}

impl From<&Test> for TestName {
    fn from(test: &Test) -> Self {
        Self { program: test.program.clone(), name: test.name.clone() }
    }
}

impl fmt::Display for TestName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.program, &self.name) {
            (Some(program), Some(name)) => write!(f, "{program}: {name}"),
            (Some(one), None) | (None, Some(one)) => f.write_str(one),
            (None, None) => f.write_str("the whole run"),
        }
    }
}

/// A test that ended in two ways. `None` means that it did not run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    /// Which one.
    pub test: TestName,
    /// How it ended with the engine.
    pub engine: Option<TestResult>,
    /// How it ended with stock Rust.
    pub stock: Option<TestResult>,
}

impl Difference {
    /// The same in a sentence.
    pub fn explain(&self, engine: &str) -> String {
        let how = |it| match it {
            Some(TestResult::Passed) => "passes",
            Some(TestResult::Failed) => "fails",
            Some(TestResult::Ignored) | None => "does not run",
        };
        format!("{} {} with {engine} and {} with stock Rust", self.test, how(self.engine), how(self.stock))
    }
}

/// What two answers to the same question mean together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Comparison {
    /// They say the same about the same.
    Agreement,
    /// They conclude the same for reasons that do not match, so it confirms and proves nothing.
    SameConclusion {
        /// What does not match.
        why: String,
    },
    /// The engine accepts a program that stock Rust refuses.
    TooPermissive {
        /// What stock Rust says.
        errors: Vec<CompileError>,
    },
    /// The engine refuses a program that stock Rust accepts.
    TooStrict {
        /// What the engine says.
        errors: Vec<CompileError>,
    },
    /// It builds with both, and these tests end differently.
    DifferentBehaviour {
        /// The tests that explain it.
        tests: Vec<Difference>,
    },
    /// One of them could not answer, so we know nothing.
    NotComparable {
        /// Why.
        reason: String,
    },
}

impl Comparison {
    /// The same in a sentence, when there is something to explain.
    pub fn explain(&self, engine: &str) -> Option<String> {
        match self {
            Self::Agreement => None,
            Self::SameConclusion { why } => Some(why.clone()),
            Self::TooPermissive { .. } => Some(format!("{engine} accepts a program that stock Rust refuses")),
            Self::TooStrict { .. } => Some(format!("{engine} refuses a program that stock Rust accepts")),
            Self::DifferentBehaviour { tests } => {
                let (first, rest) = tests.split_first()?;
                let more = if rest.is_empty() { String::new() } else { format!(", and {} more differ", rest.len()) };
                Some(first.explain(engine) + &more)
            }
            Self::NotComparable { reason } => Some(reason.clone()),
        }
    }
}

/// Compares what an engine said with what stock Rust said.
pub fn compare(engine: &Answer, stock: &Answer) -> Comparison {
    let unknown = |reason| Comparison::NotComparable { reason };
    if let Outcome::Unanswered(reason) = &engine.outcome {
        return unknown(format!("the engine did not answer: {reason}"));
    }
    if let Some(reason) = says_nothing(stock) {
        return unknown(reason);
    }
    let refused_in_silence = |it: &Answer| it.outcome == Outcome::Failed && it.tests.is_empty();
    match (engine.errors.is_empty(), stock.errors.is_empty()) {
        (true, true) => behaviour(engine, stock),
        (true, false) if refused_in_silence(engine) => same_conclusion("the engine failed without saying why"),
        (false, true) if refused_in_silence(stock) => same_conclusion("stock Rust failed without saying why"),
        (true, false) => match stock.errors.iter().find(|it| is_about_the_place(it)) {
            Some(CompileError { message, .. }) => {
                unknown(format!("stock Rust did not find something that the engine found: {message}"))
            }
            None => Comparison::TooPermissive { errors: stock.errors.clone() },
        },
        (false, true) => Comparison::TooStrict { errors: engine.errors.clone() },
        (false, false) if engine.errors.iter().any(|ours| stock.errors.iter().any(|theirs| is_same(ours, theirs))) => {
            Comparison::Agreement
        }
        (false, false) => same_conclusion("both refuse the program, for different reasons"),
    }
}

/// The tests that have a result. An ignored one says nothing, not even if somebody reused it.
pub(crate) fn that_ran(answer: &Answer) -> impl Iterator<Item = &Test> {
    answer.tests.iter().filter(|it| it.result != TestResult::Ignored)
}

/// Why this answer of stock Rust decides nothing, if that is so.
pub(crate) fn says_nothing(stock: &Answer) -> Option<String> {
    if let Outcome::Unanswered(reason) = &stock.outcome {
        return Some(format!("stock Rust did not answer: {reason}"));
    }
    let reused = TestName::from(that_ran(stock).find(|it| it.cached)?);
    Some(format!("stock Rust reused the result of {reused} instead of running it"))
}

fn same_conclusion(why: impl Into<String>) -> Comparison {
    Comparison::SameConclusion { why: why.into() }
}

/// Whether two sides mean the same error, in whatever words.
fn is_same(one: &CompileError, other: &CompileError) -> bool {
    match (&one.at, &other.at) {
        (Some(here), Some(there)) => {
            here == there && (one.code == other.code || one.code.is_none() || other.code.is_none())
        }
        (None, None) => one.code.is_some() && one.code == other.code,
        _ => false,
    }
}

/// Whether this error only says that something is not there.
fn is_about_the_place(error: &CompileError) -> bool {
    // E0583 is `mod name;` without its file. `include_str!` and `env!` have no codes, only words.
    let words = ["couldn't read `", "No such file or directory", "not defined at compile time"];
    error.code.as_deref() == Some("E0583") || words.iter().any(|it| error.message.contains(it))
}

/// Compares two answers that built the program.
fn behaviour(engine: &Answer, stock: &Answer) -> Comparison {
    let detail = Detail::shared_by(engine, stock);
    let (ours, theirs) = (detail.results(engine), detail.results(stock));
    let same_end = engine.outcome == stock.outcome;
    let mut tests = different(&ours, &theirs, same_end);
    if tests.is_empty() && !same_end {
        tests.push(Difference { test: TestName::EVERYTHING, engine: ended(engine), stock: ended(stock) });
    }
    if !tests.is_empty() {
        return Comparison::DifferentBehaviour { tests };
    }

    let ran_alone = [ran_alone("the engine", &ours, &theirs), ran_alone("stock Rust", &theirs, &ours)];
    let ran_alone: Vec<_> = ran_alone.into_iter().flatten().collect();
    let uneven = ours.iter().find(|(name, it)| theirs.get(name).is_some_and(|other| other.times != it.times));
    // If the engine says which test failed, stock Rust says the same here.
    let has_failed = |it: &Test| it.result == TestResult::Failed;
    let is_unexplained = engine.outcome == Outcome::Failed && !engine.tests.iter().any(has_failed);
    if !ran_alone.is_empty() {
        same_conclusion(ran_alone.join(", "))
    } else if let Some((name, _)) = uneven {
        same_conclusion(format!("{name} did not run the same number of times"))
    } else if is_unexplained {
        same_conclusion("the engine failed without saying why")
    } else {
        Comparison::Agreement
    }
}

/// The tests that end in two ways. One that only one side ran is among them if it is why the runs do not end the same.
fn different(ours: &Results, theirs: &Results, same_end: bool) -> Vec<Difference> {
    let names: BTreeSet<_> = ours.keys().chain(theirs.keys()).collect();
    let difference = |test: &TestName| {
        let result = |side: &Results| side.get(test).map(|it| it.result);
        let (engine, stock) = (result(ours), result(theirs));
        let counts = match (engine, stock) {
            (Some(one), Some(other)) => one != other,
            (one, other) => !same_end && one.or(other) == Some(TestResult::Failed),
        };
        counts.then(|| Difference { test: test.clone(), engine, stock })
    };
    names.into_iter().filter_map(difference).collect()
}

/// What only one side ran, in words.
fn ran_alone(who: &str, its: &Results, others: &Results) -> Option<String> {
    let alone: Vec<_> = its.keys().filter(|it| !others.contains_key(it)).collect();
    let (first, rest) = alone.split_first()?;
    let more = if rest.is_empty() { String::new() } else { format!(" and {} more", rest.len()) };
    Some(format!("only {who} ran {first}{more}"))
}

/// How a whole run ended.
fn ended(answer: &Answer) -> Option<TestResult> {
    match answer.outcome {
        Outcome::Passed => Some(TestResult::Passed),
        Outcome::Failed => Some(TestResult::Failed),
        Outcome::Unanswered(_) => None,
    }
}

/// What one side says about each name.
type Results = BTreeMap<TestName, Ran>;

/// What is known about the tests with one name.
struct Ran {
    /// Failed, if one of them did.
    result: TestResult,
    /// How many there were.
    times: usize,
}

/// The most that both answers say about where each result comes from.
struct Detail<'a> {
    /// One side does not say in which program its tests live.
    names_alone: bool,
    /// One side knows these programs only as a whole.
    whole: BTreeSet<Option<&'a str>>,
}

impl<'a> Detail<'a> {
    fn shared_by(engine: &'a Answer, stock: &'a Answer) -> Self {
        let tests = || that_ran(engine).chain(that_ran(stock));
        Self {
            names_alone: tests().any(|it| it.program.is_none()),
            whole: tests().filter(|it| it.name.is_none()).map(|it| it.program.as_deref()).collect(),
        }
    }

    /// The name that this test has on both sides.
    fn name(&self, test: &Test) -> TestName {
        // Without programs there is nothing between one test and the whole run.
        if self.names_alone && !self.whole.is_empty() {
            return TestName::EVERYTHING;
        }
        let name = if self.whole.contains(&test.program.as_deref()) { None } else { test.name.clone() };
        TestName { program: if self.names_alone { None } else { test.program.clone() }, name }
    }

    /// Everything that ran.
    fn results(&self, answer: &Answer) -> Results {
        let mut results = Results::new();
        for test in that_ran(answer) {
            let name = self.name(test);
            // How many tests a program has is only known where they have names.
            let one = usize::from(name.name.is_some());
            let ran = results.entry(name).or_insert(Ran { result: test.result, times: 0 });
            ran.times += one;
            if test.result == TestResult::Failed {
                ran.result = TestResult::Failed;
            }
        }
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::examples::says;

    fn compared(engine: &str, stock: &str) -> Comparison {
        compare(&says("fast", engine), &says("stock", stock))
    }

    /// The names of the tests that differ, with `+`, `-` or `.` for each side.
    fn differences(comparison: Comparison) -> Vec<String> {
        let sign = |it| match it {
            Some(TestResult::Passed) => '+',
            Some(TestResult::Failed) => '-',
            _ => '.',
        };
        match comparison {
            Comparison::DifferentBehaviour { tests } => {
                tests.iter().map(|it| format!("{} {}{}", it.test, sign(it.engine), sign(it.stock))).collect()
            }
            other => panic!("expected different behaviour, got {other:?}"),
        }
    }

    fn why(comparison: Comparison) -> String {
        match comparison {
            Comparison::SameConclusion { why } => why,
            other => panic!("expected the same conclusion, got {other:?}"),
        }
    }

    fn reason(comparison: Comparison) -> String {
        match comparison {
            Comparison::NotComparable { reason } => reason,
            other => panic!("expected nothing to compare, got {other:?}"),
        }
    }

    #[test]
    fn a_program_meets_the_tests_in_it() {
        let meet = |one: &str, other: &str| {
            let [one, other] = [one, other].map(|it| TestName::from(&says("fast", &format!("{it}+")).tests[0]));
            (one.meets(&other), other.meets(&one))
        };
        for (one, other) in [("a", "a"), ("lib/a", "lib/a"), ("lib/a", "lib/*"), ("lib/*", "lib/*"), ("*", "*")] {
            assert_eq!(meet(one, other), (true, true), "{one} {other}");
        }
        for (one, other) in [("lib/a", "lib/b"), ("lib/a", "cli/a"), ("lib/*", "cli/a"), ("a", "lib/a"), ("*", "a")] {
            assert_eq!(meet(one, other), (false, false), "{one} {other}: the whole run is not one of its tests");
        }
    }

    #[test]
    fn how_a_test_ended_is_the_worst_that_an_answer_says_of_it() {
        let ended = |test: &str, answer: &str| {
            let name = TestName::from(&says("fast", &format!("{test}+")).tests[0]);
            name.result_in(&says("fast", answer))
        };
        let (passed, failed) = (Some(TestResult::Passed), Some(TestResult::Failed));
        for answer in ["a- a+", "a+ a-", "lib/a- cli/a+", "lib/*-", "*-", "*- *+"] {
            assert_eq!(ended("a", answer), failed, "{answer}");
        }
        assert_eq!(ended("lib/a", "cli/*- lib/*+"), passed, "only its own program is its end");
        assert_eq!(ended("lib/a", "cli/*-"), None);
        assert_eq!(ended("lib/a", "*-"), failed);
        assert_eq!(ended("*", "E0308@lib.rs:3"), None, "nothing ran");
    }

    #[test]
    fn the_same_answer_is_agreement() {
        for both in ["", "a+ b+", "lib/a+ cli/a+", "a+ b-", "lib/*+", "lib/*-", "E0308@lib.rs:3", "a+ b~"] {
            assert_eq!(compared(both, both), Comparison::Agreement, "{both:?}");
        }
    }

    #[test]
    fn accepting_what_stock_refuses_is_too_permissive() {
        for engine in ["a+", "a-", ""] {
            let Comparison::TooPermissive { errors } = compared(engine, "E0502@lib.rs:9") else { panic!("{engine:?}") };
            assert_eq!(errors[0].code.as_deref(), Some("E0502"));
        }
    }

    #[test]
    fn refusing_what_stock_accepts_is_too_strict() {
        for stock in ["a+", "a-"] {
            let Comparison::TooStrict { errors } = compared("E0308@lib.rs:3", stock) else { panic!("{stock:?}") };
            assert_eq!(errors[0].at.as_deref(), Some("lib.rs:3"));
        }
    }

    #[test]
    fn a_test_that_ends_in_two_ways_is_different_behaviour() {
        assert_eq!(differences(compared("a+ b+", "a+ b-")), ["b +-"]);
        assert_eq!(differences(compared("a- b+", "a+ b+")), ["a -+"]);
        assert_eq!(differences(compared("lib/a+ cli/a-", "lib/a- cli/a-")), ["lib: a +-"]);
        assert_eq!(differences(compared("a+ b-", "a- b+")), ["a +-", "b -+"], "also when both fail as a whole");
    }

    #[test]
    fn what_could_not_run_is_never_a_contradiction() {
        assert_eq!(reason(compared("?crashed", "a+")), "the engine did not answer: crashed");
        assert_eq!(reason(compared("a+", "?killed")), "stock Rust did not answer: killed");
        assert_eq!(reason(compared("E0308@lib.rs:3", "?disk-full")), "stock Rust did not answer: disk-full");
    }

    #[test]
    fn errors_are_a_set_of_codes_and_places() {
        let shuffled = compared("E0308@lib.rs:3 E0502@lib.rs:9", "E0502@lib.rs:9 E0308@lib.rs:3 E0308@lib.rs:3");
        assert_eq!(shuffled, Comparison::Agreement);
        assert_eq!(
            compared("E0308@lib.rs:3", "E0308@lib.rs:3 E0502@lib.rs:9"),
            Comparison::Agreement,
            "one stopped earlier"
        );
        let (one, other) = ("E0432@lib.rs:1 E0308@lib.rs:3", "E0502@lib.rs:9 E0308@lib.rs:3");
        assert_eq!(compared(one, other), Comparison::Agreement, "whichever comes first");
    }

    #[test]
    fn refusing_for_other_reasons_confirms_and_proves_nothing() {
        for (engine, stock) in [
            ("E0308@lib.rs:3", "E0502@lib.rs:9"),
            ("E0308@lib.rs:3", "E0308@lib.rs:4"),
            ("E0308@lib.rs:3", "E0502@lib.rs:3"),
            ("@", "@"),
        ] {
            assert_eq!(
                why(compared(engine, stock)),
                "both refuse the program, for different reasons",
                "{engine} {stock}"
            );
        }
    }

    #[test]
    fn a_failure_without_a_reason_is_compared_as_a_whole() {
        assert_eq!(why(compared("!", "E0308@lib.rs:3")), "the engine failed without saying why");
        assert_eq!(why(compared("E0308@lib.rs:3", "!")), "stock Rust failed without saying why");
        assert_eq!(why(compared("a+ !", "a+ !")), "the engine failed without saying why");
        assert_eq!(why(compared("a+ !", "a+ b-")), "only stock Rust ran b");
        assert_eq!(differences(compared("a+ !", "a+")), ["the whole run -+"]);
    }

    #[test]
    fn a_test_that_only_one_side_ran_earns_no_trust() {
        assert_eq!(why(compared("a+", "a+ b+")), "only stock Rust ran b");
        assert_eq!(why(compared("a+ b+ c+ d+", "a+")), "only the engine ran b and 2 more");
        assert_eq!(why(compared("a+ b+", "b+")), "only the engine ran a");
        assert_eq!(why(compared("a-", "a- b-")), "only stock Rust ran b");
        assert_eq!(why(compared("a+ b+", "a+ c+ d+")), "only the engine ran b, only stock Rust ran c and 1 more");
    }

    #[test]
    fn a_test_that_only_one_side_ran_can_explain_the_difference() {
        assert_eq!(differences(compared("a+", "a+ b-")), ["b .-"]);
        assert_eq!(differences(compared("a+ b-", "a+")), ["b -."]);
        assert_eq!(differences(compared("a- b+", "b+")), ["a -."]);
        assert_eq!(differences(compared("a+ b~", "a+ b-")), ["b .-"], "ignored is not run");
    }

    #[test]
    fn ignored_and_absent_are_the_same() {
        assert_eq!(compared("a+ b~", "a+"), Comparison::Agreement);
        assert_eq!(compared("a+", "a+ b~="), Comparison::Agreement, "there is no result that stock Rust could reuse");
        assert_eq!(differences(compared("lib/a+ cli/*~", "lib/a+ cli/b-")), ["cli: b .-"]);
    }

    #[test]
    fn when_one_side_knows_only_the_program_both_are_compared_there() {
        assert_eq!(compared("lib/*+", "lib/a+ lib/b+ lib/c~"), Comparison::Agreement);
        assert_eq!(compared("lib/a+ lib/b-", "lib/*-"), Comparison::Agreement);
        assert_eq!(differences(compared("lib/a+ lib/b+ cli/c+", "lib/*- cli/c+")), ["lib +-"]);
    }

    #[test]
    fn without_programs_tests_are_compared_by_name() {
        assert_eq!(compared("a+ b+", "lib/a+ cli/b+"), Comparison::Agreement);
        assert_eq!(differences(compared("a+ b+", "lib/a+ cli/b-")), ["b +-"]);
    }

    #[test]
    fn tests_with_the_same_name_stand_together() {
        assert_eq!(compared("a+ a-", "a- a+"), Comparison::Agreement);
        assert_eq!(differences(compared("a+ a+", "a- a+")), ["a +-"]);
        assert_eq!(why(compared("a+", "a+ a+")), "a did not run the same number of times");
        assert_eq!(why(compared("a+ b+", "a+ b+ b+")), "b did not run the same number of times");
    }

    #[test]
    fn reused_results_are_claims_and_stock_may_not_reuse() {
        assert_eq!(compared("a= b+", "a+ b+"), Comparison::Agreement);
        assert_eq!(differences(compared("a=", "a-")), ["a +-"]);
        assert_eq!(reason(compared("a+", "a=")), "stock Rust reused the result of a instead of running it");
    }

    #[test]
    fn a_file_that_is_only_missing_for_stock_says_nothing_about_the_program() {
        let mut stock = says("stock", "E0432@lib.rs:1 @lib.rs:2");
        for message in
            ["couldn't read `src/secret.txt`: No such file", "environment variable `TOKEN` not defined at compile time"]
        {
            stock.errors[1].message = message.into();
            let comparison = compare(&says("fast", "a+"), &stock);
            assert_eq!(
                reason(comparison),
                format!("stock Rust did not find something that the engine found: {message}")
            );
        }
        for errors in ["E0583@lib.rs:1", "E0583@lib.rs:1 E0432@lib.rs:2"] {
            let module = compared("a+", errors);
            assert!(reason(module).starts_with("stock Rust did not find something"));
        }
    }

    #[test]
    fn an_engine_without_codes_is_compared_by_place() {
        assert_eq!(compared("@lib.rs:3", "E0308@lib.rs:3"), Comparison::Agreement);
        assert_eq!(compared("E0308@lib.rs:3", "@lib.rs:3"), Comparison::Agreement, "rustc has no code for some errors");
        assert_eq!(compared("E0601@", "E0601@"), Comparison::Agreement, "some errors have no place");
        assert_eq!(why(compared("E0601@", "E0463@")), "both refuse the program, for different reasons");
        assert_eq!(why(compared("E0601@", "E0601@lib.rs:1")), "both refuse the program, for different reasons");
    }

    #[test]
    fn without_programs_and_without_names_only_the_whole_run_can_be_compared() {
        assert_eq!(compared("a+ b+", "lib/*+ cli/c+"), Comparison::Agreement);
        assert_eq!(differences(compared("a+ b+", "lib/*- cli/c+")), ["the whole run +-"]);
        for tests in ["a+ b+", "lib/a+ cli/b+", "lib/*+"] {
            assert_eq!(compared("*+", tests), Comparison::Agreement, "{tests}");
        }
        assert_eq!(differences(compared("*+", "lib/a+ cli/b-")), ["the whole run +-"]);
    }

    #[test]
    fn each_one_can_be_explained() {
        let explained = |engine, stock| compared(engine, stock).explain("ohm").unwrap_or_default();
        assert_eq!(explained("a+", "a+"), "");
        assert_eq!(explained("a+", "a+ b+"), "only stock Rust ran b");
        assert_eq!(explained("a+", "E0502@lib.rs:9"), "ohm accepts a program that stock Rust refuses");
        assert_eq!(explained("E0308@lib.rs:3", "a+"), "ohm refuses a program that stock Rust accepts");
        assert_eq!(explained("lib/a+", "lib/a-"), "lib: a passes with ohm and fails with stock Rust");
        assert_eq!(explained("a+ b+", "a- c-"), "a passes with ohm and fails with stock Rust, and 1 more differ");
        assert_eq!(explained("a+", "?killed"), "stock Rust did not answer: killed");
    }

    #[test]
    fn exit_codes_do_not_count() {
        let with = |engine, code| chispa_engine::Answer { exit_code: code, ..says(engine, "a-") };
        assert_eq!(compare(&with("fast", Some(1)), &with("stock", Some(101))), Comparison::Agreement);
        assert_eq!(compare(&with("fast", None), &with("stock", Some(0))), Comparison::Agreement);
    }
}
