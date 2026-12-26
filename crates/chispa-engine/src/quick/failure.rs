//! What to say of a test program that has failed while others are still being built.
//!
//! Whoever is mending a test waits for exactly that, and what is left to build can take much longer. It is not the
//! answer yet: the program may run again without anybody around, and what it has printed comes later, in the order of
//! Cargo.

use std::collections::BTreeMap;

use super::launch::Launch;
use crate::{Test, TestResult};

/// How many tests it names.
const NAMED: usize = 3;

/// Where the tests of a program have panicked, by their names.
#[derive(Default)]
pub(super) struct Panics(BTreeMap<String, String>);

impl Panics {
    /// Takes one line of what the program prints. This one says where a test has panicked, because each test has a
    /// thread with its name:
    ///
    /// `thread 'tests::adds' (51234) panicked at leaf/src/lib.rs:21:9:`
    ///
    /// Nobody promises any of that. Without it there is a name and no place.
    pub fn line(&mut self, line: &str) {
        let panic = line.strip_prefix("thread '").and_then(|it| it.split_once("' "));
        let place = |rest: &str| Some(rest.split_once("panicked at ")?.1.strip_suffix(':')?.to_owned());
        if let Some((name, place)) = panic.and_then(|(name, rest)| Some((name, place(rest)?))) {
            self.0.entry(name.into()).or_insert(place);
        }
    }

    /// Says which tests of this program have failed, and where. If it did not get to say which ones, it is the program.
    pub fn say(&self, launch: &Launch, tests: &[Test]) -> String {
        let program = launch.made().file_name().unwrap_or_default().to_string_lossy();
        let failed: Vec<_> = tests.iter().filter(|it| it.result == TestResult::Failed).collect();
        let name = |it: &&Test| {
            let name = it.name.as_deref().unwrap_or(&program);
            self.0.get(name).map_or_else(|| name.to_owned(), |place| format!("{name} at {place}"))
        };
        let named: Vec<_> = failed.iter().take(NAMED).map(name).collect();
        let more = match failed.len() - named.len() {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        format!("      Failed {}{more}, while the rest is being built", named.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What there is to say of a program that has printed this, given the names of its tests that failed.
    fn say(printed: &str, failed: &[Option<&str>]) -> String {
        let mut panics = Panics::default();
        printed.lines().for_each(|it| panics.line(it));
        let test =
            |name: Option<&str>, result| Test { program: None, name: name.map(Into::into), result, cached: false };
        let passed = [test(Some("fine"), TestResult::Passed)].into_iter();
        let tests: Vec<_> = passed.chain(failed.iter().map(|it| test(*it, TestResult::Failed))).collect();
        let launch = Launch {
            program: "/w/deps/leaf-7f10".into(),
            args: Vec::new(),
            dir: "/".into(),
            variables: Default::default(),
        };
        let said = panics.say(&launch, &tests);
        let said = said.strip_prefix("      Failed ").and_then(|it| it.strip_suffix(", while the rest is being built"));
        said.unwrap().to_owned()
    }

    #[test]
    fn it_says_where_a_test_has_panicked_first() {
        let printed = "thread 'fine' (6) panicked at src/lib.rs:1:1:\n\
            thread 'a::adds' (7) panicked at src/a.rs:21:9:\n\
            assertion `left == right` failed: thread 'a::adds' panicked at nothing\n\
            thread 'a::adds' (7) panicked at src/a.rs:30:9:\n\
            thread 'older' panicked at src/b.rs:3:4:\n\
            thread '<unnamed>' (8) panicked at src/c.rs:1:2:";
        assert_eq!(say(printed, &[Some("a::adds"), Some("older")]), "a::adds at src/a.rs:21:9, older at src/b.rs:3:4");
        assert_eq!(say(printed, &[Some("says no")]), "says no", "it gave back an error");
    }

    #[test]
    fn it_does_not_name_all_of_many() {
        let many = ["a", "b", "c", "d", "e"].map(Some);
        assert_eq!(say("", &many[..3]), "a, b, c");
        assert_eq!(say("", &many), "a, b, c and 2 more");
    }

    #[test]
    fn one_that_crashes_does_not_say_which_test_it_was() {
        assert_eq!(say("thread 'deep' (7) has overflowed its stack", &[None]), "leaf-7f10");
    }
}
