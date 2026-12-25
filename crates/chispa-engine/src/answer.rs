//! From lines to an answer.

use crate::{CompileError, Description, Done, Event, Finish, Test, TestResult};

/// What an engine concluded about one version of the source.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// Who answered. Nobody, if it broke before saying so.
    pub engine: Option<Description>,
    /// The conclusion.
    pub outcome: Outcome,
    /// Every test it mentioned.
    pub tests: Vec<Test>,
    /// Every error that stopped the build.
    pub errors: Vec<CompileError>,
    /// Processor time it spent, if it lived to say so.
    pub cpu_seconds: f64,
    /// What stock Cargo would end with, if it knows.
    pub exit_code: Option<i32>,
    /// How many things the compiler warned about, as far as it says.
    pub warnings: usize,
    /// Why this one took more work than others, in a sentence without its full stop.
    pub note: Option<String>,
}

/// The conclusion of an [`Answer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It builds, and no test failed.
    Passed,
    /// It does not build, or something failed.
    Failed,
    /// We do not know, and this is why.
    Unanswered(String),
}

/// Reads everything an engine printed. Never fails: what makes no sense is an answer we do not have.
pub fn read<L: AsRef<str>>(lines: impl IntoIterator<Item = L>) -> Answer {
    Answer::from_events(lines.into_iter().map(|line| {
        let line = line.as_ref();
        serde_json::from_str(line).map_err(|_| format!("we do not understand what the engine said: {line}"))
    }))
}

impl Answer {
    /// Adds up what an engine said. An `Err` is something it said that has no meaning for us.
    pub fn from_events(events: impl IntoIterator<Item = Result<Event, String>>) -> Self {
        let (mut engine, mut done) = (None, None::<Done>);
        let (mut tests, mut errors) = (Vec::new(), Vec::new());
        let mut doubt = None::<String>;
        for event in events {
            if done.is_some() {
                doubt.get_or_insert_with(|| "the engine kept talking after its conclusion".into());
                break;
            }
            match event {
                Ok(Event::Describe(it)) => engine = Some(it),
                Ok(Event::Error(it)) => errors.push(it),
                Ok(Event::Test(it)) => tests.push(it),
                Ok(Event::Done(it)) => done = Some(it),
                Ok(Event::Unanswered(it)) => {
                    doubt.get_or_insert_with(|| it.to_string());
                }
                Err(nonsense) => {
                    doubt.get_or_insert(nonsense);
                }
            }
        }
        let outcome = match (doubt, &done) {
            (Some(reason), _) => Outcome::Unanswered(reason),
            (None, None) => Outcome::Unanswered("the engine stopped before finishing".into()),
            (None, Some(_)) if engine.is_none() => Outcome::Unanswered("the engine did not say who it is".into()),
            (None, Some(done)) => conclude(done, &tests, &errors),
        };
        let (cpu_seconds, exit_code) = done.as_ref().map_or((0.0, None), |it| (it.cpu_seconds, it.exit_code));
        let (warnings, note) = done.map_or((0, None), |it| (it.warnings, it.note));
        Self { engine, outcome, tests, errors, cpu_seconds, exit_code, warnings, note }
    }
}

/// Believes a conclusion only if it agrees with everything said before it.
fn conclude(done: &Done, tests: &[Test], errors: &[CompileError]) -> Outcome {
    if done.tests != tests.len() {
        return Outcome::Unanswered(format!("the engine counted {} tests but reported {}", done.tests, tests.len()));
    }
    let broken = !errors.is_empty() || tests.iter().any(|it| it.result == TestResult::Failed);
    match done.result {
        Finish::Failed => Outcome::Failed,
        Finish::Passed if broken => {
            Outcome::Unanswered("the engine contradicts itself: passed, with something failing".into())
        }
        Finish::Passed => Outcome::Passed,
    }
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    const DESCRIBE: &str = r#"{"describe": {"engine": "example", "version": "1.2.0", "checks_borrows": true, "runs_tests": true, "targets": ["aarch64-apple-darwin"]}}"#;
    const PASSED: &str = r#"{"test": {"name": "parser::tests::empty_input", "result": "passed", "cached": false}}"#;
    const FAILED: &str = r#"{"test": {"program": "leaf", "name": "adds", "result": "failed"}}"#;
    const ERROR: &str = r#"{"error": {"code": "E0308", "at": "src/lib.rs:3", "message": "mismatched types"}}"#;
    const CANNOT: &str =
        r#"{"unanswered": {"reason": "inline assembly with sym operands", "at": "crates/simd/src/lib.rs:40"}}"#;

    fn done(result: &str, tests: usize) -> String {
        format!(r#"{{"done": {{"result": "{result}", "tests": {tests}, "cpu_seconds": 0.5}}}}"#)
    }

    fn outcome(lines: &[&str]) -> Outcome {
        read(lines).outcome
    }

    fn doubt(lines: &[&str]) -> String {
        match outcome(lines) {
            Outcome::Unanswered(reason) => reason,
            other => panic!("expected no answer, got {other:?}"),
        }
    }

    #[test]
    fn a_complete_answer_is_believed() {
        let answer = read([DESCRIBE, PASSED, &done("passed", 1)]);
        assert_eq!(answer.outcome, Outcome::Passed);
        assert_eq!(answer.engine.unwrap().version, "1.2.0");
        assert_eq!(answer.tests[0].name.as_deref(), Some("parser::tests::empty_input"));
        assert_eq!(answer.cpu_seconds, 0.5);
    }

    #[test]
    fn a_failing_test_and_a_refused_program_are_failures() {
        assert_eq!(outcome(&[DESCRIBE, FAILED, &done("failed", 1)]), Outcome::Failed);
        let refused = read([DESCRIBE, ERROR, &done("failed", 0)]);
        assert_eq!(refused.outcome, Outcome::Failed);
        assert_eq!(refused.errors[0].code.as_deref(), Some("E0308"));
    }

    #[test]
    fn cannot_tell_wins_over_passed() {
        let reason = doubt(&[DESCRIBE, CANNOT, PASSED, &done("passed", 1)]);
        assert_eq!(reason, "inline assembly with sym operands (crates/simd/src/lib.rs:40)");
    }

    #[test]
    fn an_engine_that_dies_has_not_answered() {
        assert!(doubt(&[]).contains("stopped before finishing"));
        assert!(doubt(&[DESCRIBE, PASSED]).contains("stopped before finishing"));
    }

    #[test]
    fn an_answer_from_nobody_is_not_an_answer() {
        assert!(doubt(&[PASSED, &done("passed", 1)]).contains("did not say who it is"));
    }

    #[test]
    fn a_lost_line_is_noticed() {
        assert!(doubt(&[DESCRIBE, PASSED, &done("passed", 2)]).contains("2 tests but reported 1"));
    }

    #[test]
    fn passed_with_something_failing_makes_no_sense() {
        assert!(doubt(&[DESCRIBE, FAILED, &done("passed", 1)]).contains("contradicts itself"));
        assert!(doubt(&[DESCRIBE, PASSED, FAILED, &done("passed", 2)]).contains("contradicts itself"));
        assert!(doubt(&[DESCRIBE, ERROR, &done("passed", 0)]).contains("contradicts itself"));
    }

    #[test]
    fn what_we_do_not_understand_is_never_ignored() {
        for line in ["warning: something", r#"{"partial": {"tests": 3}}"#, ""] {
            assert!(doubt(&[DESCRIBE, line, &done("passed", 0)]).contains("do not understand"), "{line:?}");
        }
    }

    #[test]
    fn a_damaged_answer_is_believed_only_if_it_makes_sense() {
        let passed = [DESCRIBE, PASSED, &done("passed", 1)].join("\n");
        assert_eq!(read(passed.lines()).outcome, Outcome::Passed);
        let failed = [DESCRIBE, PASSED, FAILED, ERROR, CANNOT, &done("failed", 2)].join("\n");
        read_damaged(&[passed, failed], |text| {
            let answer = read(String::from_utf8_lossy(text).lines());
            if answer.outcome == Outcome::Passed {
                let failed = answer.tests.iter().filter(|it| it.result == TestResult::Failed).count();
                assert_eq!((answer.engine.is_some(), answer.errors.len(), failed), (true, 0, 0));
            }
        });
    }

    #[test]
    fn nothing_may_follow_the_conclusion() {
        assert!(doubt(&[DESCRIBE, &done("passed", 0), PASSED]).contains("after its conclusion"));
    }
}
