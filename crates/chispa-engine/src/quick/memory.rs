//! What is remembered about a test program from the last time that it ran.
//!
//! It is kept next to the program, so it goes away with it and there is nothing to clean.

use std::io;
use std::path::Path;

use blake3::Hash;
use serde::{Deserialize, Serialize};

use super::launch::Launch;
use super::notes;
use crate::{Test, TestResult};

/// One that failed next to others runs without them this many times. Then it gets another chance, because it may have
/// been the machine, which was busy that day.
const ALONE: u8 = 20;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Memory {
    /// If it passed, the name of everything that it depended on, which starts with that of the program, and its tests.
    pub passed: Option<(String, Vec<Test>)>,
    /// If it failed with nobody around, the names of those of its tests that did.
    #[serde(default)]
    failed: Vec<Option<String>>,
    /// Which program that was, if somebody knows.
    #[serde(default)]
    failed_as: Option<String>,
    /// How many times more it runs without others.
    alone: u8,
    /// How long it ran the last time that it did, in milliseconds.
    #[serde(default)]
    pub took: u64,
    /// Somebody else knows that nothing of this can be believed.
    #[serde(skip)]
    is_doubtful: bool,
}

impl Memory {
    /// What a file says. Nothing, if it is not there or cannot be read.
    pub fn read(file: &Path) -> Self {
        notes::read(file).unwrap_or_default()
    }

    /// Leaves nothing that would keep it from running.
    pub fn doubt(&mut self) {
        (self.passed, self.is_doubtful) = (None, true);
    }

    /// Whether it has to run without others, because they disturb it.
    pub fn is_alone(&self) -> bool {
        self.alone > 0
    }

    /// Whether it passed when the program had this name. A file that it reads may have changed since.
    pub fn has_passed_as(&self, own: Hash) -> bool {
        self.passed.as_ref().is_some_and(|it| it.0.starts_with(own.to_hex().as_str()))
    }

    /// Whether it runs as Cargo would run it and nobody looks at what it does. That is for those that nobody would believe
    /// later, and for those that did not pass the last time: whoever is working on one wants to know soon if it does now.
    /// But for documentation that is the slow way ([`examples`](super::examples)).
    pub fn is_plain(&self, launch: &Launch) -> bool {
        self.is_doubtful || self.is_alone() || !(self.failed.is_empty() || launch.is_documentation())
    }

    /// Whether these are tests that failed the last time too, with nobody around, and this is still the same program.
    /// Then others have nothing to do with it. Once somebody has mended a test, it can fail only because of the others.
    pub fn explains(&self, tests: &[Test], own: Option<Hash>) -> bool {
        self.failed_as == own.map(|it| it.to_string()) && failed(tests).all(|it| self.failed.contains(&it.name))
    }

    /// What to remember once it has run again. `key` is everything that it depends on, if we know, and `is_alone` whether
    /// others disturb it as far as we know now.
    pub fn after(&self, key: Option<String>, tests: &[Test], has_passed: bool, is_alone: bool) -> Self {
        let left = self.alone.checked_sub(1).unwrap_or(ALONE);
        Self {
            passed: key.filter(|_| has_passed).map(|key| (key, tests.into())),
            failed: failed(tests).map(|it| it.name.clone()).collect(),
            failed_as: None,
            alone: if is_alone { left } else { 0 },
            took: self.took,
            is_doubtful: false,
        }
    }

    /// The same, of a program with this name.
    pub fn of(self, own: Option<Hash>) -> Self {
        Self { failed_as: own.filter(|_| !self.failed.is_empty()).map(|it| it.to_string()), ..self }
    }

    /// The same, after running for so many milliseconds. If it did not have to, what it took before is still right.
    pub fn lasting(self, took: Option<u64>) -> Self {
        Self { took: took.unwrap_or(self.took), ..self }
    }

    pub fn write(&self, file: &Path) -> io::Result<()> {
        notes::write(file, self)
    }
}

fn failed(tests: &[Test]) -> impl Iterator<Item = &Test> {
    tests.iter().filter(|it| it.result == TestResult::Failed)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn test(name: &str, result: TestResult) -> Test {
        Test { program: None, name: Some(name.into()), result, cached: false }
    }

    fn launch(args: &[&str]) -> Launch {
        let args = args.iter().map(Into::into).collect();
        Launch { program: "/bin/leaf".into(), args, dir: "/".into(), variables: Default::default() }
    }

    fn is_plain(memory: &Memory) -> bool {
        memory.is_plain(&launch(&[]))
    }

    #[test]
    fn it_remembers_and_what_it_cannot_read_it_forgets() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("leaf-7f10.chispa");
        assert_eq!(Memory::read(&file), Memory::default());
        let passed = Some(("key".into(), vec![test("a", TestResult::Passed)]));
        let failed_as = Some("leaf".into());
        let memory = Memory { passed, failed: vec![None], failed_as, alone: 3, took: 9, is_doubtful: false };
        memory.write(&file).unwrap();
        assert_eq!(Memory::read(&file), memory);
        fs::write(&file, "{\"passed\": [").unwrap();
        assert_eq!(Memory::read(&file), Memory::default());
    }

    #[test]
    fn nothing_is_left_of_what_somebody_doubts() {
        let mut memory = Memory::default().after(Some("key".into()), &[test("a", TestResult::Passed)], true, false);
        assert!(memory.passed.is_some() && !is_plain(&memory));
        memory.doubt();
        assert!(memory.passed.is_none() && is_plain(&memory) && !memory.is_alone());
    }

    #[test]
    fn it_knows_how_long_it_ran_although_it_did_not_have_to_run_again() {
        let memory = Memory::default().after(None, &[], true, false).lasting(Some(9));
        assert_eq!(memory.after(None, &[], true, false).lasting(None).took, 9);
    }

    #[test]
    fn who_was_disturbed_once_gets_another_chance() {
        let mut memory = Memory::default().after(None, &[], true, false);
        assert!(!memory.is_alone());
        for time in 0..=ALONE {
            memory = memory.after(None, &[], true, true);
            assert_eq!((memory.is_alone(), is_plain(&memory)), (time < ALONE, time < ALONE), "after {time} times more");
        }
        assert!(memory.after(None, &[], true, true).is_alone(), "the others disturb it again");
        assert!(!memory.after(None, &[], true, false).is_alone());
    }

    #[test]
    fn what_failed_is_no_surprise_the_next_time() {
        let tests = [test("adds", TestResult::Failed), test("fits", TestResult::Passed)];
        let memory = Memory::default().after(Some("key".into()), &tests, false, false);
        assert!(memory.passed.is_none() && is_plain(&memory) && !memory.is_alone());
        assert!(memory.explains(&tests[..1], None));
        assert!(!memory.explains(&[test("adds", TestResult::Failed), test("fits", TestResult::Failed)], None));
        let memory = memory.after(Some("key".into()), &tests[1..], true, false);
        assert_eq!(memory.passed, Some(("key".into(), tests[1..].into())));
        assert!(!is_plain(&memory) && !memory.explains(&tests, None));
    }

    #[test]
    fn another_program_can_fail_for_another_reason() {
        let [then, now] = ["then", "now"].map(|it| Some(blake3::hash(it.as_bytes())));
        let tests = [test("adds", TestResult::Failed)];
        let memory = Memory::default().after(None, &tests, false, false).of(then);
        assert_eq!([then, now, None].map(|it| memory.explains(&tests, it)), [true, false, false]);
    }

    #[test]
    fn documentation_that_failed_does_not_run_in_the_slow_way() {
        let documentation = launch(&["--crate-name", "leaf", "--extern", "leaf=/libleaf.rlib"]);
        let failed = |is_alone| Memory::default().after(None, &[test("a", TestResult::Failed)], false, is_alone);
        assert!(!failed(false).is_plain(&documentation) && is_plain(&failed(false)));
        assert!(failed(true).is_plain(&documentation), "it is not like the others");
        let mut memory = Memory::default();
        memory.doubt();
        assert!(memory.is_plain(&documentation), "nobody believes it");
    }
}
