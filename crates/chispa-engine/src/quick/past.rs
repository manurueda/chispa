//! What test programs said before, in this worktree or in any other.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io;
use std::process::{Command, ExitStatus};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use super::examples;
use super::launch::Launch;
use super::memory::Memory;
use crate::cargo::Program;
use crate::{Question, Test, TestResult};

/// Somebody who remembers what test programs said, and everything that it depended on.
///
/// Nobody can be sure of having seen everything, so whoever goes by this has to confirm the answer in another way.
pub trait Past: Send + Sync {
    /// The tests of a program that passed, if it would find everything as it was then.
    fn known(&self, question: &Question, launch: &Launch) -> Option<Vec<Test>>;

    /// What is known of some of its tests if the program is another one now, and they reach nothing in it that has
    /// changed. Nobody asks for this if the program gets any arguments, and nobody has to know it.
    fn partly_known(&self, _: &Question, _: &Launch) -> Option<Partly> {
        None
    }

    /// Whether they are known, for whoever has run it just now while other programs were being built.
    fn holds(&self, question: &Question, launch: &Launch) -> bool;

    /// Whether it has seen what a program looks at. Then it knows better than anybody if some of that has changed.
    fn has_seen(&self, question: &Question, launch: &Launch) -> bool;

    /// Gets a program ready to be watched while it runs. Without that, it runs all the same.
    fn watch<'a>(&'a self, question: &'a Question, launch: &'a Launch, program: &mut Command) -> Option<Keep<'a>>;
}

/// Keeps the tests of a program that was watched. Only for one that has passed. The second is whether they are all that
/// it has. Says whether it would pass again as long as nobody touches anything. One that asks somebody in the network
/// could fail all the same.
pub type Keep<'a> = Box<dyn FnOnce(&[Test], bool) -> bool + 'a>;

/// A program of which only some tests have to run.
#[derive(Debug)]
pub struct Partly {
    /// What the others said the last time.
    pub known: Vec<Test>,
    /// The names of those that have to run.
    pub unknown: Vec<String>,
}

/// How many bytes of names a program gets at most. The system takes some more, but not many more.
const MOST_NAMES: usize = 100_000;

/// What the tests of a program that failed get besides the time that all of it took, because the machine may be busy.
const GRACE: Duration = Duration::from_secs(1);

/// Nobody remembers anything.
impl Past for () {
    fn known(&self, _: &Question, _: &Launch) -> Option<Vec<Test>> {
        None
    }

    fn holds(&self, _: &Question, _: &Launch) -> bool {
        false
    }

    fn has_seen(&self, _: &Question, _: &Launch) -> bool {
        false
    }

    fn watch<'a>(&'a self, _: &'a Question, _: &'a Launch, _: &mut Command) -> Option<Keep<'a>> {
        None
    }
}

/// Runs the test programs of a question, but for those of which we know what they would say.
pub(super) struct Runner {
    pub past: Arc<dyn Past>,
    pub question: Question,
    /// Whether rustdoc can [join the examples](examples) of a library. To find out takes a while, and only who has
    /// examples needs to know.
    pub can_join: LazyLock<bool, Box<dyn FnOnce() -> bool + Send>>,
}

/// What a test program said. Its tests do not have its name yet.
#[derive(Debug)]
pub(super) struct Said {
    pub tests: Vec<Test>,
    pub passed: bool,
    pub status: ExitStatus,
    pub cpu_seconds: f64,
    /// How many milliseconds it ran, if all of it had to.
    pub took: Option<u64>,
    pub how: How,
}

/// How we know what a test program says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum How {
    /// It said it before.
    Known,
    /// It ran while somebody looked at what it did, or with all its [examples] in one program.
    Helped,
    /// The same, and it can say something else the next time, although nothing changes here.
    Restless,
    /// It ran as Cargo runs it.
    Plain,
}

impl Said {
    /// What a program said before, which would say the same now.
    fn known(tests: Vec<Test>) -> Self {
        let status = ExitStatus::default();
        Self { tests, passed: true, status, cpu_seconds: 0.0, took: None, how: How::Known }
    }

    /// How many of its tests are from before.
    pub fn remembered(&self) -> usize {
        self.tests.iter().filter(|it| self.how == How::Known || it.cached).count()
    }

    /// Whether any of it is from before. A program that is known can have no tests.
    pub fn is_remembered(&self) -> bool {
        self.how == How::Known || self.remembered() > 0
    }

    /// The names of the tests that failed. Nothing if there are none, or if one has no name.
    fn failed(&self) -> Option<Vec<String>> {
        let failed = self.tests.iter().filter(|it| it.result == TestResult::Failed);
        failed.map(|it| it.name.clone()).collect::<Option<Vec<_>>>().filter(|it| !it.is_empty())
    }

    /// The same, if the program did not run as Cargo runs it.
    fn helped(self) -> Self {
        let how = if self.how == How::Plain { How::Helped } else { self.how };
        Self { how, ..self }
    }
}

impl Runner {
    /// Gives what a program says, and its lines while it runs. If `is_plain`, it runs, and as Cargo would run it.
    pub fn run(
        &self,
        launch: &Launch,
        is_plain: bool,
        stop: &AtomicBool,
        line: &mut dyn FnMut(&str),
    ) -> io::Result<Said> {
        if is_plain {
            return self.start(launch, &[], None, stop, line);
        }
        let joined = self.joined(launch);
        let launch = joined.as_ref().unwrap_or(launch);
        if !self.question.again
            && let Some(said) = self.remembered(launch, stop, line)?
        {
            return Ok(said);
        }
        let said = self.start(launch, &[], Some(&*self.past), stop, line)?;
        Ok(if joined.is_some() { said.helped() } else { said })
    }

    /// The same, if somebody knows what some of its tests would say, or all of them. Then only the others run.
    fn remembered(&self, launch: &Launch, stop: &AtomicBool, line: &mut dyn FnMut(&str)) -> io::Result<Option<Said>> {
        if let Some(tests) = self.past.known(&self.question, launch) {
            return Ok(Some(Said::known(tests)));
        }
        let Some(Partly { known, unknown }) = self.partly_known(launch) else { return Ok(None) };
        if unknown.is_empty() {
            return Ok(Some(Said::known(known)));
        }
        let said = self.start(launch, &unknown, Some(&*self.past), stop, line)?;
        // Then what we know is about another program.
        if said.passed && !are_called(&said.tests, &unknown) {
            return Ok(None);
        }
        let known = known.into_iter().map(|it| Test { cached: true, ..it });
        let mut tests: Vec<_> = known.chain(said.tests).collect();
        // As the harness has them.
        tests.sort_by(|one, other| one.name.cmp(&other.name));
        Ok(Some(Said { tests, took: None, ..said }.helped()))
    }

    /// What somebody knows of some of its tests, if one can tell the program which are the others.
    fn partly_known(&self, launch: &Launch) -> Option<Partly> {
        let partly = launch.args.is_empty().then(|| self.past.partly_known(&self.question, launch)).flatten()?;
        fit(&partly.unknown).then_some(partly)
    }

    /// Runs only the tests of a program that failed, as Cargo would, and says whether all of them fail again. That
    /// takes less than to run the whole program, and somebody waits for it.
    ///
    /// It says no if nobody can tell the program which ones they are. And with one thread they run in order, so one of
    /// them may need what those before it have done. One that waits for another test of its program would wait for
    /// ever, so they have as long as the whole program took.
    pub fn fail_again(
        &self,
        launch: &Launch,
        said: &Said,
        stop: &AtomicBool,
        line: &mut dyn FnMut(&str),
    ) -> io::Result<bool> {
        // With more than one at the same time, none can count on those before it.
        let is_one = |it: &OsStr| it.to_str().and_then(|it| it.parse().ok()).is_none_or(|it: usize| it == 1);
        let has_order = !launch.args.is_empty() || launch.variable("RUST_TEST_THREADS").is_some_and(is_one);
        let names = said.failed().filter(|it| !has_order && fit(it));
        let (Some(names), Some(took)) = (names, said.took) else { return Ok(false) };
        let patience = Duration::from_millis(took) + GRACE;
        let again = chispa_process::within(patience, stop, |stop| self.start(launch, &names, None, stop, line))?;
        Ok(again.failed().is_some_and(|it| it.len() == names.len()) && are_called(&again.tests, &names))
    }

    /// Runs the tests of a program that have these names, or all of them if there are none, while somebody looks at
    /// what it does.
    fn start(
        &self,
        launch: &Launch,
        names: &[String],
        past: Option<&dyn Past>,
        stop: &AtomicBool,
        line: &mut dyn FnMut(&str),
    ) -> io::Result<Said> {
        let mut command = launch.command();
        if !names.is_empty() {
            command.arg("--exact").args(names);
        }
        let keep = past.and_then(|it| it.watch(&self.question, launch, &mut command));
        let (mut program, begin) = (Program::new(String::new(), launch.is_documentation()), Instant::now());
        let ended = chispa_process::run(command, stop, &mut |it| {
            program.line(it);
            line(it);
        })?;
        let took = u64::try_from(begin.elapsed().as_millis()).ok();
        let passed = ended.status.success();
        let tests = program.close(if passed { TestResult::Passed } else { TestResult::Failed });
        let is_whole = names.is_empty();
        let is_worth_it = passed && (is_whole || are_called(&tests, names));
        let how = match keep.map(|keep| !is_worth_it || keep(&tests, is_whole)) {
            Some(false) => How::Restless,
            Some(true) => How::Helped,
            None => How::Plain,
        };
        Ok(Said { tests, passed, status: ended.status, cpu_seconds: ended.cpu_seconds(), took, how })
    }

    /// Whether what we remember of a program that passed says nothing. Whoever has seen what it looks at knows more
    /// than we do. To find out whether they have takes a while, and those who said how it went the last time have.
    pub fn knows_better(&self, launch: &Launch, memory: &Memory) -> bool {
        self.question.again || memory.is_seen || self.has_seen(launch)
    }

    /// Whether somebody has seen what a program looks at, and so can say if some of that has changed.
    pub fn has_seen(&self, launch: &Launch) -> bool {
        self.past.has_seen(&self.question, self.joined(launch).as_ref().unwrap_or(launch))
    }

    /// Whether a program that has passed while others were being built would find everything as it was, now that they
    /// are there.
    pub fn holds(&self, launch: &Launch) -> bool {
        self.past.holds(&self.question, self.joined(launch).as_ref().unwrap_or(launch))
    }

    /// How documentation starts here, if that is not how Cargo starts it.
    fn joined(&self, launch: &Launch) -> Option<Launch> {
        examples::joined(launch).filter(|_| *self.can_join)
    }
}

/// Whether the system lets a program have that many names.
fn fit(names: &[String]) -> bool {
    names.iter().map(String::len).sum::<usize>() <= MOST_NAMES
}

/// Whether these are the tests with those names, and no others.
fn are_called(tests: &[Test], names: &[String]) -> bool {
    let called: BTreeSet<_> = tests.iter().filter_map(|it| it.name.as_deref()).collect();
    tests.len() == names.len() && names.iter().all(|it| called.contains(it.as_str()))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use chispa_process::write_script;

    use super::testing::{Diary, Half, harness, runner};
    use super::*;

    const DOCUMENTATION: &str = "--crate-name leaf --extern leaf=/libleaf.rlib";

    /// How a program starts that only says with which words.
    fn launch(dir: &Path, args: &str) -> Launch {
        let program = dir.join("rustdoc");
        write_script(&program, "#!/bin/sh\necho \"$*\"\n").unwrap();
        let args = args.split(' ').map(Into::into).collect();
        Launch { program, args, dir: dir.into(), variables: Default::default() }
    }

    #[test]
    fn it_shows_when_it_does_not_run_as_cargo_would_run_it() {
        let dir = tempfile::tempdir().unwrap();
        let run = |past: Arc<dyn Past>, can_join, args: &str, is_plain| {
            let (mut runner, mut lines) = (Arc::into_inner(runner(past)).unwrap(), Vec::new());
            runner.can_join = LazyLock::new(Box::new(move || can_join));
            let line = &mut |it: &str| lines.push(it.to_owned());
            let said = runner.run(&launch(dir.path(), args), is_plain, &AtomicBool::new(false), line);
            (said.unwrap().how, lines.concat() != args)
        };
        let nobody = || Arc::new(()) as Arc<dyn Past>;
        assert_eq!(run(nobody(), true, DOCUMENTATION, false), (How::Helped, true));
        assert_eq!(run(nobody(), false, DOCUMENTATION, false), (How::Plain, false), "this rustdoc cannot");
        assert_eq!(run(nobody(), true, DOCUMENTATION, true), (How::Plain, false), "nobody would believe it");
        assert_eq!(run(nobody(), true, "--exact adds", false), (How::Plain, false));
        assert_eq!(run(Arc::new(Diary::default()), true, "--exact adds", false), (How::Helped, false));
    }

    #[test]
    fn who_has_no_examples_does_not_ask_whether_they_can_be_joined() {
        let dir = tempfile::tempdir().unwrap();
        let mut runner = Arc::into_inner(runner(Arc::new(()))).unwrap();
        runner.can_join = LazyLock::new(Box::new(|| panic!("this takes a while")));
        let launch = launch(dir.path(), "--exact adds");
        assert!(!runner.has_seen(&launch) && !runner.holds(&launch));
        assert!(runner.run(&launch, false, &AtomicBool::new(false), &mut |_| ()).unwrap().passed);
    }

    #[test]
    fn what_was_seen_is_known_by_how_it_really_started() {
        let dir = tempfile::tempdir().unwrap();
        for args in [DOCUMENTATION, "--exact adds"] {
            let (runner, launch) = (runner(Arc::new(Diary::default())), launch(dir.path(), args));
            assert!(!runner.has_seen(&launch) && !runner.holds(&launch));
            assert!(runner.run(&launch, false, &AtomicBool::new(false), &mut |_| ()).unwrap().passed);
            assert!(runner.has_seen(&launch) && runner.holds(&launch), "{args}");
        }
    }

    #[test]
    fn who_said_how_it_went_the_last_time_is_not_asked_whether_they_have_seen_it() {
        let dir = tempfile::tempdir().unwrap();
        let (runner, launch) = (runner(Arc::new(Diary::default())), launch(dir.path(), "--exact adds"));
        let memory = |took| Memory::default().lasting(took);
        // This one has not seen it.
        assert!(!runner.knows_better(&launch, &memory(Some(9))) && runner.knows_better(&launch, &memory(None)));
    }

    /// Runs the tests `a` and `b` for somebody who knows what `b` says, and that these others have to run. Gives what
    /// the program was told each time, what the answer has (`=` was known) and what was there to keep.
    fn run_half(unknown: &[&str], is_plain: bool, change: fn(&mut Runner, &mut Launch)) -> [String; 3] {
        let dir = tempfile::tempdir().unwrap();
        let half = Arc::new(Half::new(unknown));
        let (mut runner, mut launch) = (Arc::into_inner(runner(half.clone())).unwrap(), harness(dir.path()));
        change(&mut runner, &mut launch);
        let said = runner.run(&launch, is_plain, &AtomicBool::new(false), &mut |_| ()).unwrap();
        let show = |it: &Test| format!("{}{}", it.name.as_deref().unwrap_or("?"), if it.cached { "=" } else { "" });
        assert_eq!(said.is_remembered(), said.tests.iter().any(|it| it.cached));
        assert_eq!(said.is_remembered(), said.took.is_none(), "that is only for one that has run whole");
        let told = fs::read_to_string(dir.path().join("told")).unwrap_or_default();
        let said: Vec<_> = said.tests.iter().map(show).collect();
        [told.lines().collect::<Vec<_>>().join("|"), said.join(" "), half.kept.lock().unwrap().join("|")]
    }

    #[test]
    fn only_the_tests_that_nobody_knows_run() {
        assert_eq!(run_half(&["a"], false, |_, _| ()), ["--exact a", "a b=", "a"]);
        assert_eq!(run_half(&["c", "a"], false, |_, _| ()), ["--exact c a", "a b= c", "c a"]);
        assert_eq!(run_half(&[], false, |_, _| ()), ["", "b=", ""], "then there is nothing to run");
    }

    #[test]
    fn all_of_them_run_if_nobody_can_tell_which_ones_have_to() {
        let whole = |kept: &str| ["".to_owned(), "a b".into(), kept.into()];
        assert_eq!(run_half(&["a"], true, |_, _| ()), whole(""), "as Cargo runs it");
        assert_eq!(run_half(&["a"], false, |it, _| it.question.again = true), whole("all: a b"));
        let long = "a".repeat(MOST_NAMES + 1);
        assert_eq!(run_half(&[&long], false, |_, _| ()), whole("all: a b"), "the system would not take it");
        let with_words = run_half(&["a"], false, |_, launch| launch.args = vec!["--exact".into(), "b".into()]);
        assert_eq!(with_words, ["--exact b", "b", "all: b"], "somebody has asked for others");
        let [told, said, kept] = run_half(&["not there"], false, |_, _| ());
        assert_eq!(told, "--exact not there|", "it is not the program that somebody knows");
        assert_eq!([said, kept], ["a b", "all: a b"]);
    }
}

/// For the tests of whoever runs programs.
#[cfg(test)]
pub(super) mod testing {
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::path::Path;
    use std::sync::Mutex;

    use chispa_process::write_script;

    use super::*;
    use crate::Action;

    /// A script that says what a program says that has a test called `a`.
    pub const PASSES: &str = "echo 'running 1 test'; echo 'test a ... ok'; echo; echo 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s'";

    /// Remembers all that it is told, except for a program with a test called `restless`. Programs know that it is
    /// there. If there are no tests, something has changed since it saw what that program looks at.
    #[derive(Default)]
    pub struct Diary(pub Mutex<BTreeMap<Vec<OsString>, Option<Vec<Test>>>>);

    impl Past for Diary {
        fn known(&self, _: &Question, launch: &Launch) -> Option<Vec<Test>> {
            self.0.lock().unwrap().get(&launch.args)?.clone()
        }

        fn holds(&self, question: &Question, launch: &Launch) -> bool {
            self.known(question, launch).is_some()
        }

        fn has_seen(&self, _: &Question, launch: &Launch) -> bool {
            self.0.lock().unwrap().contains_key(&launch.args)
        }

        fn watch<'a>(&'a self, _: &'a Question, launch: &'a Launch, program: &mut Command) -> Option<Keep<'a>> {
            program.env("WATCHED", "1");
            Some(Box::new(|tests, is_whole| {
                let is_steady = tests.iter().all(|it| it.name.as_deref() != Some("restless"));
                let is_kept = is_steady && is_whole;
                self.0.lock().unwrap().extend(is_kept.then(|| (launch.args.clone(), Some(tests.into()))));
                is_steady
            }))
        }
    }

    /// Knows that a test called `b` passes, and nothing of these others.
    pub struct Half {
        unknown: Vec<String>,
        /// What it was given to keep.
        pub kept: Mutex<Vec<String>>,
    }

    impl Half {
        pub fn new(unknown: &[&str]) -> Self {
            Self { unknown: unknown.iter().map(|it| it.to_string()).collect(), kept: Mutex::default() }
        }
    }

    impl Past for Half {
        fn known(&self, _: &Question, _: &Launch) -> Option<Vec<Test>> {
            None
        }

        fn partly_known(&self, _: &Question, _: &Launch) -> Option<Partly> {
            let known = Test { program: None, name: Some("b".into()), result: TestResult::Passed, cached: true };
            Some(Partly { known: vec![known], unknown: self.unknown.clone() })
        }

        fn holds(&self, _: &Question, _: &Launch) -> bool {
            self.unknown.is_empty()
        }

        fn has_seen(&self, _: &Question, _: &Launch) -> bool {
            true
        }

        fn watch<'a>(&'a self, _: &'a Question, _: &'a Launch, _: &mut Command) -> Option<Keep<'a>> {
            Some(Box::new(|tests, is_whole| {
                let names: Vec<_> = tests.iter().filter_map(|it| it.name.as_deref()).collect();
                let all = if is_whole { "all: " } else { "" };
                self.kept.lock().unwrap().push(format!("{all}{}", names.join(" ")));
                true
            }))
        }
    }

    /// A program with the tests `a` and `b` that is told things as others of the standard library are, and writes them
    /// down. It has no test with a space in its name. While there is a file called `broken`, `a` fails and says what is
    /// there. If it does not run them both, the program breaks with a file called `both`, and with one called `waits`
    /// it does not end.
    pub fn harness(dir: &Path) -> Launch {
        let script = r#"#!/bin/sh
echo "$*" >> told
[ $# = 0 ] && set -- --exact a b
shift
case "$*" in 'not there') set -- ;; esac
[ -e both ] && [ $# = 1 ] && { echo it was broken; exit 101; }
[ -e waits ] && [ $# = 1 ] && sleep 60
echo "running $# tests"
failed=0
for it; do
  if [ "$it" = a ] && [ -e broken ]; then failed=1; echo "test a ... FAILED"; else echo "test $it ... ok"; fi
done
echo
[ $failed = 0 ] || printf 'failures:\n\n---- a stdout ----\n%s\n\n\nfailures:\n    a\n\n' "$(cat broken)"
[ $failed = 0 ] && how=ok || how=FAILED
echo "test result: $how. $(($# - failed)) passed; $failed failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s"
: > over
[ $failed = 0 ] || exit 101
"#;
        let program = dir.join("leaf");
        write_script(&program, script).unwrap();
        let variables = [("PATH".into(), "/usr/bin:/bin".into())].into();
        Launch { program, args: Vec::new(), dir: dir.into(), variables }
    }

    /// Runs programs for a question of which nothing matters.
    pub fn runner(past: Arc<dyn Past>) -> Arc<Runner> {
        let question = Question::new("/", Action::Test, [""; 0]);
        Arc::new(Runner { past, question, can_join: LazyLock::new(Box::new(|| true)) })
    }
}
