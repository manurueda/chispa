//! Runs test programs at the same time, and tells what they print as if they had run one by one.

use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use blake3::Hash;

use super::early::Started;
use super::launch::Launch;
use super::memory::Memory;
use super::past::{How, Runner, Said};

/// Something to run.
pub(super) struct Job {
    /// What the answer calls it.
    pub name: String,
    /// What people read before its output.
    pub title: String,
    pub launch: Launch,
    /// The name of the program with all that it is given, if it matters whether it is the one of the last time.
    pub own: Option<Hash>,
    /// How it went the last time.
    pub memory: Memory,
    /// If it has started already.
    pub started: Mutex<Option<Started>>,
}

impl Job {
    /// Runs it, or goes on with it if it has started. Says too whether anybody else was running at the time.
    fn run(
        &self,
        runner: &Runner,
        is_plain: bool,
        stop: &AtomicBool,
        line: &mut dyn FnMut(&str),
    ) -> (io::Result<Said>, bool) {
        let is_plain = is_plain || self.memory.is_plain(&self.launch);
        let started = self.started.lock().unwrap_or_else(PoisonError::into_inner).take();
        let said = started.and_then(|it| it.follow(runner, is_plain, stop, line));
        said.map_or_else(|| (runner.run(&self.launch, is_plain, stop, line), false), |said| (said, true))
    }
}

/// How a job ended.
#[derive(Debug)]
pub(super) struct Ran {
    pub said: Said,
    /// It failed with others around, or while somebody looked at it, and passed without that.
    pub alone: bool,
}

/// How a job ended this time, and why that may be our fault.
struct Try {
    said: Said,
    disturbed: Option<&'static str>,
}

/// How jobs are run.
pub(super) struct Queue<'a> {
    pub runner: &'a Runner,
    /// How many at the same time.
    pub slots: usize,
    /// Whether to go on after one that fails.
    pub keep_going: bool,
    pub stop: &'a AtomicBool,
}

impl Queue<'_> {
    /// Runs them all, and gives how each one ended.
    ///
    /// It stops at the first that fails, first in the order they were given, unless told to keep going. Then the ones
    /// after it have no result, as if they had not run. One that fails while others are running, or while somebody
    /// looks at what it does, gets a second chance without that. But not if the same program failed the last time, in
    /// the same tests.
    pub fn run(&self, jobs: &[&Job], say: &mut dyn FnMut(&str)) -> io::Result<Vec<Option<Ran>>> {
        let mut ran: Vec<Option<Ran>> = jobs.iter().map(|_| None).collect();
        let mut need_to_be_alone: Vec<usize> = (0..jobs.len()).filter(|it| jobs[*it].memory.is_alone()).collect();
        // The first that failed for good. What comes after it does not count.
        let mut end = jobs.len();
        loop {
            let is_open = |it: &usize| ran[*it].is_none() && *it < end;
            let together: Vec<usize> =
                (0..jobs.len()).filter(is_open).filter(|it| !need_to_be_alone.contains(it)).collect();
            let (batch, is_alone) = match need_to_be_alone.iter().copied().find(is_open) {
                // One that has just failed goes first: it is what a person wants to know. The others can wait.
                Some(one) if jobs[one].memory.is_alone() && !together.is_empty() => (together, false),
                Some(one) => (vec![one], true),
                None if together.is_empty() => break,
                None => (together, false),
            };
            for (index, Try { said, disturbed }) in self.run_together(jobs, &batch, is_alone, say)? {
                let Job { name, memory, own, .. } = jobs[index];
                if let (false, Some(why)) = (said.passed || memory.explains(&said.tests, *own), disturbed) {
                    say(&format!("       Again {name}, alone: {why} may have disturbed it"));
                    need_to_be_alone.push(index);
                    continue;
                }
                if !said.passed && !self.keep_going {
                    end = end.min(index);
                }
                // One that fails in any case has to be with the others the next time, and not wait for them.
                ran[index] = Some(Ran { alone: is_alone && (said.passed || memory.is_alone()), said });
            }
            if self.stop.load(Ordering::Relaxed) {
                break;
            }
        }
        ran.iter_mut().skip(end.saturating_add(1)).for_each(|it| *it = None);
        Ok(ran)
    }

    /// Runs some of the jobs at the same time, and as Cargo would if `are_plain`. Those that did not get to their end are
    /// not in the result.
    fn run_together(
        &self,
        jobs: &[&Job],
        batch: &[usize],
        are_plain: bool,
        say: &mut dyn FnMut(&str),
    ) -> io::Result<BTreeMap<usize, Try>> {
        let pending = Mutex::new((0..batch.len()).collect());
        let stops: Vec<AtomicBool> = batch.iter().map(|_| AtomicBool::new(false)).collect();
        let (send, news) = mpsc::channel();
        let titles = batch.iter().map(|it| Some(jobs[*it].title.as_str())).collect();
        let mut teller = Teller { titles, ..Teller::default() };
        let mut ran = BTreeMap::new();
        thread::scope(|scope| {
            for slot in 0..self.slots.clamp(1, batch.len()) {
                let (send, pending, stops) = (send.clone(), &pending, &stops);
                scope.spawn(move || {
                    while let Some(at) = next(pending, |at| jobs[batch[at]].memory.took, slot % 2 == 1) {
                        if stops[at].load(Ordering::Relaxed) {
                            continue;
                        }
                        let line = &mut |line: &str| _ = send.send((at, News::Line(line.into())));
                        let (said, was_early) = jobs[batch[at]].run(self.runner, are_plain, &stops[at], line);
                        // Whoever listens is gone only if it has failed, and then nobody cares.
                        _ = send.send((at, News::Ended(said, was_early || batch.len() > 1)));
                    }
                });
            }
            drop(send);
            let stop_from = |first: usize| stops[first..].iter().for_each(|it| it.store(true, Ordering::Relaxed));
            loop {
                if self.stop.load(Ordering::Relaxed) {
                    stop_from(0);
                }
                match news.recv_timeout(Duration::from_millis(20)) {
                    Err(RecvTimeoutError::Disconnected) => return Ok(ran),
                    Err(RecvTimeoutError::Timeout) => {}
                    Ok((at, News::Line(line))) => teller.line(at, line, say),
                    Ok((at, News::Ended(said, in_company))) => {
                        let mut said = said.inspect_err(|_| stop_from(0))?;
                        if stops[at].load(Ordering::Relaxed) {
                            continue;
                        }
                        if !said.passed && !self.keep_going {
                            stop_from(at + 1);
                        }
                        let name = &jobs[batch[at]].name;
                        said.tests.iter_mut().for_each(|it| it.program = Some(name.clone()));
                        teller.end(at, said.how != How::Known, said.passed || self.keep_going, say);
                        let disturbed = match said.how {
                            _ if in_company => Some("others"),
                            How::Helped => Some("we"),
                            How::Known | How::Restless | How::Plain => None,
                        };
                        ran.insert(batch[at], Try { said, disturbed });
                    }
                }
            }
        })
    }
}

/// Which of the pending ones starts now. Half of those who ask are `for_long`, and take the one that `took` longest the
/// last time: if it started after the others, everybody would wait for it alone. The rest go in order, because people
/// want to know the first one that fails, and it should not have to wait for the long ones.
fn next(pending: &Mutex<Vec<usize>>, took: impl Fn(usize) -> u64, for_long: bool) -> Option<usize> {
    let mut pending = pending.lock().unwrap_or_else(PoisonError::into_inner);
    // Of two alike the first, which is the last one here.
    let longest = pending.iter().enumerate().rev().max_by_key(|it| took(*it.1))?.0;
    Some(pending.remove(if for_long { longest } else { 0 }))
}

enum News {
    Line(String),
    Ended(io::Result<Said>, bool),
}

/// Tells what several programs print as if they had run in order: the first that has not ended speaks
/// as it goes, and what the others say waits.
#[derive(Default)]
struct Teller<'a> {
    /// What to say before each one, if it has anything to say.
    titles: Vec<Option<&'a str>>,
    /// Whose turn it is, and whether its title has been said.
    now: usize,
    started: bool,
    waiting: BTreeMap<usize, Vec<String>>,
    /// Those that ended, and whether the next one may speak.
    ended: BTreeMap<usize, bool>,
}

impl Teller<'_> {
    fn line(&mut self, at: usize, line: String, say: &mut dyn FnMut(&str)) {
        self.waiting.entry(at).or_default().push(line);
        self.tell(say);
    }

    fn end(&mut self, at: usize, has_run: bool, go_on: bool, say: &mut dyn FnMut(&str)) {
        self.titles[at].take_if(|_| !has_run);
        self.ended.insert(at, go_on);
        self.tell(say);
    }

    fn tell(&mut self, say: &mut dyn FnMut(&str)) {
        while let Some(title) = self.titles.get(self.now) {
            let lines = self.waiting.remove(&self.now).unwrap_or_default();
            let ended = self.ended.get(&self.now);
            if !self.started && (ended.is_some() || !lines.is_empty()) {
                title.iter().for_each(|it| say(it));
                self.started = true;
            }
            lines.iter().for_each(|it| say(it));
            match ended {
                Some(true) => (self.now, self.started) = (self.now + 1, false),
                Some(false) => self.now = self.titles.len(),
                None => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Instant;

    use super::super::early::testing::about;
    use super::super::early::{Early, remember};
    use super::super::keys::testing::keys;
    use super::super::past::Past;
    use super::super::past::testing::{Diary, PASSES, runner};
    use super::*;
    use crate::cargo::Built;
    use crate::{Test, TestResult};

    /// Jobs named `0`, `1`…, each one a script that runs in `dir`.
    fn jobs(dir: &Path, scripts: &[&str]) -> Vec<Job> {
        let job = |(index, script): (usize, &&str)| Job {
            name: index.to_string(),
            title: format!("Running {index}"),
            launch: Launch {
                program: "/bin/sh".into(),
                args: vec!["-c".into(), script.into()],
                dir: dir.into(),
                variables: [("PATH".into(), "/usr/bin:/bin".into())].into(),
            },
            own: None,
            memory: Memory::default(),
            started: Mutex::default(),
        };
        scripts.iter().enumerate().map(job).collect()
    }

    /// What there is to remember of a program with a harness of its own.
    fn went(result: TestResult, is_alone: bool) -> Memory {
        let test = Test { program: None, name: None, result, cached: false };
        Memory::default().after(None, &[test], result == TestResult::Passed, is_alone)
    }

    /// `+` passed, `-` failed, `=` was known, `.` no result.
    fn show(ran: &[Option<Ran>]) -> String {
        let sign = |it: &Ran| match it.said.how {
            How::Known => '=',
            _ if it.said.passed => '+',
            _ => '-',
        };
        ran.iter().map(|it| it.as_ref().map_or('.', sign)).collect()
    }

    fn run_all(jobs: &[Job], keep_going: bool) -> (Vec<Option<Ran>>, Vec<String>) {
        run_after(Arc::new(()), jobs, keep_going)
    }

    fn run_after(past: Arc<dyn Past>, jobs: &[Job], keep_going: bool) -> (Vec<Option<Ran>>, Vec<String>) {
        let mut said = Vec::new();
        let (jobs, runner, stop): (Vec<_>, _, _) = (jobs.iter().collect(), runner(past), AtomicBool::new(false));
        let queue = Queue { runner: &runner, slots: 4, keep_going, stop: &stop };
        let ran = queue.run(&jobs, &mut |line| said.push(line.to_owned())).unwrap();
        (ran, said)
    }

    #[test]
    fn half_of_them_take_the_longest_first() {
        let took = [1, 0, 3, 3, 2];
        let pending = Mutex::new((0..took.len()).collect());
        let next = |for_long| next(&pending, |at| took[at], for_long);
        let order = [true, false, true, false, false, true].map(next);
        assert_eq!(order, [Some(2), Some(0), Some(3), Some(1), Some(4), None]);
    }

    #[test]
    fn the_longest_one_does_not_start_after_all_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let waits = "for i in $(seq 500); do [ -e last ] && exit; sleep 0.01; done; exit 1";
        let mut jobs = jobs(dir.path(), &[waits, waits, waits, waits, "touch last"]);
        jobs[4].memory = Memory::default().lasting(Some(7));
        let (ran, said) = run_all(&jobs, false);
        assert_eq!(show(&ran), "+++++");
        assert!(!said.iter().any(|it| it.contains("alone")), "{said:?}");
    }

    #[test]
    fn they_run_at_the_same_time_and_are_told_in_order() {
        let dir = tempfile::tempdir().unwrap();
        // Each one waits for the other, so one by one they would never end.
        let first = "touch 0; while [ ! -e 1 ]; do sleep 0.01; done; sleep 0.1; echo first";
        let second = "touch 1; while [ ! -e 0 ]; do sleep 0.01; done; echo second";
        let (ran, said) = run_all(&jobs(dir.path(), &[first, second, PASSES]), false);
        assert_eq!(show(&ran), "+++");
        assert_eq!(said[..5], ["Running 0", "first", "Running 1", "second", "Running 2"]);
        let tests = &ran[2].as_ref().unwrap().said.tests;
        assert_eq!((tests[0].program.as_deref(), tests[0].name.as_deref()), (Some("2"), Some("a")));
        assert_eq!(ran[0].as_ref().unwrap().said.tests[0].name, None, "it did not say which tests it has");
    }

    #[test]
    fn nothing_after_a_failure_counts() {
        let dir = tempfile::tempdir().unwrap();
        let slow = "sleep 0.3; echo slow";
        let (ran, said) = run_all(&jobs(dir.path(), &[slow, "echo no; exit 3", "sleep 300", "true"]), false);
        assert_eq!(show(&ran), "+-..", "the one before it does count");
        assert_eq!(ran[1].as_ref().unwrap().said.status.code(), Some(3));
        assert!(said.contains(&"slow".into()) && !said.contains(&"Running 2".into()), "{said:?}");
        let (ran, _) = run_all(&jobs(dir.path(), &["true", "exit 1", "true", "exit 1", "true"]), true);
        assert_eq!(show(&ran), "+-+-+", "unless told to go on");
    }

    #[test]
    fn one_that_fails_in_company_is_tried_alone() {
        let dir = tempfile::tempdir().unwrap();
        let wants_to_be_alone = "[ ! -e busy ] || { echo busy; exit 1; }; echo fine";
        let company = "touch busy; sleep 0.3; rm busy";
        let late = format!("while [ ! -e busy ]; do sleep 0.01; done; {wants_to_be_alone}");
        let again = format!("[ -e tried ] || {{ touch tried; {late}; }}; {wants_to_be_alone}");
        let (ran, said) = run_all(&jobs(dir.path(), &[company, &again, "true"]), false);
        assert_eq!(show(&ran), "+++", "{said:?}");
        let alone: Vec<_> = ran.iter().map(|it| it.as_ref().unwrap().alone).collect();
        assert_eq!(alone, [false, true, false]);
        assert!(said.iter().any(|it| it.contains("alone: others")), "{said:?}");
    }

    #[test]
    fn one_that_is_known_to_need_it_runs_alone() {
        let dir = tempfile::tempdir().unwrap();
        let company = "touch busy; sleep 0.1; rm -f busy";
        for (script, expected) in [("[ ! -e busy ] || exit 1", "+++"), ("exit 1", "+-+")] {
            let mut jobs = jobs(dir.path(), &[company, script, company]);
            jobs[1].memory = went(TestResult::Passed, true);
            let (ran, said) = run_all(&jobs, true);
            assert_eq!(show(&ran), expected);
            assert!(ran[1].as_ref().unwrap().alone, "and it is remembered");
            assert!(!said.iter().any(|it| it.contains("alone")), "the first time was enough: {said:?}");
        }
    }

    fn built(files: &[PathBuf]) -> Built<'_> {
        Built { files, is_new: true, is_program: false, is_from_outside: false }
    }

    /// As when Cargo asks for the same.
    fn take(early: &mut Early, launch: &Launch) -> Option<Started> {
        early.take(keys().own(launch).unwrap().finalize())
    }

    #[test]
    fn one_that_fails_after_starting_early_is_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        // The compiler was running then, and it is not now.
        let mut jobs = jobs(dir.path(), &["[ -e built ] || { touch here; exit 1; }"]);
        let (mut early, file) = (Early::new(1, &runner(Arc::new(()))), dir.path().join("program"));
        jobs[0].launch = about(&file, jobs[0].launch.clone());
        remember(&file, &jobs[0].launch, &keys());
        early.built(&built(&[file]), |_| Memory::default());
        while !dir.path().join("here").exists() {
            thread::sleep(Duration::from_millis(5));
        }
        jobs[0].started = Mutex::new(take(&mut early, &jobs[0].launch));
        std::fs::write(dir.path().join("built"), "").unwrap();
        let (ran, said) = run_all(&jobs, false);
        assert_eq!(show(&ran), "+", "{said:?}");
    }

    #[test]
    fn one_that_failed_the_last_time_is_believed_at_once() {
        let dir = tempfile::tempdir().unwrap();
        for (name, before, runs, will_be_alone) in [
            ("first", Memory::default(), 2, false),
            ("again", went(TestResult::Failed, false), 1, false),
            ("edited", went(TestResult::Failed, false).of(Some(blake3::hash(b"another program"))), 2, false),
            ("disturbed", went(TestResult::Failed, true), 1, true),
        ] {
            let mut jobs = jobs(dir.path(), &["true", &format!("echo x >> {name}; exit 1"), "true"]);
            jobs[1].memory = before;
            let (ran, said) = run_all(&jobs, true);
            assert_eq!(show(&ran), "+-+", "{name}: {said:?}");
            assert_eq!(std::fs::read_to_string(dir.path().join(name)).unwrap().lines().count(), runs, "{name}");
            assert_eq!(ran[1].as_ref().unwrap().alone, will_be_alone, "{name}: nobody but itself is to blame");
        }
    }

    #[test]
    fn what_is_known_is_not_run_nor_announced() {
        let dir = tempfile::tempdir().unwrap();
        let diary = Arc::new(Diary::default());
        let past = || Arc::clone(&diary) as Arc<dyn Past>;
        let jobs = || jobs(dir.path(), &[&format!("echo x >> runs; {PASSES}"), "exit 1"]);
        let (ran, first) = run_after(past(), &jobs(), true);
        assert_eq!(show(&ran), "+-");
        assert_eq!(diary.0.lock().unwrap().len(), 1, "only what has passed is kept");
        let (ran, second) = run_after(past(), &jobs(), true);
        assert_eq!(show(&ran), "=-");
        assert_eq!(std::fs::read_to_string(dir.path().join("runs")).unwrap(), "x\n");
        let known = ran[0].as_ref().unwrap();
        assert_eq!(known.said.took, None, "it did not have to run");
        assert_eq!(known.said.tests[0].program.as_deref(), Some("0"));
        assert_eq!(known.said.tests[0].name.as_deref(), Some("a"));
        assert!(first.contains(&"Running 0".into()) && !second.contains(&"Running 0".into()), "{second:?}");
        assert!(second.contains(&"Running 1".into()), "{second:?}");
    }

    /// As one that asks somebody in the network.
    #[test]
    fn it_shows_that_a_program_can_say_something_else_although_nothing_changes() {
        let dir = tempfile::tempdir().unwrap();
        let restless = PASSES.replace("test a", "test restless");
        let (ran, _) = run_after(Arc::new(Diary::default()), &jobs(dir.path(), &[PASSES, &restless, "exit 1"]), true);
        let how: Vec<_> = ran.iter().map(|it| it.as_ref().unwrap().said.how).collect();
        assert_eq!(how, [How::Helped, How::Restless, How::Plain], "{ran:?}");
    }

    #[test]
    fn what_nobody_believes_runs_although_it_was_known_early() {
        let dir = tempfile::tempdir().unwrap();
        let (diary, file) = (Arc::new(Diary::default()), dir.path().join("program"));
        for (is_doubtful, expected) in [(false, "="), (true, "+")] {
            let mut jobs = jobs(dir.path(), &["true"]);
            jobs[0].launch = about(&file, jobs[0].launch.clone());
            let (ran, _) = run_after(diary.clone(), &jobs, false);
            assert!(ran[0].is_some());
            let mut early = Early::new(1, &runner(diary.clone()));
            remember(&file, &jobs[0].launch, &keys());
            early.built(&built(std::slice::from_ref(&file)), |_| Memory::default());
            thread::sleep(Duration::from_millis(100));
            let job = &mut jobs[0];
            job.started = Mutex::new(take(&mut early, &job.launch));
            assert!(job.started.lock().unwrap().is_some());
            if is_doubtful {
                job.memory.doubt();
            }
            assert_eq!(show(&run_after(diary.clone(), &jobs, false).0), expected);
        }
    }

    #[test]
    fn one_that_cannot_be_watched_gets_a_chance_without_it() {
        let dir = tempfile::tempdir().unwrap();
        let diary = Arc::new(Diary::default());
        let (ran, said) = run_after(diary.clone(), &jobs(dir.path(), &["[ -z \"$WATCHED\" ]"]), false);
        assert_eq!(show(&ran), "+");
        assert!(ran[0].as_ref().unwrap().alone && diary.0.lock().unwrap().is_empty());
        assert!(said.iter().any(|it| it.contains("alone: we ")), "{said:?}");
        for memory in [went(TestResult::Passed, true), went(TestResult::Failed, false)] {
            let mut jobs = jobs(dir.path(), &["[ -z \"$WATCHED\" ]"]);
            jobs[0].memory = memory;
            let (_, said) = run_after(diary.clone(), &jobs, false);
            assert_eq!(said, ["Running 0"], "nobody watches one that did not pass");
        }
    }

    #[test]
    fn it_can_be_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        let jobs = jobs(dir.path(), &["echo here; sleep 300", "sleep 300"]);
        let queue = Queue { runner: &runner(Arc::new(())), slots: 4, keep_going: false, stop: &stop };
        let say = &mut |line: &str| stop.store(line == "here", Ordering::Relaxed);
        assert_eq!(show(&queue.run(&jobs.iter().collect::<Vec<_>>(), say).unwrap()), "..");
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_program_that_is_not_there_is_an_error_of_ours() {
        let mut jobs = jobs(Path::new("/"), &["true"]);
        jobs[0].launch.program = "/no/such/program".into();
        let queue = Queue { runner: &runner(Arc::new(())), slots: 4, keep_going: false, stop: &AtomicBool::new(false) };
        assert!(queue.run(&[&jobs[0]], &mut |_| ()).is_err());
    }
}
