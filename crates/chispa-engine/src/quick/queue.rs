//! Runs test programs at the same time, and tells what they print as if they had run one by one.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use std::{mem, thread};

use super::early::Started;
use super::launch::Launch;
use super::memory::Memory;
use super::past::{How, Runner, Said};

/// What people read if a program fails again with the words that they have read already.
const SAME: &str = "       It fails in the same way";

/// Something to run.
pub(super) struct Job {
    /// What the answer calls it.
    pub name: String,
    /// What people read before its output.
    pub title: String,
    pub launch: Launch,
    /// The name of the program and of all that it depends on, as far as we look. Without it, it always runs.
    pub key: Option<String>,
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
    /// Nothing if nobody has read it, because another one failed before.
    printed: Option<Printed>,
}

/// The lines that a program has printed, in whatever order. Tests at the same time have none.
#[derive(Debug, Clone, Default, PartialEq)]
struct Printed {
    lines: HashSet<u64>,
    /// Those that say where something has panicked.
    panics: HashSet<u64>,
}

impl Printed {
    fn line(&mut self, line: &str) {
        let mut hasher = DefaultHasher::new();
        without_chance(line).hash(&mut hasher);
        self.lines.insert(hasher.finish());
        if line.starts_with("thread '") && line.contains(" panicked at ") {
            self.panics.insert(hasher.finish());
        }
    }

    /// Whether whoever has read these has read those too.
    fn has(&self, other: &Self) -> bool {
        other.lines.is_subset(&self.lines)
    }

    /// Whether some of the tests that have printed these fail in the same way `alone`: they panic in the same places,
    /// or say the same if nothing panics. A test that lacks what others of its program do for it nearly always fails in
    /// another place.
    fn is_same_failure(&self, alone: &Self) -> bool {
        if alone.panics.is_empty() { self.has(alone) } else { alone.panics.is_subset(&self.panics) }
    }
}

/// A line without what libtest and a panic say in another way each time: how long it took, and the number of a thread.
/// And without how many tests there are, which is another number if only some of them run. Each one that failed has a
/// line.
fn without_chance(line: &str) -> (&str, &str) {
    if line.starts_with("test result: ") {
        return ("test result", "");
    }
    if line.starts_with("running ") && (line.ends_with(" tests") || line.ends_with(" test")) {
        return ("running", "");
    }
    let panic = line.strip_prefix("thread '").and_then(|it| it.split_once("' ("));
    panic.and_then(|(name, rest)| Some((name, rest.split_once(") panicked at ")?.1))).unwrap_or((line, ""))
}

/// Some jobs that run at the same time. The number of each one is its place here.
struct Batch<'a> {
    jobs: Vec<&'a Job>,
    /// Whether to run them as Cargo would.
    are_plain: bool,
    stops: Vec<AtomicBool>,
    /// Those that nobody has taken.
    pending: Mutex<Vec<usize>>,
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
    /// looks at what it does, gets a second chance without that. But not if the same tests failed the last time and
    /// nothing that they depend on has changed.
    pub fn run(&self, jobs: &[&Job], say: &mut dyn FnMut(&str)) -> io::Result<Vec<Option<Ran>>> {
        let mut ran: Vec<Option<Ran>> = jobs.iter().map(|_| None).collect();
        let mut need_to_be_alone: Vec<usize> = (0..jobs.len()).filter(|it| jobs[*it].memory.is_alone()).collect();
        // How each one failed for the first time.
        let mut failed = BTreeMap::new();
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
            let mut before = None;
            let first = if is_alone { failed.remove(&batch[0]) } else { None };
            if let Some(Try { said, printed: Some(printed), .. }) = first {
                if self.fails_again(jobs[batch[0]], &said, &printed, say)? {
                    ran[batch[0]] = Some(Ran { said, alone: false });
                    end = if self.keep_going { end } else { end.min(batch[0]) };
                    continue;
                }
                before = Some(printed);
            }
            let chosen = Batch::new(batch.iter().map(|it| jobs[*it]).collect(), is_alone);
            for (at, it) in self.run_unless_heard(&chosen, before, say)? {
                let index = batch[at];
                let Job { name, launch, key, memory, .. } = jobs[index];
                let is_believed = it.said.passed || memory.explains(&it.said.tests, launch, key.as_deref());
                if let (false, Some(why)) = (is_believed, it.disturbed) {
                    say(&format!("       Again {name}, alone: {why} may have disturbed it"));
                    need_to_be_alone.push(index);
                    failed.insert(index, it);
                    continue;
                }
                let said = it.said;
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

    /// Whether the tests of a program that failed fail again with nobody around, with the words that people have read
    /// `before` or with others. Then the rest of the program does not have to run again.
    fn fails_again(&self, job: &Job, said: &Said, before: &Printed, say: &mut dyn FnMut(&str)) -> io::Result<bool> {
        if job.memory.is_doubtful() {
            return Ok(false);
        }
        let (mut printed, mut lines) = (Printed::default(), Vec::new());
        let line = &mut |line: &str| {
            printed.line(line);
            lines.push(line.to_owned());
        };
        let fail = self.runner.fail_again(&job.launch, said, self.stop, line)? && !self.stop.load(Ordering::Relaxed);
        let fail = fail && before.is_same_failure(&printed);
        match (fail, before.has(&printed)) {
            (true, true) => say(SAME),
            (true, false) => lines.iter().for_each(|it| say(it)),
            _ => {}
        }
        Ok(fail)
    }

    /// The same as [`Self::run_together`]. But one that runs again, and fails again with the words that people have
    /// read `before`, does not say them twice.
    fn run_unless_heard(
        &self,
        batch: &Batch,
        before: Option<Printed>,
        say: &mut dyn FnMut(&str),
    ) -> io::Result<BTreeMap<usize, Try>> {
        let Some(before) = before else { return self.run_together(batch, say) };
        let mut lines = Vec::new();
        let ran = self.run_together(batch, &mut |line| lines.push(line.to_owned()));
        if ran.as_ref().is_ok_and(|it| it.values().any(|it| !it.said.passed && it.printed.as_ref() == Some(&before))) {
            say(SAME);
        } else {
            lines.iter().for_each(|it| say(it));
        }
        ran
    }

    /// Runs all of them at the same time. Those that did not get to their end are not in the result.
    fn run_together(&self, batch: &Batch, say: &mut dyn FnMut(&str)) -> io::Result<BTreeMap<usize, Try>> {
        let (send, news) = mpsc::channel();
        let titles = batch.jobs.iter().map(|it| Some(it.title.as_str())).collect();
        let mut teller = Teller { titles, ..Teller::default() };
        let mut printed = vec![Printed::default(); batch.jobs.len()];
        let mut ran = BTreeMap::new();
        thread::scope(|scope| {
            for slot in 0..self.slots.clamp(1, batch.jobs.len()) {
                let send = send.clone();
                scope.spawn(move || self.work(batch, slot % 2 == 1, &send));
            }
            drop(send);
            loop {
                if self.stop.load(Ordering::Relaxed) {
                    batch.stop_from(0);
                }
                match news.recv_timeout(Duration::from_millis(20)) {
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                    Ok((at, News::Line(line))) => {
                        printed[at].line(&line);
                        teller.line(at, line, say);
                    }
                    Ok((at, News::Ended(said, in_company))) => {
                        let said = said.inspect_err(|_| batch.stop_from(0))?;
                        if batch.is_stopped(at) {
                            continue;
                        }
                        if !said.passed && !self.keep_going {
                            batch.stop_from(at + 1);
                        }
                        teller.end(at, said.how != How::Known, said.passed || self.keep_going, say);
                        ran.insert(at, Try::new(said, &batch.jobs[at].name, in_company));
                    }
                }
            }
            for (at, it) in &mut ran {
                it.printed = teller.told.contains(at).then(|| mem::take(&mut printed[*at]));
            }
            Ok(ran)
        })
    }

    /// Runs one after another until there are no more, and says how each one goes.
    fn work(&self, batch: &Batch, for_long: bool, send: &Sender<(usize, News)>) {
        while let Some(at) = next(&batch.pending, |at| batch.jobs[at].memory.took, for_long) {
            if batch.is_stopped(at) {
                continue;
            }
            let line = &mut |line: &str| _ = send.send((at, News::Line(line.into())));
            let (said, was_early) = batch.jobs[at].run(self.runner, batch.are_plain, &batch.stops[at], line);
            // Whoever listens is gone only if it has failed, and then nobody cares.
            _ = send.send((at, News::Ended(said, was_early || batch.jobs.len() > 1)));
        }
    }
}

impl<'a> Batch<'a> {
    fn new(jobs: Vec<&'a Job>, are_plain: bool) -> Self {
        let stops = jobs.iter().map(|_| AtomicBool::new(false)).collect();
        Self { pending: Mutex::new((0..jobs.len()).collect()), stops, jobs, are_plain }
    }

    /// Stops one and all that come after it.
    fn stop_from(&self, first: usize) {
        self.stops[first..].iter().for_each(|it| it.store(true, Ordering::Relaxed));
    }

    fn is_stopped(&self, at: usize) -> bool {
        self.stops[at].load(Ordering::Relaxed)
    }
}

impl Try {
    fn new(mut said: Said, program: &str, in_company: bool) -> Self {
        said.tests.iter_mut().for_each(|it| it.program = Some(program.to_owned()));
        let disturbed = match said.how {
            _ if in_company => Some("others"),
            How::Helped => Some("we"),
            How::Known | How::Restless | How::Plain => None,
        };
        Self { said, disturbed, printed: None }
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
    /// Those that have ended and have been told to their end.
    told: Vec<usize>,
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
            self.told.extend(ended.map(|_| self.now));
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
    use super::super::past::testing::{Diary, Half, PASSES, harness, runner};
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
            key: Some("now".into()),
            memory: Memory::default(),
            started: Mutex::default(),
        };
        scripts.iter().enumerate().map(job).collect()
    }

    /// What there is to remember of a program with a harness of its own.
    fn went(result: TestResult, is_alone: bool) -> Memory {
        went_with("now", result, is_alone)
    }

    /// The same, if all that it depended on had this name.
    fn went_with(key: &str, result: TestResult, is_alone: bool) -> Memory {
        let test = Test { program: None, name: None, result, cached: false };
        Memory::default().after(Some(key.into()), &[test], result == TestResult::Passed, is_alone)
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
    fn a_failure_that_comes_again_is_printed_once() {
        let dir = tempfile::tempdir().unwrap();
        let fails = |name: &str, last: &str| {
            format!(
                "echo x >> {name}; n=$(wc -l < {name} | tr -d ' '); [ $n = 1 ] && echo '{last}'; \
                 echo \"thread 'a' ($n) panicked at a.rs:1:1:\"; echo wrong; [ $n = 1 ] || echo '{last}'; \
                 echo \"test result: FAILED. 1 failed; finished in $n.00s\"; exit 1"
            )
        };
        let (_, said) = run_all(&jobs(dir.path(), &["true", &fails("same", "end")]), false);
        assert_eq!(said.iter().filter(|it| *it == "wrong").count(), 1, "{said:?}");
        assert_eq!(said.last().unwrap(), "       It fails in the same way");
        // What it says alone is what counts, because the others had nothing to do with it.
        let (_, said) = run_all(&jobs(dir.path(), &["true", &fails("other", "end $n").replace('\'', "\"")]), false);
        assert_eq!(said.iter().filter(|it| *it == "wrong").count(), 2, "{said:?}");
    }

    /// A program next to one with the tests `a` and `b`, of which `a` fails and says `first`. Once that one is over,
    /// the other one does something `then` to the file called `broken` that has these words, and `a` fails while it is
    /// there. Gives how the second program went, what it was told each time, and what people read.
    fn after_failing(first: &str, then: &str, change: fn(&mut Job)) -> (String, String, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let mut jobs = jobs(dir.path(), &[&format!("while [ ! -e over ]; do sleep 0.01; done; {then}"), ""]);
        jobs[1].launch = harness(dir.path());
        change(&mut jobs[1]);
        std::fs::write(dir.path().join("broken"), first).unwrap();
        let (ran, said) = run_all(&jobs, false);
        let second = ran[1].as_ref().unwrap();
        let tests = second.said.tests.iter().map(|it| format!("{}{:?}", it.name.as_deref().unwrap_or("?"), it.result));
        let told = std::fs::read_to_string(dir.path().join("told")).unwrap().lines().collect::<Vec<_>>().join("|");
        assert_eq!(second.said.passed, second.alone, "this one fails only next to others");
        (tests.collect::<Vec<_>>().join(" "), told, said)
    }

    #[test]
    fn only_the_tests_that_failed_run_again() {
        let times = |said: &[String], what: &str| said.iter().filter(|it| it.contains(what)).count();
        let (tests, told, said) = after_failing("it is wrong", "true", |_| ());
        assert_eq!((&*tests, &*told), ("aFailed bPassed", "|--exact a"), "{said:?}");
        assert_eq!([times(&said, "it is wrong"), times(&said, SAME)], [1, 1], "{said:?}");
        // It compares something that is another one each time.
        let panic = |number: &str| format!("thread 'a' ({number}) panicked at src/lib.rs:7:5:\n  left: {number}");
        let (tests, told, said) = after_failing(&panic("1"), &format!("echo \"{}\" > broken", panic("2")), |_| ());
        assert_eq!((&*tests, &*told), ("aFailed bPassed", "|--exact a"), "{said:?}");
        assert_eq!([times(&said, "left: 1"), times(&said, "left: 2"), times(&said, SAME)], [1, 1, 0], "{said:?}");
        let four = |it: &mut Job| _ = it.launch.variables.insert("RUST_TEST_THREADS".into(), "4".into());
        let (tests, told, said) = after_failing("it is wrong", "true", four);
        assert_eq!((&*tests, &*told), ("aFailed bPassed", "|--exact a"), "four at once have no order: {said:?}");
    }

    #[test]
    fn if_they_pass_or_nobody_can_name_them_all_of_the_program_runs_again() {
        let passes = after_failing("it is busy", "rm broken", |_| ());
        assert_eq!((&*passes.0, &*passes.1), ("aPassed bPassed", "|--exact a|"), "{:?}", passes.2);
        let in_order = |it: &mut Job| _ = it.launch.variables.insert("RUST_TEST_THREADS".into(), "1".into());
        let fails = after_failing("it is wrong", "true", in_order);
        assert_eq!((&*fails.0, &*fails.1), ("aFailed bPassed", "|"), "{:?}", fails.2);
        assert!(fails.2.iter().any(|it| it == SAME), "{:?}", fails.2);
        let with_words = |it: &mut Job| it.launch.args = vec!["--exact".into(), "a".into()];
        let fails = after_failing("it is wrong", "true", with_words);
        assert_eq!((&*fails.0, &*fails.1), ("aFailed", "--exact a|--exact a"), "{:?}", fails.2);
        let fails = after_failing("it is wrong", "true", |it| it.memory.doubt());
        assert_eq!((&*fails.0, &*fails.1), ("aFailed bPassed", "|"), "it was wrong before: {:?}", fails.2);
    }

    /// As one does that needs something from another one.
    #[test]
    fn a_test_that_never_ends_alone_does_not_keep_anybody_waiting() {
        let begin = Instant::now();
        let (tests, told, said) = after_failing("it is wrong", ": > waits", |_| ());
        assert_eq!((&*tests, &*told), ("aFailed bPassed", "|--exact a|"), "{said:?}");
        assert!(begin.elapsed() < Duration::from_secs(30));
    }

    /// It may lack what another test of its program does for it. So the first failure was one of ours, and this is
    /// another one.
    #[test]
    fn a_test_that_fails_in_another_way_alone_says_nothing() {
        let panic = |line: u8| format!("thread 'a' (1) panicked at src/lib.rs:{line}:5:");
        for [first, then] in [[panic(7), panic(9)], [panic(7), "gone".into()], ["it is busy".into(), "gone".into()]] {
            let (tests, told, said) = after_failing(&first, &format!("echo \"{then}\" > broken"), |_| ());
            assert_eq!((&*tests, &*told), ("aFailed bPassed", "|--exact a|"), "{said:?}");
            assert_eq!(said.iter().filter(|it| it.contains(&then)).count(), 1, "{said:?}");
        }
    }

    /// Cargo would stop at the first one, so nobody hears of the second until the first has passed.
    #[test]
    fn a_failure_that_nobody_has_read_is_printed_when_it_comes_again() {
        let dir = tempfile::tempdir().unwrap();
        let fails_once =
            "while [ ! -e second ]; do sleep 0.01; done; sleep 0.2; [ -e first ] || { touch first; exit 1; }";
        let (ran, said) = run_all(&jobs(dir.path(), &[fails_once, "touch second; echo wrong; exit 1"]), false);
        assert_eq!(show(&ran), "+-", "{said:?}");
        assert_eq!(said.iter().filter(|it| *it == "wrong").count(), 1, "{said:?}");
    }

    #[test]
    fn a_thread_and_a_time_say_nothing() {
        let same = |one, other| without_chance(one) == without_chance(other);
        assert!(same("thread 'a::b' (69) panicked at a.rs:1:2:", "thread 'a::b' (7) panicked at a.rs:1:2:"));
        assert!(same("test result: ok. 1 passed; finished in 0.01s", "test result: ok. 1 passed; finished in 9.00s"));
        assert!(!same("thread 'a' (69) panicked at a.rs:1:2:", "thread 'a' (69) panicked at a.rs:1:3:"));
        assert!(!same("thread 'a' (69) panicked at a.rs:1:2:", "thread 'b' (69) panicked at a.rs:1:2:"));
        assert!(!same("left: 1", "left: 2"));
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
        Built { files, is_new: true, is_program: false, is_from_outside: false, is_to_start: true }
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
            ("edited", went_with("before", TestResult::Failed, false), 2, false),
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
            remember(&file, &jobs[0].launch, &keys());
            // Nobody takes one that is still waiting for its turn, and on a busy machine it may be.
            let started = (0..100).find_map(|_| {
                let mut early = Early::new(1, &runner(diary.clone()));
                early.built(&built(std::slice::from_ref(&file)), |_| Memory::default());
                thread::sleep(Duration::from_millis(100));
                take(&mut early, &jobs[0].launch)
            });
            assert!(started.is_some());
            let job = &mut jobs[0];
            job.started = Mutex::new(started);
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

    /// So whoever is wrong about what a test reaches can hide a failure, and cannot invent one.
    #[test]
    fn one_that_fails_with_only_some_of_its_tests_runs_whole() {
        let dir = tempfile::tempdir().unwrap();
        let mut jobs = jobs(dir.path(), &[""]);
        jobs[0].launch = harness(dir.path());
        std::fs::write(dir.path().join("both"), "").unwrap();
        let (ran, said) = run_after(Arc::new(Half::new(&["a"])), &jobs, false);
        assert_eq!(show(&ran), "+", "{said:?}");
        assert!(said.iter().any(|it| it.contains("alone: we ")), "{said:?}");
        assert_eq!(std::fs::read_to_string(dir.path().join("told")).unwrap(), "--exact a\n\n");
        assert_eq!(ran[0].as_ref().unwrap().said.remembered(), 0, "all of it is from now");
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
