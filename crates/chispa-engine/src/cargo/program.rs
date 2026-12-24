//! What one test program prints.
//!
//! Test programs describe themselves in text, which is not stable, and stable Rust offers nothing
//! better. So we read as little of it as we can:
//!
//! - `test parser::tests::empty ... ok`
//! - `test result: ok. 1 passed; 0 failed; 0 ignored; …`
//!
//! The second checks the first. If the totals do not match the tests we read, because a program wrote
//! in the middle of a line or crashed, we keep only whether the program as a whole passed.

use crate::{Test, TestResult};

/// One test program, while it runs.
pub(crate) struct Program {
    name: String,
    phase: Phase,
    tests: Vec<Test>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// It has said nothing we recognise. One with its own harness never will.
    Silent,
    /// It announced this many tests and is listing them.
    Listing(usize),
    /// It is repeating what tests printed, which may look like anything.
    Details,
    /// It gave totals, but not those of the tests we read.
    Disagreed,
    /// It gave the totals we expected.
    Reported,
}

impl Program {
    pub fn new(name: String) -> Self {
        Self { name, phase: Phase::Silent, tests: Vec::new() }
    }

    /// Whether another program may start now. Until then, a line that says so is just output.
    pub fn may_have_ended(&self) -> bool {
        matches!(self.phase, Phase::Silent | Phase::Disagreed | Phase::Reported)
    }

    /// Takes one line. Gives all the tests of a group at once, when the totals confirm them.
    pub fn line(&mut self, line: &str) -> Vec<Test> {
        match self.phase {
            // rustdoc runs its tests in several groups, each with its totals.
            Phase::Silent | Phase::Reported => {
                if let Some(announced) = announced(line) {
                    self.phase = Phase::Listing(announced);
                }
                return Vec::new();
            }
            Phase::Listing(announced) => {
                self.tests.extend(listed(line).map(|(name, result)| Test {
                    program: Some(self.name.clone()),
                    name: Some(name.into()),
                    result,
                    cached: false,
                }));
                if self.tests.len() == announced || matches!(line, "failures:" | "successes:") {
                    self.phase = Phase::Details;
                }
            }
            Phase::Details | Phase::Disagreed => {}
        }
        let Some(totals) = totals(line) else { return Vec::new() };
        let count = |result| self.tests.iter().filter(|it| it.result == result).count();
        if totals == [count(TestResult::Passed), count(TestResult::Failed), count(TestResult::Ignored)] {
            self.phase = Phase::Reported;
            return std::mem::take(&mut self.tests);
        }
        self.phase = Phase::Disagreed;
        Vec::new()
    }

    /// The program has ended. If it gave its totals, there is nothing to add.
    pub fn close(self, result: TestResult) -> Option<Test> {
        (self.phase != Phase::Reported).then_some(Test { program: Some(self.name), name: None, result, cached: false })
    }
}

/// `running 3 tests`
fn announced(line: &str) -> Option<usize> {
    let count = line.strip_prefix("running ")?;
    count.strip_suffix(" tests").or_else(|| count.strip_suffix(" test"))?.parse().ok()
}

/// `test parser::tests::empty ... ok`
fn listed(line: &str) -> Option<(&str, TestResult)> {
    let (name, result) = line.strip_prefix("test ")?.rsplit_once(" ... ")?;
    let result = match result {
        "ok" => TestResult::Passed,
        "FAILED" => TestResult::Failed,
        "ignored" => TestResult::Ignored,
        _ if result.starts_with("ignored, ") => TestResult::Ignored,
        _ => return None,
    };
    Some((name.strip_suffix(" - should panic").unwrap_or(name), result))
}

/// `test result: ok. 1 passed; 0 failed; 2 ignored; …`, as `[1, 0, 2]`
fn totals(line: &str) -> Option<[usize; 3]> {
    let (_, counts) = line.strip_prefix("test result: ")?.split_once(". ")?;
    let mut counts = counts.split("; ");
    let mut count = |what| counts.next()?.strip_suffix(what)?.trim_end().parse().ok();
    Some([count("passed")?, count("failed")?, count("ignored")?])
}
