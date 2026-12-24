//! What test programs said before, in this worktree or in any other.

use std::io;
use std::process::{Command, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use super::examples;
use super::launch::Launch;
use crate::cargo::Program;
use crate::{Question, Test, TestResult};

/// Somebody who remembers what test programs said, and everything that it depended on.
///
/// Nobody can be sure of having seen everything, so whoever goes by this has to confirm the answer in another way.
pub trait Past: Send + Sync {
    /// The tests of a program that passed, if it would find everything as it was then.
    fn known(&self, question: &Question, launch: &Launch) -> Option<Vec<Test>>;

    /// Whether they are known, for whoever has run it just now while other programs were being built.
    fn holds(&self, question: &Question, launch: &Launch) -> bool;

    /// Whether it has seen what a program looks at. Then it knows better than anybody if some of that has changed.
    fn has_seen(&self, question: &Question, launch: &Launch) -> bool;

    /// Gets a program ready to be watched while it runs. Without that, it runs all the same.
    fn watch<'a>(&'a self, question: &'a Question, launch: &'a Launch, program: &mut Command) -> Option<Keep<'a>>;
}

/// Keeps the tests of a program that was watched. Only for one that has passed. Says whether it would pass again as long
/// as nobody touches anything. One that asks somebody in the network could fail all the same.
pub type Keep<'a> = Box<dyn FnOnce(&[Test]) -> bool + 'a>;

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
    /// Whether rustdoc can [join the examples](examples) of a library.
    pub can_join: bool,
}

/// What a test program said. Its tests do not have its name yet.
#[derive(Debug)]
pub(super) struct Said {
    pub tests: Vec<Test>,
    pub passed: bool,
    pub status: ExitStatus,
    pub cpu_seconds: f64,
    /// How many milliseconds it ran, if it had to.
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

impl Runner {
    /// Gives what a program says, and its lines while it runs. If `is_plain`, it runs, and as Cargo would run it.
    pub fn run(
        &self,
        launch: &Launch,
        is_plain: bool,
        stop: &AtomicBool,
        line: &mut dyn FnMut(&str),
    ) -> io::Result<Said> {
        let (past, question) = (&self.past, &self.question);
        let joined = if is_plain { None } else { self.joined(launch) };
        let launch = joined.as_ref().unwrap_or(launch);
        if let Some(tests) = (!is_plain && !question.again).then(|| past.known(question, launch)).flatten() {
            let status = ExitStatus::default();
            return Ok(Said { tests, passed: true, status, cpu_seconds: 0.0, took: None, how: How::Known });
        }
        let mut command = launch.command();
        let keep = (!is_plain).then(|| past.watch(question, launch, &mut command)).flatten();
        let (mut program, begin) = (Program::new(String::new(), launch.is_documentation()), Instant::now());
        let ended = chispa_process::run(command, stop, &mut |it| {
            program.line(it);
            line(it);
        })?;
        let took = u64::try_from(begin.elapsed().as_millis()).ok();
        let passed = ended.status.success();
        let tests = program.close(if passed { TestResult::Passed } else { TestResult::Failed });
        let is_steady = |keep: Keep| !passed || keep(&tests);
        let how = match keep.map(is_steady) {
            Some(false) => How::Restless,
            None if joined.is_none() => How::Plain,
            _ => How::Helped,
        };
        Ok(Said { tests, passed, status: ended.status, cpu_seconds: ended.cpu_seconds(), took, how })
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
        self.can_join.then(|| examples::joined(launch)).flatten()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::testing::{Diary, runner};
    use super::*;

    const DOCUMENTATION: &str = "--crate-name leaf --extern leaf=/libleaf.rlib";

    /// How a program starts that only says with which words.
    fn launch(dir: &Path, args: &str) -> Launch {
        let program = dir.join("rustdoc");
        fs::write(&program, "#!/bin/sh\necho \"$*\"\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let args = args.split(' ').map(Into::into).collect();
        Launch { program, args, dir: dir.into(), variables: Default::default() }
    }

    #[test]
    fn it_shows_when_it_does_not_run_as_cargo_would_run_it() {
        let dir = tempfile::tempdir().unwrap();
        let run = |past: Arc<dyn Past>, can_join, args: &str, is_plain| {
            let (mut runner, mut lines) = (Arc::into_inner(runner(past)).unwrap(), Vec::new());
            runner.can_join = can_join;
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
    fn what_was_seen_is_known_by_how_it_really_started() {
        let dir = tempfile::tempdir().unwrap();
        for args in [DOCUMENTATION, "--exact adds"] {
            let (runner, launch) = (runner(Arc::new(Diary::default())), launch(dir.path(), args));
            assert!(!runner.has_seen(&launch) && !runner.holds(&launch));
            assert!(runner.run(&launch, false, &AtomicBool::new(false), &mut |_| ()).unwrap().passed);
            assert!(runner.has_seen(&launch) && runner.holds(&launch), "{args}");
        }
    }
}

/// For the tests of whoever runs programs.
#[cfg(test)]
pub(super) mod testing {
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::sync::Mutex;

    use super::*;
    use crate::Action;

    /// A script that says what a program says that has a test called `a`.
    pub const PASSES: &str = "echo 'running 1 test'; echo 'test a ... ok'; echo; echo 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s'";

    /// Remembers all that it is told, except for a program with a test called `restless`. Programs know that it is there.
    /// If there are no tests, something has changed since it saw what that program looks at.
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
            Some(Box::new(|tests| {
                let is_steady = tests.iter().all(|it| it.name.as_deref() != Some("restless"));
                self.0.lock().unwrap().extend(is_steady.then(|| (launch.args.clone(), Some(tests.into()))));
                is_steady
            }))
        }
    }

    /// Runs programs for a question of which nothing matters.
    pub fn runner(past: Arc<dyn Past>) -> Arc<Runner> {
        let question = Question {
            root: "/".into(),
            dir: "/".into(),
            action: Action::Test,
            args: Vec::new(),
            target_dir: None,
            again: false,
            doubtful: Vec::new(),
            color: false,
            rustc_wrapper: None,
            temporary: None,
            variables: Vec::new(),
            around: None,
        };
        Arc::new(Runner { past, question, can_join: true })
    }
}
