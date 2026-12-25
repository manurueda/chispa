//! What is remembered about a test program from the last time that it ran.
//!
//! It is kept in a folder next to the program or to its folder, with one file for each thing that the tests were told.
//! Only the newest ones stay, and `cargo clean` takes them too, so there is nothing to clean.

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
    failed: Vec<Option<String>>,
    /// The name of everything that it depended on then, if somebody knows.
    failed_as: Option<String>,
    /// How many times more it runs without others.
    alone: u8,
    /// How long it ran the last time that it did, in milliseconds.
    pub took: u64,
    /// Whether it did not have to run the last time, because somebody who has seen what it looks at said how it would
    /// go.
    pub is_seen: bool,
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

    /// Whether what it said was wrong before, so that nothing less than running all of it is enough.
    pub fn is_doubtful(&self) -> bool {
        self.is_doubtful
    }

    /// Whether it passed when the program had this name. A file that it reads may have changed since.
    pub fn has_passed_as(&self, own: Hash) -> bool {
        self.passed.as_ref().is_some_and(|it| it.0.starts_with(own.to_hex().as_str()))
    }

    /// Whether some of its tests failed the last time.
    pub fn has_failed(&self) -> bool {
        !self.failed.is_empty()
    }

    /// Whether it runs as Cargo would run it and nobody looks at what it does. That is for those that nobody would
    /// believe later, and for those that did not pass the last time: whoever is working on one wants to know soon if it
    /// does now. But for documentation that is the slow way ([`examples`](super::examples)).
    pub fn is_plain(&self, launch: &Launch) -> bool {
        self.is_doubtful || self.is_alone() || (self.has_failed() && !launch.is_documentation())
    }

    /// Whether these are tests that failed the last time too, with nobody around, and `key`, the name of everything
    /// that the program depends on, is still the same. Then others have nothing to do with it. Once somebody has mended
    /// a test, or a file that it reads, it can fail only because of the others.
    pub fn explains(&self, tests: &[Test], launch: &Launch, key: Option<&str>) -> bool {
        // To be sure of an example that fails we compile them all one by one, and that is too long for each edit.
        let is_same = launch.is_documentation() || (key.is_some() && key == self.failed_as.as_deref());
        !self.is_doubtful && is_same && failed(tests).all(|it| self.failed.contains(&it.name))
    }

    /// What to remember once it has run again. `key` is everything that it depends on, if we know, and `is_alone`
    /// whether others disturb it as far as we know now.
    pub fn after(&self, key: Option<String>, tests: &[Test], has_passed: bool, is_alone: bool) -> Self {
        let left = self.alone.checked_sub(1).unwrap_or(ALONE);
        let (passed, failed_as) = if has_passed { (key, None) } else { (None, key) };
        Self {
            passed: passed.map(|key| (key, tests.into())),
            failed: failed(tests).map(|it| it.name.clone()).collect(),
            failed_as,
            alone: if is_alone { left } else { 0 },
            took: self.took,
            is_seen: self.is_seen,
            is_doubtful: false,
        }
    }

    /// The same, after running for so many milliseconds. If it did not have to, what it took before is still right.
    pub fn lasting(self, took: Option<u64>) -> Self {
        Self { is_seen: took.is_none(), took: took.unwrap_or(self.took), ..self }
    }

    pub fn write(&self, file: &Path) -> io::Result<()> {
        notes::write_among(file, self)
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

    fn explains(memory: &Memory, tests: &[Test]) -> bool {
        memory.explains(tests, &launch(&[]), Some("key"))
    }

    #[test]
    fn it_remembers_and_what_it_cannot_read_it_forgets() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("leaf-7f10.chispa");
        assert_eq!(Memory::read(&file), Memory::default());
        let passed = Some(("key".into(), vec![test("a", TestResult::Passed)]));
        let (failed, failed_as) = (vec![None], Some("leaf".into()));
        let memory = Memory { passed, failed, failed_as, alone: 3, took: 9, is_seen: true, is_doubtful: false };
        memory.write(&file).unwrap();
        assert_eq!(Memory::read(&file), memory);
        fs::write(&file, "{\"passed\": [").unwrap();
        assert_eq!(Memory::read(&file), Memory::default());
    }

    /// Whoever is mending something asks for another test each time.
    #[test]
    fn of_all_that_somebody_has_asked_only_the_last_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("leaf.memory.chispa");
        let file = |number: u64| folder.join(format!("{number:016x}"));
        let last = notes::MOST as u64 + 8;
        (0..=last).for_each(|it| Memory::default().lasting(Some(it)).write(&file(it)).unwrap());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), notes::MOST);
        assert_eq!([file(0), file(last)].map(|it| Memory::read(&it).took), [0, last]);
    }

    #[test]
    fn nothing_is_left_of_what_somebody_doubts() {
        let mut memory = Memory::default().after(Some("key".into()), &[test("a", TestResult::Passed)], true, false);
        assert!(memory.passed.is_some() && !is_plain(&memory));
        memory.doubt();
        assert!(memory.passed.is_none() && is_plain(&memory) && !memory.is_alone());
        let tests = [test("a", TestResult::Failed)];
        let mut memory = Memory::default().after(Some("key".into()), &tests, false, false);
        assert!(explains(&memory, &tests));
        memory.doubt();
        assert!(!explains(&memory, &tests), "it may have been wrong the last time too");
    }

    #[test]
    fn it_knows_how_long_it_ran_although_it_did_not_have_to_run_again() {
        let memory = Memory::default().after(None, &[], true, false).lasting(Some(9));
        let again = memory.after(None, &[], true, false).lasting(None);
        assert_eq!((again.took, memory.is_seen, again.is_seen), (9, false, true), "somebody else knew how it would go");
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
        assert!(explains(&memory, &tests[..1]));
        assert!(!explains(&memory, &[test("adds", TestResult::Failed), test("fits", TestResult::Failed)]));
        let memory = memory.after(Some("key".into()), &tests[1..], true, false);
        assert_eq!(memory.passed, Some(("key".into(), tests[1..].into())));
        assert!(!is_plain(&memory) && !explains(&memory, &tests));
    }

    #[test]
    fn with_anything_else_it_can_fail_for_another_reason() {
        let (tests, usual) = ([test("adds", TestResult::Failed)], launch(&[]));
        let [known, unknown] =
            [Some("then"), None].map(|it| Memory::default().after(it.map(Into::into), &tests, false, false));
        let explains =
            |memory: &Memory| [Some("then"), Some("now"), None].map(|it| memory.explains(&tests, &usual, it));
        assert_eq!([explains(&known), explains(&unknown)], [[true, false, false], [false; 3]]);
        let documentation = launch(&["--crate-name", "leaf", "--extern", "leaf=/libleaf.rlib"]);
        assert!(known.explains(&tests, &documentation, Some("now")), "to be sure of that takes too long");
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
