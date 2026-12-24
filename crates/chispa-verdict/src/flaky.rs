//! Remembers the tests of a project that change their mind on the same source.
//!
//! A difference in one of them is no evidence against an engine. [`judge`](crate::trial::judge) finds them and uses
//! what is kept here. A test leaves the list when it has not been caught for a month, because somebody may have fixed
//! it. If nobody did, it will be caught again.

use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::compare::TestName;
use crate::journal;
use crate::time::Time;

/// How long one change of mind is remembered.
const MEMORY: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The unstable tests of one project, in a file of their own.
#[derive(Debug, Clone)]
pub struct Flaky {
    file: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Flip {
    at: Time,
    test: TestName,
}

impl Flaky {
    /// The file of this project. It does not have to exist.
    pub fn open(file: impl Into<PathBuf>) -> Self {
        Self { file: file.into() }
    }

    /// These have just changed their mind.
    pub fn remember(&self, tests: &[TestName], now: Time) -> io::Result<()> {
        tests.iter().try_for_each(|test| journal::append(&self.file, &Flip { at: now, test: test.clone() }))
    }

    /// Those that did so lately.
    pub fn known(&self, now: Time) -> io::Result<BTreeSet<TestName>> {
        let flips = journal::read::<Flip>(&self.file)?;
        Ok(flips.into_iter().filter(|it| now.since(it.at) <= MEMORY).map(|it| it.test).collect())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::examples::{at, says};

    #[test]
    fn a_test_is_unstable_until_it_behaves_for_a_month() {
        let dir = tempfile::tempdir().unwrap();
        let flaky = Flaky::open(dir.path().join("project"));
        assert_eq!(flaky.known(at(0)).unwrap(), BTreeSet::new());
        let tests: Vec<TestName> = says("fast", "lib/a+ b+").tests.iter().map(Into::into).collect();
        let day = |number: u64| at(number * 24 * 60 * 60);
        flaky.remember(&tests, day(0)).unwrap();
        flaky.remember(&tests[1..], day(20)).unwrap();
        assert_eq!(flaky.known(day(30)).unwrap(), tests.iter().cloned().collect());
        assert_eq!(flaky.known(day(31)).unwrap(), tests[1..].iter().cloned().collect());
        assert_eq!(flaky.known(day(51)).unwrap(), BTreeSet::new());
    }

    #[test]
    fn those_that_an_older_version_caught_are_still_known() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("project");
        fs::write(&file, r#"{"at":1000,"test":{"program":"lib","name":"a"}}"#).unwrap();
        let known = [TestName { program: Some("lib".into()), name: Some("a".into()) }];
        assert_eq!(Flaky::open(file).known(at(1)).unwrap(), known.into());
    }
}
