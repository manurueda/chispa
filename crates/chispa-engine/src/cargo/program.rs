//! What one test program prints.
//!
//! Test programs describe themselves in text, which is not stable, and stable Rust offers nothing
//! better. So we read as little of it as we can:
//!
//! - `test parser::tests::empty ... ok`
//! - `failures:`, and below it the name of each one that failed
//! - `test result: ok. 1 passed; 0 failed; 0 ignored; …`
//! - `3 tests, 0 benchmarks`, if it only had to list them
//!
//! What tests print can be in the middle of a line, or look like any of these, so the last one checks the others. If
//! the totals are not those of the tests that we read, we keep how many there were and the names of those that failed.
//! Without totals, because the program crashed or has a harness of its own, it counts as one test. And whether it
//! passed is how it ends: Cargo looks at nothing else.

use std::iter;

use crate::{Test, TestResult};

/// How Cargo ends the line about a program that it could not start.
const NEVER_RAN: &str = " (never executed)";

/// One test program, while it runs.
#[derive(Default)]
pub(crate) struct Program {
    name: String,
    /// rustdoc runs its tests in several groups, each with its totals.
    has_groups: bool,
    /// How many tests it has announced. One with its own harness never does.
    announced: Option<usize>,
    /// Whether it is listing them. Later it repeats what they printed, which may look like anything.
    is_listing: bool,
    /// Those that it has listed.
    listed: Vec<Test>,
    /// The last list of those that failed.
    failures: Vec<String>,
    /// All of them, once it has given its totals.
    tests: Option<Vec<Test>>,
    /// Those of the groups before this one.
    before: Vec<Test>,
    /// Somebody has said that it failed. Cargo does when it is over, and what a test prints can look like that.
    pub is_broken: bool,
    /// Why Cargo could not start it, if it says so. Then no test has failed.
    pub never_ran: Option<String>,
}

impl Program {
    pub fn new(name: String, is_documentation: bool) -> Self {
        Self { name, has_groups: is_documentation, ..Self::default() }
    }

    /// One of which we only know that it failed.
    pub fn broken(name: String) -> Self {
        Self { name, is_broken: true, ..Self::default() }
    }

    /// Whether it may be over. Until then, a line that says so is just output.
    pub fn may_have_ended(&self) -> bool {
        self.announced.is_none() || self.is_counted()
    }

    /// Whether it has given its totals.
    pub fn is_counted(&self) -> bool {
        self.tests.is_some()
    }

    /// Whether some test failed, as far as it says.
    pub fn says_that_it_failed(&self) -> bool {
        self.before.iter().chain(self.tests.iter().flatten()).any(|it| it.result == TestResult::Failed)
    }

    /// Takes one line.
    pub fn line(&mut self, line: &str) {
        if self.is_broken && self.announced.is_none() {
            self.start_failed(line);
        }
        let Some(count) = self.announced.filter(|_| self.tests.is_none() || !self.has_groups) else {
            return self.begin(line);
        };
        if self.is_listing {
            let test = listed(line).map(|(name, result)| self.test(Some(name), result));
            self.listed.extend(test);
            self.is_listing = self.listed.len() < count && !matches!(line, "failures:" | "successes:");
        } else if line == "failures:" {
            self.failures.clear();
        } else {
            self.failures.extend(line.strip_prefix("    ").map(str::to_owned));
        }
        // Those of another program, which a test can print, seldom have as many. And ours come later.
        if let Some(totals) = totals(line).filter(|it| it.iter().sum::<usize>() == count) {
            (self.tests, self.is_broken) = (Some(self.counted(totals)), false);
        }
    }

    /// Reads what Cargo says below its complaint: that it could not start the program, and below that the reason.
    fn start_failed(&mut self, line: &str) {
        let Some(cause) = line.strip_prefix("  ") else { return };
        match &mut self.never_ran {
            Some(why) if why.ends_with(NEVER_RAN) => *why = format!("{why}: {cause}"),
            None if cause.starts_with("could not execute process `") && cause.ends_with(NEVER_RAN) => {
                self.never_ran = Some(cause.into());
            }
            _ => {}
        }
    }

    /// Goes on to the next group, if this line announces it.
    fn begin(&mut self, line: &str) {
        if let Some(count) = announced(line) {
            self.before.extend(self.tests.take().into_iter().flatten());
            (self.announced, self.is_listing) = (Some(count), true);
            self.listed.clear();
            self.failures.clear();
        } else if self.announced.is_none() && has_only_listed(line) {
            // It has run none.
            (self.announced, self.tests) = (Some(0), Some(Vec::new()));
        }
    }

    /// The tests of which these are the totals. If they are not those that it has listed, as far as we could read them,
    /// we only know how many there were and which ones failed.
    fn counted(&self, [passed, failed, ignored]: [usize; 3]) -> Vec<Test> {
        let totals = [(TestResult::Failed, failed), (TestResult::Passed, passed), (TestResult::Ignored, ignored)];
        let listed = |result| self.listed.iter().filter(|it| it.result == result).count();
        if totals.into_iter().all(|(result, count)| listed(result) == count) {
            return self.listed.clone();
        }
        let results = totals.into_iter().flat_map(|(result, count)| iter::repeat_n(result, count));
        let name = |at: usize| self.failures.get(at).filter(|_| self.failures.len() == failed).map(|it| &**it);
        results.enumerate().map(|(at, result)| self.test(name(at), result)).collect()
    }

    /// The program has ended like this. If it gave its totals and they say the same, there is nothing to add to its
    /// tests. But one can break when all of them are over, and one with a harness of its own can say anything.
    pub fn close(self, result: TestResult) -> Vec<Test> {
        let (is_counted, says_that_it_failed) = (self.is_counted(), self.says_that_it_failed());
        let (whole, has_failed) = (self.test(None, result), result == TestResult::Failed);
        let mut tests: Vec<_> = self.before.into_iter().chain(self.tests.into_iter().flatten()).collect();
        if says_that_it_failed && !has_failed {
            tests.clear();
        }
        if !is_counted || says_that_it_failed != has_failed {
            tests.push(whole);
        }
        tests
    }

    fn test(&self, name: Option<&str>, result: TestResult) -> Test {
        Test { program: Some(self.name.clone()), name: name.map(Into::into), result, cached: false }
    }
}

/// `running 3 tests`
fn announced(line: &str) -> Option<usize> {
    let count = line.strip_prefix("running ")?;
    count.strip_suffix(" tests").or_else(|| count.strip_suffix(" test"))?.parse().ok()
}

/// `3 tests, 0 benchmarks`
fn has_only_listed(line: &str) -> bool {
    let is_count = |of: &str, what: &str| {
        let count = of.strip_suffix(what).or_else(|| of.strip_suffix(what.trim_end_matches('s')));
        count.is_some_and(|it| it.parse::<usize>().is_ok())
    };
    line.split_once(", ")
        .is_some_and(|(tests, benchmarks)| is_count(tests, " tests") && is_count(benchmarks, " benchmarks"))
}

/// `test parser::tests::empty ... ok`
fn listed(line: &str) -> Option<(&str, TestResult)> {
    let (name, result) = line.strip_prefix("test ")?.split_once(" ... ")?;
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
    // Whatever has more than fit here is no list of tests, and three of them can be added up.
    let mut count = |what| counts.next()?.strip_suffix(what)?.trim_end().parse::<u32>().ok()?.try_into().ok();
    Some([count("passed")?, count("failed")?, count("ignored")?])
}
