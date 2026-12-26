//! Whether a build did the same as a clean one.
//!
//! A cache that answers with something old is fast, and that is why speed is worth nothing until
//! somebody has checked.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::measure;
use crate::scenario::Correct;
use crate::workspace::Workspace;

/// Which source a build had: that of the commit, or that of an edit with its number.
pub type State = Option<(usize, u64)>;

/// What can be seen of a build from outside.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    builds: bool,
    exit: Option<i32>,
    said: String,
}

/// Knows what a clean build answers for each state of the source.
#[derive(Debug)]
pub struct Judge<'a> {
    correct: &'a Correct,
    patience: Duration,
    answers: HashMap<State, Answer>,
}

impl<'a> Judge<'a> {
    /// Knows nothing yet.
    pub fn new(correct: &'a Correct, patience: Duration) -> Self {
        Self { correct, patience, answers: HashMap::new() }
    }

    /// Whether it has learnt what a clean build of that state answers.
    pub fn knows(&self, state: State) -> bool {
        self.answers.contains_key(&state)
    }

    /// Learns it, in a workspace that has the source of that state and where nothing has been built.
    pub fn learn(&mut self, state: State, clean: &Workspace, stop: &AtomicBool) -> Result<(), String> {
        let build = measure::measure(clean.command(&self.correct.clean, &BTreeMap::new()), self.patience, stop)?;
        let answer = self.ask(build.succeeded(), clean, stop)?;
        if answer != self.ask(build.succeeded(), clean, stop)? {
            return Err("`answer` said two different things about one program, so it cannot tell what is right".into());
        }
        self.answers.insert(state, answer);
        Ok(())
    }

    /// Whether what was built in a workspace does the same as a clean build of that state. `builds` says
    /// whether that build went well.
    pub fn is_right(&self, state: State, builds: bool, at: &Workspace, stop: &AtomicBool) -> Result<bool, String> {
        let clean = self.answers.get(&state).ok_or("nobody has built that state cleanly")?;
        Ok(*clean == self.ask(builds, at, stop)?)
    }

    fn ask(&self, builds: bool, at: &Workspace, stop: &AtomicBool) -> Result<Answer, String> {
        let cost = measure::ask(at.command(&self.correct.answer, &BTreeMap::new()), self.patience, stop)?;
        Ok(Answer { builds, exit: cost.exit, said: cost.said })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::testing::words;

    fn workspace(source: &str) -> (TempDir, Workspace) {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("code"), source).unwrap();
        let at = Workspace { source: directory.path().into(), store: "/x".into(), here: "/x".into() };
        (directory, at)
    }

    fn judged(clean_source: &str, built: bool, built_source: &str) -> bool {
        // It builds unless the source says "broken", and the program says what the source says.
        let clean = words(&["sh", "-c", "mkdir target; ! grep -q broken code && cp code target/program"]);
        let correct = Correct { clean, answer: words(&["cat", "{target}/program"]) };
        let mut judge = Judge::new(&correct, Duration::from_secs(60));
        let (stop, (_kept, clean)) = (AtomicBool::new(false), workspace(clean_source));
        judge.learn(Some((0, 7)), &clean, &stop).unwrap();
        let (_also_kept, at) = workspace("whatever");
        if built {
            fs::create_dir(at.target()).unwrap();
            fs::write(at.target().join("program"), built_source).unwrap();
        }
        judge.is_right(Some((0, 7)), built, &at, &stop).unwrap()
    }

    #[test]
    fn the_same_answer_is_right_and_an_old_one_is_not() {
        assert!(judged("new", true, "new"));
        assert!(!judged("new", true, "old"));
    }

    #[test]
    fn failing_is_right_when_a_clean_build_fails_too() {
        assert!(judged("broken", false, ""));
        assert!(!judged("broken", true, "old"), "it says that it built what does not build");
        assert!(!judged("new", false, ""));
    }

    #[test]
    fn each_state_has_its_own_answer() {
        let correct = Correct { clean: words(&["true"]), answer: words(&["cat", "code"]) };
        let mut judge = Judge::new(&correct, Duration::from_secs(60));
        let stop = AtomicBool::new(false);
        let (_kept, one) = workspace("one");
        let (_also_kept, two) = workspace("two");
        judge.learn(None, &one, &stop).unwrap();
        judge.learn(Some((0, 1)), &two, &stop).unwrap();
        assert!(judge.knows(None) && judge.knows(Some((0, 1))) && !judge.knows(Some((0, 2))));
        assert!(judge.is_right(None, true, &one, &stop).unwrap());
        assert!(!judge.is_right(Some((0, 1)), true, &one, &stop).unwrap());
        assert!(judge.is_right(Some((0, 2)), true, &one, &stop).is_err(), "nobody knows");
    }

    #[test]
    fn an_answer_that_changes_by_itself_cannot_judge() {
        for changes in ["echo x >> code; cat code", "test -e asked || { touch asked; echo once; }; cat code"] {
            let correct = Correct { clean: words(&["true"]), answer: words(&["sh", "-c", changes]) };
            let mut judge = Judge::new(&correct, Duration::from_secs(60));
            let (_kept, at) = workspace("x\n");
            let error = judge.learn(None, &at, &AtomicBool::new(false)).unwrap_err();
            assert!(error.contains("`answer`"), "{error}");
            assert!(!judge.knows(None));
        }
    }

    /// If it were asked again, what is only wrong now and then would pass.
    #[test]
    fn whoever_is_wrong_the_first_time_is_wrong() {
        let correct = Correct { clean: words(&["true"]), answer: words(&["sh", "-c", "cat code; echo new > code"]) };
        let mut judge = Judge::new(&correct, Duration::from_secs(60));
        let stop = AtomicBool::new(false);
        let ((_kept, new), (_also_kept, old)) = (workspace("new\n"), workspace("old\n"));
        judge.learn(None, &new, &stop).unwrap();
        assert!(!judge.is_right(None, true, &old, &stop).unwrap());
        assert!(judge.is_right(None, true, &old, &stop).unwrap(), "now it has the new one");
    }
}
