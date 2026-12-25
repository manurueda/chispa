//! The lines an engine may print.

use std::fmt;

use serde::{Deserialize, Serialize};

/// One line of an engine's output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// Who is answering. Comes first.
    Describe(Description),
    /// The engine cannot tell.
    Unanswered(Unanswered),
    /// The compiler refused the source.
    Error(CompileError),
    /// What happened to one test.
    Test(Test),
    /// The conclusion. Comes last.
    Done(Done),
}

/// Who is answering, in its own words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Description {
    /// Name of the engine.
    pub engine: String,
    /// The version that really ran, which may not be the one we asked for.
    pub version: String,
    /// Whether it refuses programs that break the borrowing rules.
    pub checks_borrows: bool,
    /// Whether it can run tests, or only check.
    pub runs_tests: bool,
    /// Target triples it can build for.
    pub targets: Vec<String>,
}

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unanswered {
    /// In words a person can act on.
    pub reason: String,
    /// Where in the source, if the engine knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

impl fmt::Display for Unanswered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason)?;
        self.at.as_ref().map_or(Ok(()), |at| write!(f, " ({at})"))
    }
}

/// An error that stops the build.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CompileError {
    /// The compiler's own code, such as `E0308`. Some errors have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// File and line, relative to the workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// The first line of the message.
    pub message: String,
}

/// What happened to one test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Test {
    /// The test program it lives in. Two programs may have tests with the same name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// Its full name, as in `parser::tests::empty_input`. Without one, this is about the whole
    /// program: it has a harness of its own, or its tests could not be told apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// How it ended.
    pub result: TestResult,
    /// Whether the engine reused an earlier result instead of running it.
    #[serde(default)]
    pub cached: bool,
}

/// How a test ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestResult {
    /// It ran and passed.
    Passed,
    /// It ran and failed.
    Failed,
    /// It did not run because its author asked for that.
    Ignored,
}

/// The conclusion of an engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Done {
    /// Whether everything that was asked passed.
    pub result: Finish,
    /// How many [`Event::Test`] lines came before this one, so that a lost line is noticed.
    pub tests: usize,
    /// Processor time of everything it started.
    pub cpu_seconds: f64,
    /// What its own command ended with, if that means something to people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// How many things the compiler warned about. Whoever counts none may not have looked.
    #[serde(default)]
    pub warnings: usize,
    /// Why this one took more work than others, for whoever asks: a sentence, without its full stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The two conclusions an engine may reach. Not knowing is [`Event::Unanswered`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Finish {
    /// It builds, and no test failed.
    Passed,
    /// It does not build, or something failed.
    Failed,
}
