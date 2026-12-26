//! Test programs that start as soon as they are built, while Cargo is still building others.
//!
//! Cargo only says how to start them when it has built everything. Until then we go by what it said the last time that
//! somebody asked in the same [manner](super::asked::manner), and tell the tests what somebody asks for now. If in the
//! end it says something else, or a library that they need is another one, what ran early does not count.
//!
//! A test that sees its package from outside, or is inside of a program, may run any program of the workspace. Cargo
//! tells the first ones where those of their own package are, and they wait until those are there, but for one that was
//! not built the last time either. If another one is built after a test has started, it goes on as long as somebody can
//! say in the end whether it has looked at it. If nobody can, it would have to start again, so it waits for all the
//! programs that there were the last time.
//!
//! Nobody asks that of a test inside of a library, because most would wait for nothing. One that finds a program by
//! itself and runs it can have run the one from before the edit, and only stock Rust sees it.
//!
//! Cargo stops at the first program that fails, unless somebody tells it to go on. So what comes after one that fails
//! does not start, and it stops if it has started. If it failed the last time, the rest waits until it has passed.
//! Whoever is mending a test would wait longer for its answer if others that nobody is going to ask for took the
//! processors from the compiler.
//!
//! On macOS there is more to gain than the time of the tests: the system looks through each new program before it runs
//! for the first time. This way it does so while there is something else to wait for. We also have it look through what
//! does not start yet: the programs that Cargo tells the tests about, and the tests that wait for others ([`Looks`]).

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use std::{io, thread};

use blake3::Hash;
use chispa_process::Looks;
use serde::{Deserialize, Serialize};

use super::failure::Panics;
use super::folders;
use super::keys::Keys;
use super::launch::{Launch, Variables};
use super::memory::Memory;
use super::notes;
use super::past::{Runner, Said};
use crate::cargo::Built;

/// Next to what a launch is about, how it was the last time.
const REMEMBERED: &str = "launch-2";

const WAITING: u8 = 0;
const STARTED: u8 = 1;
const GIVEN_UP: u8 = 2;

/// The programs that have started before Cargo asked for them.
///
/// If it is dropped, those that nobody has taken stop. Those that somebody has go on.
pub(super) struct Early {
    runner: Arc<Runner>,
    tasks: Sender<Arc<Task>>,
    /// Those that need a library or a program that is not there yet.
    waiting: Vec<Candidate>,
    /// The programs that nobody builds again.
    programs: HashSet<PathBuf>,
    /// Those that we [expect](Early::expect) and are not there yet.
    missing: HashSet<PathBuf>,
    /// Whether anybody has said which ones there were the last time.
    expects: bool,
    /// The libraries whose examples somebody [asks](Early::asks) for, if anybody knows which ones.
    documentation: Option<HashSet<PathBuf>>,
    /// What Cargo tests, in its order, if it [stops at the first that fails](Early::stops_at_a_failure).
    order: Vec<PathBuf>,
    failing: Arc<Failing>,
    keys: Keys,
    started: Vec<Started>,
    looks: Looks,
}

/// Something that can start before Cargo asks for it.
#[derive(Clone)]
struct Candidate {
    launch: Launch,
    /// Its place in the order of Cargo, if that matters and we know it.
    place: Option<usize>,
    /// How it went the last time.
    memory: Memory,
    /// Then it may run any program of the workspace.
    is_from_outside: bool,
    /// Whether it can be running while somebody builds a program: it runs none, or somebody can say in the end whether
    /// it has run that one.
    can_go_on: bool,
}

/// One that started early. If it is dropped, it stops.
pub(super) struct Started {
    task: Arc<Task>,
    news: Receiver<News>,
    /// What it depended on when it started.
    key: Hash,
    /// Whether somebody has built since then a program that it may have run.
    is_overtaken: bool,
}

struct Task {
    candidate: Candidate,
    state: AtomicU8,
    stop: AtomicBool,
    send: Mutex<Option<Sender<News>>>,
    /// If it has failed, what to say of that, until somebody has said it.
    failure: Mutex<Option<String>>,
}

enum News {
    Line(String),
    Ended(io::Result<Said>),
}

/// The places of those that fail, as far as we know: they failed the last time and have not passed yet, or have just
/// failed. Cargo does not get past the first one.
#[derive(Default)]
struct Failing(Mutex<BTreeSet<usize>>);

impl Failing {
    /// Whether Cargo gets to this one.
    fn let_through(&self, place: Option<usize>) -> bool {
        let first = self.places().first().copied();
        place.zip(first).is_none_or(|(place, first)| place <= first)
    }

    /// One has ended like this.
    fn hear(&self, place: Option<usize>, has_passed: bool) {
        let Some(place) = place else { return };
        let mut places = self.places();
        _ = if has_passed { places.remove(&place) } else { places.insert(place) };
    }

    fn places(&self) -> MutexGuard<'_, BTreeSet<usize>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Early {
    /// Up to so many at the same time.
    pub fn new(slots: usize, runner: &Arc<Runner>) -> Self {
        let (tasks, receiver) = mpsc::channel::<Arc<Task>>();
        let (receiver, failing) = (Arc::new(Mutex::new(receiver)), Arc::<Failing>::default());
        for _ in 0..slots.max(1) {
            let (receiver, runner, failing) = (Arc::clone(&receiver), Arc::clone(runner), Arc::clone(&failing));
            // It ends by itself when there cannot be more tasks. Whoever has started one takes care of it.
            thread::spawn(move || {
                loop {
                    let task = receiver.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok(task) = task else { break };
                    task.run(&runner, &failing);
                }
            });
        }
        let (runner, keys) = (Arc::clone(runner), Keys::new(&runner.question));
        let (waiting, programs, missing, expects, documentation, order, started, looks) = Default::default();
        Self { runner, tasks, waiting, programs, missing, expects, documentation, order, failing, keys, started, looks }
    }

    /// These are the programs that there were the last time. We are going to hear of each one that there still is,
    /// whether somebody builds it again or not.
    pub fn expect(&mut self, programs: Vec<PathBuf>) {
        self.missing = programs.into_iter().collect();
        self.expects = true;
    }

    /// This is all that Cargo started the last time for this question. It makes a library also for those above it, and
    /// then nobody asks for the examples in its documentation, which take longer than most tests.
    pub fn asks(&mut self, all: &[&Launch]) {
        let documentation = all.iter().filter(|it| it.is_documentation());
        self.documentation = Some(documentation.map(|it| it.made().to_owned()).collect());
    }

    /// Nobody has told Cargo to go on after one that fails, and this is how it started them the last time, in its
    /// order.
    pub fn stops_at_a_failure(&mut self, order: &[&Launch], has_failed: impl Fn(&Launch) -> bool) {
        *self.failing.places() = (0..order.len()).filter(|it| has_failed(order[*it])).collect();
        self.order = order.iter().map(|it| it.made().to_owned()).collect();
    }

    /// Something is there. If it is new and we know how it is tested, that starts as soon as it can. `memory` says how
    /// something went the last time, and what others disturb does not start while the compiler runs.
    pub fn built(&mut self, it: &Built, memory: impl Fn(&Launch) -> Memory) {
        if it.is_new && it.is_to_start {
            it.files.iter().for_each(|it| self.looks.at(it.clone()));
        }
        if it.is_program {
            it.files.iter().for_each(|it| _ = self.missing.remove(it));
            self.programs.extend(it.files.iter().cloned());
        }
        if it.is_program && it.is_new {
            self.overtake();
        }
        let known = it.files.iter().filter(|_| it.is_new).filter_map(|file| remembered(file, &self.keys));
        let has_examples = |it: &Launch| self.documentation.as_ref().is_none_or(|all| all.contains(it.made()));
        let known = known.filter(|it| !it.is_documentation() || has_examples(it));
        let known = known.map(|launch| (memory(&launch), launch));
        let (runner, order) = (&self.runner, &self.order);
        self.waiting.extend(known.filter(|(memory, _)| !memory.is_alone()).map(|(memory, launch)| Candidate {
            place: order.iter().position(|it| it == launch.made()),
            can_go_on: !it.is_from_outside || can_vouch(runner, &launch, &memory),
            launch,
            memory,
            is_from_outside: it.is_from_outside,
        }));
        let Self { waiting, programs, missing, expects, failing, keys, .. } = self;
        // Nobody builds one that needs a feature that is not on, and Cargo names it all the same.
        let is_there = |it: &Path| if *expects { !missing.contains(it) } else { programs.contains(it) };
        let has_programs = |launch: &Launch, ours: &Variables| {
            let mut told = launch.programs().filter(|it| ours.get(it.0) != Some(it.1));
            told.all(|it| is_there(Path::new(it.1)))
        };
        let is_ready = |it: &mut Candidate| {
            let has_all = it.can_go_on || missing.is_empty();
            let is_wanted = has_all && failing.let_through(it.place);
            is_wanted && has_programs(&it.launch, &keys.ours) && has_libraries(&it.launch, keys)
        };
        let ready: Vec<_> = waiting.extract_if(.., is_ready).collect();
        ready.into_iter().for_each(|it| self.start(it));
    }

    /// To be done now and then. Stops those that Cargo does not get to any more, and says which tests have failed
    /// without waiting for the rest.
    pub fn look(&mut self, say: &mut dyn FnMut(&str)) {
        let Self { started, failing, missing, .. } = self;
        // Each one stops when it is dropped here.
        started.retain(|it| failing.let_through(it.task.candidate.place));
        let failed =
            started.iter().filter(|it| it.is_sure(missing.is_empty())).filter_map(|it| it.task.failure().take());
        failed.for_each(|it| say(&it));
    }

    /// Somebody has built a program. Whoever is running may have run the one from before.
    fn overtake(&mut self) {
        let Self { started, waiting, .. } = self;
        let again = started.extract_if(.., |it| it.may_have_run_others() && !it.task.candidate.can_go_on);
        // Each one has stopped when it is dropped here.
        waiting.extend(again.map(|it| it.task.candidate.clone()));
        started.iter_mut().filter(|it| it.may_have_run_others()).for_each(|it| it.is_overtaken = true);
    }

    fn start(&mut self, candidate: Candidate) {
        // Without this nobody could say in the end whether it still is what was asked.
        let Some(key) = self.keys.own(&candidate.launch).map(|it| it.finalize()) else { return };
        let is_same = |it: &Started| it.task.candidate.launch == candidate.launch;
        self.started.retain(|it| !is_same(it) || it.key == key);
        // If Cargo had to build after all, it also tells us what was there already.
        let has_started = self.started.iter().any(is_same);
        // Cargo builds everything above an edit, and whoever compiles can leave a program as it was. That one only runs
        // again if a file that it reads has changed, and we do not know that yet.
        if has_started || candidate.memory.has_passed_as(key) {
            return;
        }
        let (send, news) = mpsc::channel();
        let task = Arc::new(Task {
            candidate,
            state: AtomicU8::new(WAITING),
            stop: AtomicBool::new(false),
            send: Mutex::new(Some(send)),
            failure: Mutex::default(),
        });
        if self.tasks.send(Arc::clone(&task)).is_ok() {
            self.started.push(Started { task, news, key, is_overtaken: false });
        }
    }

    /// The one that started exactly like this, with what it depends on as it is now, if it has started.
    pub fn take(&mut self, key: Hash) -> Option<Started> {
        let at = self.started.iter().position(|it| it.key == key)?;
        let started = self.started.swap_remove(at);
        (!started.task.moves_on(GIVEN_UP)).then_some(started)
    }
}

/// Whether the code of every library that it needs is there.
fn has_libraries(launch: &Launch, keys: &Keys) -> bool {
    launch.libraries().all(Path::exists) && folders::needed(launch).all(|it| keys.folders.code(it).is_some())
}

/// Whether somebody can say in the end if a program that is new now matters to this one.
fn can_vouch(runner: &Runner, launch: &Launch, memory: &Memory) -> bool {
    !(memory.is_plain(launch) || runner.question.again) && runner.has_seen(launch)
}

impl Candidate {
    /// Whether it runs as Cargo would run it, whatever is known.
    fn is_plain(&self) -> bool {
        self.memory.is_plain(&self.launch)
    }
}

impl Task {
    /// From waiting to something else, if nobody has done it before.
    fn moves_on(&self, state: u8) -> bool {
        self.state.compare_exchange(WAITING, state, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    fn failure(&self) -> MutexGuard<'_, Option<String>> {
        self.failure.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self, runner: &Runner, failing: &Failing) {
        let send = self.send.lock().unwrap_or_else(PoisonError::into_inner).take();
        // Another one can have failed while it was waiting for its turn.
        let is_wanted = failing.let_through(self.candidate.place);
        let Some(send) = send.filter(|_| is_wanted && self.moves_on(STARTED)) else { return };
        let (launch, mut panics) = (&self.candidate.launch, Panics::default());
        let line = &mut |line: &str| {
            panics.line(line);
            // Whoever listens may be gone, and then it has been told to stop.
            _ = send.send(News::Line(line.into()));
        };
        let said = runner.run(launch, self.candidate.is_plain(), &self.stop, line);
        // One that had to stop has not failed.
        if let Some(said) = said.as_ref().ok().filter(|_| !self.stop.load(Ordering::Relaxed)) {
            *self.failure() = (!said.passed).then(|| panics.say(launch, &said.tests));
            failing.hear(self.candidate.place, said.passed);
        }
        _ = send.send(News::Ended(said));
    }
}

impl Started {
    /// Goes on with it as if it started now. Nothing if what it says does not count, and then it has to run again.
    /// `is_plain` is that it has to run whatever is known, and perhaps nobody knew that when it started.
    pub fn follow(
        &self,
        runner: &Runner,
        is_plain: bool,
        stop: &AtomicBool,
        line: &mut dyn FnMut(&str),
    ) -> Option<io::Result<Said>> {
        // People do not read twice what runs again.
        let mut lines = Vec::new();
        let said = self.listen(stop, &mut |it| if self.is_overtaken { lines.push(it.to_owned()) } else { line(it) });
        let counts = match &said {
            // Nobody wants to know any more.
            _ if stop.load(Ordering::Relaxed) => true,
            Ok(said) if is_plain && (self.is_overtaken || said.is_remembered()) => false,
            Ok(said) if self.is_overtaken => said.passed && runner.holds(&self.task.candidate.launch),
            _ => true,
        };
        counts.then(|| {
            lines.iter().for_each(|it| line(it));
            said
        })
    }

    /// Whether it would fail in the end too, as far as we know. An example can fail because of those that are compiled
    /// with it, and a test because it has run an older program.
    fn is_sure(&self, has_all_programs: bool) -> bool {
        let Candidate { launch, is_from_outside, .. } = &self.task.candidate;
        !launch.is_documentation() && !self.is_overtaken && (has_all_programs || !is_from_outside)
    }

    /// Whether it is running, or has run, and so may have run other programs of the workspace. One that has to wait for
    /// its turn is going to find all those that are there now.
    fn may_have_run_others(&self) -> bool {
        self.task.candidate.is_from_outside && self.task.state.load(Ordering::Acquire) == STARTED
    }

    fn listen(&self, stop: &AtomicBool, line: &mut dyn FnMut(&str)) -> io::Result<Said> {
        loop {
            if stop.load(Ordering::Relaxed) {
                self.task.stop.store(true, Ordering::Relaxed);
            }
            match self.news.recv_timeout(Duration::from_millis(20)) {
                Ok(News::Line(text)) => line(&text),
                Ok(News::Ended(said)) => return said,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(io::Error::other("nobody knows how it ended")),
            }
        }
    }
}

/// Nothing goes on running when nobody will read it, not even for a moment.
impl Drop for Started {
    fn drop(&mut self) {
        self.task.stop.store(true, Ordering::Relaxed);
        self.task.moves_on(GIVEN_UP);
        if self.task.state.load(Ordering::Acquire) == STARTED {
            while self.news.recv().is_ok() {}
        }
    }
}

/// How something was started, without the words that its tests were told, which are others each time.
#[derive(Serialize, Deserialize)]
struct Silent {
    launch: String,
    /// Where they go.
    told_at: usize,
}

impl Silent {
    /// Nothing if it cannot be written, or was not told these words.
    fn new(launch: &Launch, keys: &Keys) -> Option<Self> {
        let (launch, told_at) = launch.without(&keys.words)?;
        Some(Self { launch: launch.written(&keys.ours)?, told_at })
    }

    /// With the words and the variables as they are now.
    fn now(&self, keys: &Keys) -> Option<Launch> {
        Launch::from_written(&self.launch, keys.ours.clone())?.with(&keys.words, self.told_at)
    }
}

/// How something was started the last time that somebody asked in this manner, for whoever asks now. If the note came
/// with a copy of another place, it is about what is there.
fn remembered(file: &Path, keys: &Keys) -> Option<Launch> {
    notes::read::<Silent>(&beside(file, keys))?.now(keys).filter(|it| it.made() == file)
}

/// Remembers how something is started. Not being able to only means that it will not start early.
pub(super) fn remember(file: &Path, launch: &Launch, keys: &Keys) {
    Silent::new(launch, keys).iter().for_each(|it| _ = notes::write(&beside(file, keys), it));
}

/// There is one for each manner of asking. With the name of a test Cargo leaves out the examples, and they do not start
/// by themselves because somebody asked for all once.
fn beside(file: &Path, keys: &Keys) -> PathBuf {
    notes::about(file, &format!("{REMEMBERED}{}", keys.manner))
}

/// For the tests of whoever starts something early.
#[cfg(test)]
pub(super) mod testing {
    use chispa_process::write_script;

    use super::*;

    /// The same launch, as if this file were the program. It starts the other one.
    pub fn about(file: &Path, launch: Launch) -> Launch {
        if !file.exists() {
            write_script(file, &format!("#!/bin/sh\nexec {} \"$@\"\n", launch.program.display())).unwrap();
        }
        Launch { program: file.into(), ..launch }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc::TryRecvError;
    use std::time::Instant;

    use super::super::keys::testing::keys;
    use super::super::past::Past;
    use super::super::past::testing::{Diary, PASSES, runner};
    use super::testing::about;
    use super::*;
    use crate::{Test, TestResult};

    fn early(slots: usize) -> Early {
        Early::new(slots, &runner(Arc::new(())))
    }

    /// Of something that has never run, or that has gone well.
    fn nothing(_: &Launch) -> Memory {
        Memory::default()
    }

    /// How this file starts, which does what the script says in the folder where it is.
    fn launch(file: &Path, script: &str) -> Launch {
        let launch = Launch {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            dir: file.parent().unwrap().into(),
            variables: [("PATH".into(), "/usr/bin:/bin".into())].into(),
        };
        about(file, launch)
    }

    /// A script that was started once, for the file that it is about.
    fn knows(dir: &Path, name: &str, script: &str) -> PathBuf {
        let file = dir.join(name);
        remember(&file, &launch(&file, script), &keys());
        file
    }

    /// As when Cargo asks for the same.
    fn take(early: &mut Early, file: &Path, script: &str) -> Option<Started> {
        early.take(keys().own(&launch(file, script)).unwrap().finalize())
    }

    fn eventually(what: impl Fn() -> bool) -> bool {
        (0..1000).any(|_| {
            what() || {
                thread::sleep(Duration::from_millis(10));
                false
            }
        })
    }

    fn unit(file: PathBuf) -> [PathBuf; 1] {
        [file]
    }

    fn inside(files: &[PathBuf]) -> Built<'_> {
        Built { files, is_new: true, is_program: false, is_from_outside: false, is_to_start: true }
    }

    /// Goes on with one that nobody has overtaken.
    fn follow(started: &Started, line: &mut dyn FnMut(&str)) -> Said {
        started.follow(&runner(Arc::new(())), false, &AtomicBool::new(false), line).unwrap().unwrap()
    }

    #[test]
    fn what_started_early_is_told_from_the_beginning() {
        let dir = tempfile::tempdir().unwrap();
        let mut early = early(2);
        let script = "echo one; touch here; echo two; exit 3";
        early.built(&inside(&unit(knows(dir.path(), "a", script))), nothing);
        early.built(&inside(&unit(dir.path().join("nobody-knows-it"))), nothing);
        let is_alone = |_: &Launch| Memory::default().after(None, &[], true, true);
        early.built(&inside(&unit(knows(dir.path(), "b", "touch unwanted"))), is_alone);
        assert!(eventually(|| dir.path().join("here").exists()));
        assert!(take(&mut early, &dir.path().join("a"), "echo another").is_none());
        let started = take(&mut early, &dir.path().join("a"), script).unwrap();
        assert!(early.started.is_empty(), "nothing else started");
        let mut heard = Vec::new();
        let ended = follow(&started, &mut |line| heard.push(line.to_owned()));
        assert_eq!((heard, ended.status.code()), (vec!["one".into(), "two".into()], Some(3)));
        assert!(!dir.path().join("unwanted").exists());
    }

    #[test]
    fn what_came_with_a_copy_of_another_place_does_not_start() {
        let [here, there] = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let theirs = knows(there.path(), "a", "touch started");
        let ours = here.path().join("a");
        fs::copy(beside(&theirs, &keys()), beside(&ours, &keys())).unwrap();
        let mut early = early(1);
        early.built(&inside(&unit(ours)), nothing);
        assert!(early.started.is_empty());
        early.built(&inside(&unit(theirs)), nothing);
        assert!(eventually(|| there.path().join("started").exists()));
    }

    /// Whoever asks this, and nothing else.
    fn asks(args: &[&str]) -> Arc<Runner> {
        let mut runner = Arc::into_inner(runner(Arc::new(()))).unwrap();
        runner.question.args = args.iter().map(Into::into).collect();
        Arc::new(runner)
    }

    /// Whoever is mending something asks for one test and then for another. The ignored ones do not start by themselves
    /// because somebody asked for them once.
    #[test]
    fn what_starts_is_told_what_somebody_asks_for_now() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a");
        let runs = |told: &[&str]| Launch { args: told.iter().map(Into::into).collect(), ..launch(&file, "") };
        remember(&file, &runs(&["one", "--quiet"]), &Keys::new(&asks(&["one", "-q"]).question));
        remember(&file, &runs(&["--ignored"]), &Keys::new(&asks(&["--", "--ignored"]).question));
        for (args, told) in [
            (&["two", "-q", "-p", "leaf"][..], Some(&["two", "--quiet"][..])),
            (&["two"], None),
            (&["-q"], None),
            (&["--", "--exact", "two"], Some(&["--exact", "two"])),
            (&[], None),
        ] {
            let mut early = Early::new(1, &asks(args));
            early.built(&inside(std::slice::from_ref(&file)), nothing);
            let started: Vec<_> = early.started.iter().map(|it| it.task.candidate.launch.clone()).collect();
            assert_eq!(started, told.map(runs).into_iter().collect::<Vec<_>>(), "{args:?}");
        }
    }

    #[test]
    fn what_is_known_does_not_start() {
        let dir = tempfile::tempdir().unwrap();
        let diary = Arc::new(Diary::default());
        let script = "echo x >> runs; echo \"watched $WATCHED\"";
        let failed = Test { program: None, name: None, result: TestResult::Failed, cached: false };
        for (memory, runs, lines) in [
            (Memory::default().after(None, &[failed], false, false), 1, ["watched "].as_slice()),
            (Memory::default(), 2, &["watched 1"]),
            (Memory::default(), 2, &[]),
        ] {
            let mut early = Early::new(1, &runner(Arc::clone(&diary) as Arc<dyn Past>));
            early.built(&inside(&unit(knows(dir.path(), "a", script))), |_| memory.clone());
            assert!(eventually(|| early.started[0].task.state.load(Ordering::Acquire) == STARTED));
            let started = take(&mut early, &dir.path().join("a"), script).unwrap();
            let mut heard = Vec::new();
            assert!(follow(&started, &mut |line| heard.push(line.to_owned())).passed);
            assert_eq!(heard, lines);
            assert_eq!(fs::read_to_string(dir.path().join("runs")).unwrap().len(), 2 * runs);
        }
    }

    #[test]
    fn what_passed_and_is_the_same_does_not_start() {
        let dir = tempfile::tempdir().unwrap();
        let script = "echo one";
        let own = keys().own(&launch(&dir.path().join("a"), script)).unwrap().finalize();
        for (passed, starts) in [(format!("{own}, and its files"), false), ("another".into(), true)] {
            let mut early = early(1);
            let memory = |_: &Launch| Memory::default().after(Some(passed.clone()), &[], true, false);
            early.built(&inside(&unit(knows(dir.path(), "a", script))), memory);
            assert_eq!(early.started.len(), usize::from(starts), "{passed}");
        }
    }

    #[test]
    fn a_long_one_does_not_hold_up_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let mut early = early(1);
        let [long, short] = ["touch here; while [ ! -e end ]; do sleep 0.01; done", "touch late"];
        early.built(&inside(&unit(knows(dir.path(), "a", long))), nothing);
        early.built(&inside(&unit(knows(dir.path(), "b", short))), nothing);
        assert!(eventually(|| dir.path().join("here").exists()));
        let long = take(&mut early, &dir.path().join("a"), long).unwrap();
        let short = take(&mut early, &dir.path().join("b"), short);
        assert!(short.is_none(), "it has no place yet, so it starts later as always");
        drop(early);
        std::fs::write(dir.path().join("end"), "").unwrap();
        assert!(follow(&long, &mut |_| ()).passed);
        assert!(!dir.path().join("late").exists());
    }

    #[test]
    fn what_needs_a_library_waits_for_its_code() {
        let dir = tempfile::tempdir().unwrap();
        let place = |it: &str| dir.path().join(it);
        fs::create_dir(place("below")).unwrap();
        let mut needs = launch(&place("above"), "touch here");
        let folder = format!("dependency={}", place("below").display());
        needs
            .args
            .extend(["--extern", &format!("leaf={}", place("libleaf.rlib").display()), "-L", &folder].map(Into::into));
        remember(&place("above"), &needs, &keys());
        let mut early = early(1);
        // What others see of both is there, and the code comes later.
        fs::write(place("below/libdeep.rmeta"), "").unwrap();
        early.built(&inside(&unit(place("above"))), nothing);
        assert!(early.started.is_empty());
        fs::write(place("libleaf.rlib"), "").unwrap();
        early.built(&inside(&[]), nothing);
        assert!(early.started.is_empty(), "nobody names the other one, and it is needed too");
        fs::write(place("below/libdeep.rlib"), "").unwrap();
        early.built(&inside(&[]), nothing);
        assert!(eventually(|| place("here").exists()));
    }

    #[test]
    fn what_ran_with_another_library_does_not_count() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("out")).unwrap();
        let [named, needed] = ["libleaf.rlib", "out/libdeep.rlib"].map(|it| dir.path().join(it));
        let mut needs = launch(&dir.path().join("above"), "touch here");
        needs.args.extend(["--extern".into(), format!("leaf={}", named.display()).into()]);
        needs.args.extend(["-L".into(), format!("dependency={}", dir.path().join("out").display()).into()]);
        remember(&dir.path().join("above"), &needs, &keys());
        for (edited, counts) in [(None, true), (Some(&named), false), (Some(&needed), false)] {
            [&named, &needed].iter().for_each(|it| fs::write(it, "old").unwrap());
            let mut early = early(1);
            early.built(&inside(&unit(dir.path().join("above"))), nothing);
            assert!(eventually(|| dir.path().join("here").exists()));
            edited.iter().for_each(|it| fs::write(it, "newer").unwrap());
            let now = keys().own(&needs).unwrap();
            assert_eq!(early.take(now.finalize()).is_some(), counts, "{edited:?}");
        }
    }

    #[test]
    fn there_is_only_one_of_each_and_it_is_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        let has_run = |times: usize| fs::read_to_string(dir.path().join("runs")).is_ok_and(|it| it.len() == times);
        let (library, above) = (dir.path().join("libleaf.rlib"), dir.path().join("above"));
        let mut needs = launch(&above, "printf x >> runs; sleep 300");
        needs.args.extend(["--extern".into(), format!("leaf={}", library.display()).into()]);
        remember(&above, &needs, &keys());
        let mut early = early(2);
        for (code, tells, runs) in [("old", 2, 1), ("newer", 1, 2)] {
            fs::write(&library, code).unwrap();
            (0..tells).for_each(|_| early.built(&inside(std::slice::from_ref(&above)), nothing));
            assert!(eventually(|| has_run(runs)));
            assert_eq!(early.started.len(), 1);
        }
        assert!(early.take(keys().own(&needs).unwrap().finalize()).is_some());
    }

    #[test]
    fn nothing_goes_on_when_nobody_wants_it() {
        let dir = tempfile::tempdir().unwrap();
        let script = "touch here; sleep 3; touch survived";
        let mut early = early(1);
        early.built(&inside(&unit(knows(dir.path(), "a", script))), nothing);
        assert!(eventually(|| dir.path().join("here").exists()));
        let begin = Instant::now();
        drop(early);
        assert!(begin.elapsed() < Duration::from_millis(2900), "it is stopped, and not waited for");
        thread::sleep(Duration::from_millis(3200));
        assert!(!dir.path().join("survived").exists());
    }

    /// One that all the others can have run has just been built.
    fn program() -> Built<'static> {
        Built { is_program: true, ..inside(&[]) }
    }

    /// Somebody who has seen what these scripts look at, and some of that has changed.
    fn saw(dir: &Path, scripts: &[&str]) -> Diary {
        Diary(Mutex::new(scripts.iter().map(|it| (launch(&dir.join("a"), it).args, None)).collect()))
    }

    /// Of something that failed the last time.
    fn failure(_: &Launch) -> Memory {
        let test = Test { program: None, name: None, result: TestResult::Failed, cached: false };
        Memory::default().after(None, &[test], false, false)
    }

    /// Cargo runs these in this order, and stops at the first that fails. Some of them did the last time.
    fn stops_at_a_failure(early: &mut Early, dir: &Path, order: &[&str], failed: &[&str]) {
        let order: Vec<_> = order.iter().map(|it| launch(&dir.join(it), "")).collect();
        let has_failed = |it: &Launch| failed.iter().any(|name| it.made().ends_with(name));
        early.stops_at_a_failure(&order.iter().collect::<Vec<_>>(), has_failed);
    }

    /// It says that it has started, and goes on until somebody stops it.
    fn goes_on(name: &str) -> String {
        format!("touch {name}.runs; sleep 300")
    }

    fn has(dir: &Path, name: &str) -> bool {
        dir.join(name).exists()
    }

    #[test]
    fn what_comes_after_one_that_fails_does_not_start_and_if_it_has_it_stops() {
        let dir = tempfile::tempdir().unwrap();
        let mut early = early(2);
        stops_at_a_failure(&mut early, dir.path(), &["first", "fails", "after", "last"], &[]);
        early.built(&inside(&unit(knows(dir.path(), "after", &goes_on("after")))), nothing);
        assert!(eventually(|| has(dir.path(), "after.runs")), "nobody has failed yet");
        early.built(&inside(&unit(knows(dir.path(), "fails", "exit 1"))), nothing);
        assert!(eventually(|| !early.failing.places().is_empty()));

        early.look(&mut |_| ());
        early.built(&inside(&unit(knows(dir.path(), "last", &goes_on("last")))), nothing);
        early.built(&inside(&unit(knows(dir.path(), "first", &goes_on("first")))), nothing);
        assert!(eventually(|| has(dir.path(), "first.runs")), "Cargo gets to this one");
        let left: Vec<_> =
            early.started.iter().map(|it| it.task.candidate.launch.made().file_name().unwrap()).collect();
        assert_eq!(left, ["fails", "first"]);
        assert!(!has(dir.path(), "last.runs"));
    }

    #[test]
    fn one_that_waits_for_its_turn_does_not_start_if_one_before_it_fails() {
        let dir = tempfile::tempdir().unwrap();
        let mut early = early(1);
        stops_at_a_failure(&mut early, dir.path(), &["fails", "after"], &[]);
        let fails = "while [ ! -e now ]; do sleep 0.01; done; exit 1";
        early.built(&inside(&unit(knows(dir.path(), "fails", fails))), nothing);
        early.built(&inside(&unit(knows(dir.path(), "after", &goes_on("after")))), nothing);
        assert_eq!(early.started.len(), 2);
        fs::write(dir.path().join("now"), "").unwrap();
        // Its turn has come when nobody can take this any more.
        assert!(eventually(|| early.started[1].task.send.lock().unwrap().is_none()));
        assert!(take(&mut early, &dir.path().join("after"), &goes_on("after")).is_none());
        assert!(!has(dir.path(), "after.runs"));
        assert!(!follow(&take(&mut early, &dir.path().join("fails"), fails).unwrap(), &mut |_| ()).passed);
    }

    #[test]
    fn what_comes_after_one_that_failed_the_last_time_waits_until_that_one_passes() {
        for (passes, in_the_end) in [(false, 2), (true, 3)] {
            let dir = tempfile::tempdir().unwrap();
            let script = if passes { "touch ended" } else { "touch ended; exit 1" };
            let [first, failed, after] = ["first", "failed", "after"].map(|it| knows(dir.path(), it, script));
            let mut early = early(1);
            stops_at_a_failure(&mut early, dir.path(), &["first", "failed", "after"], &["failed"]);
            early.built(&inside(&unit(after)), nothing);
            assert!(early.started.is_empty());
            early.built(&inside(&unit(failed)), failure);
            assert_eq!(early.started.len(), 1, "somebody waits for this one");
            assert!(eventually(|| has(dir.path(), "ended") && early.failing.places().is_empty() == passes));
            early.built(&inside(&unit(first)), nothing);
            assert_eq!(early.started.len(), in_the_end, "one that Cargo gets to, and the last one if it passes");
        }
    }

    /// How the examples of a library start, which has just been built.
    fn documentation(dir: &Path) -> Launch {
        let mut documentation = launch(&dir.join("rustdoc"), "exit 1");
        let library = format!("leaf={}", dir.join("libleaf.rlib").display());
        documentation.args.extend(["--crate-name", "leaf", "--extern", &library].map(Into::into));
        fs::write(documentation.made(), "").unwrap();
        remember(documentation.made(), &documentation, &keys());
        documentation
    }

    #[test]
    fn the_examples_of_a_library_that_is_only_for_others_do_not_start() {
        let dir = tempfile::tempdir().unwrap();
        let documentation = documentation(dir.path());
        for (asks, starts) in [(None, true), (Some(&[][..]), false), (Some(&[&documentation][..]), true)] {
            let mut early = early(1);
            asks.into_iter().for_each(|it| early.asks(it));
            early.built(&inside(&unit(documentation.made().into())), nothing);
            assert_eq!(early.started.len(), usize::from(starts), "{asks:?}");
        }
    }

    #[test]
    fn who_has_failed_is_named_once_and_only_if_nothing_else_can_be_the_reason() {
        let dir = tempfile::tempdir().unwrap();
        let documentation = documentation(dir.path());
        let mut early = Early::new(1, &runner(Arc::new(saw(dir.path(), &["exit 1"]))));
        let look = |early: &mut Early| {
            let has_ended = |it: &Started| it.news.try_recv().is_err_and(|it| it == TryRecvError::Disconnected);
            assert!(eventually(|| early.started.last().is_none_or(has_ended)));
            let mut said = Vec::new();
            early.look(&mut |it| said.push(it.split(',').next().unwrap().to_owned()));
            said
        };

        early.built(&inside(&unit(knows(dir.path(), "passes", "exit 0"))), nothing);
        assert_eq!(look(&mut early), [""; 0]);
        early.expect(vec!["/a/program".into()]);
        early.built(&inside(&unit(documentation.made().into())), nothing);
        assert_eq!(look(&mut early), [""; 0], "the other examples can be the reason");
        early.built(&inside(&unit(knows(dir.path(), "inside", "exit 1"))), nothing);
        assert_eq!(look(&mut early), ["      Failed inside"]);
        assert_eq!(look(&mut early), [""; 0]);
        for (name, is_new, says) in [("overtaken", true, None), ("outside", false, Some("      Failed outside"))] {
            early.expect(vec!["/a/program".into()]);
            early.built(&Built { is_from_outside: true, ..inside(&unit(knows(dir.path(), name, "exit 1"))) }, nothing);
            assert_eq!(look(&mut early), [""; 0], "it can have run the program from before");
            early.built(&Built { files: &unit("/a/program".into()), is_new, ..program() }, nothing);
            assert_eq!(look(&mut early), Vec::from_iter(says));
        }
    }

    #[test]
    fn one_that_has_to_stop_has_not_failed() {
        let dir = tempfile::tempdir().unwrap();
        let files = unit(knows(dir.path(), "a", &goes_on("a")));
        let mut early = early(1);
        stops_at_a_failure(&mut early, dir.path(), &["a"], &[]);
        early.built(&Built { is_from_outside: true, ..inside(&files) }, nothing);
        assert!(eventually(|| has(dir.path(), "a.runs")));
        // It may have run the one from before, so it stops and starts again.
        early.built(&program(), nothing);
        assert!(early.failing.places().is_empty());
    }

    #[test]
    fn whoever_may_have_run_an_older_program_starts_again() {
        for (is_from_outside, was_seen, memory, runs) in [
            (true, false, nothing as fn(&Launch) -> Memory, 2),
            (true, true, nothing, 1),
            (true, true, failure, 2),
            (false, false, nothing, 1),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let has_run = |times: usize| fs::read_to_string(dir.path().join("runs")).is_ok_and(|it| it.len() == times);
            let script = "printf x >> runs; sleep 300";
            let past = saw(dir.path(), was_seen.then_some(script).as_slice());
            let mut early = Early::new(1, &runner(Arc::new(past)));
            let files = unit(knows(dir.path(), "a", script));
            early.built(&Built { is_from_outside, ..inside(&files) }, memory);
            assert!(eventually(|| has_run(1)));
            early.built(&Built { is_new: false, ..program() }, nothing);
            assert!(!early.started[0].is_overtaken, "that one was there before");
            // One that can go on does so however many there are. The others would start again for each one, and here
            // nobody would know which of them has run.
            let programs = if runs == 1 { 2 } else { 1 };
            (0..programs).for_each(|_| early.built(&program(), nothing));
            assert!(eventually(|| has_run(runs)));
            let started = take(&mut early, &files[0], script).unwrap();
            assert_eq!(started.is_overtaken, is_from_outside && runs == 1);
        }
    }

    /// If not, it would run again for each program that is built after it has started.
    #[test]
    fn whoever_nobody_can_follow_waits_for_all_the_programs() {
        let dir = tempfile::tempdir().unwrap();
        let [one, other] = ["one", "other"].map(|it| dir.path().join(it));
        for (is_from_outside, was_seen, memory, starts_at_once) in [
            (true, false, nothing as fn(&Launch) -> Memory, false),
            (true, true, failure, false),
            (true, true, nothing, true),
            (false, false, nothing, true),
        ] {
            let past = saw(dir.path(), was_seen.then_some("true").as_slice());
            let mut early = Early::new(1, &runner(Arc::new(past)));
            early.expect(vec![one.clone(), other.clone()]);
            early.built(&Built { is_from_outside, ..inside(&unit(knows(dir.path(), "a", "true"))) }, memory);
            assert_eq!(early.started.len(), usize::from(starts_at_once));
            early.built(&Built { files: &unit(one.clone()), ..program() }, nothing);
            assert_eq!(early.started.len(), usize::from(starts_at_once), "there is one more to come");
            early.built(&Built { files: &unit(other.clone()), is_new: false, ..program() }, nothing);
            assert_eq!(early.started.len(), 1, "nobody had to build the last one again");
        }
    }

    #[test]
    fn nobody_waits_for_what_would_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let has_run = |times: usize| fs::read_to_string(dir.path().join("runs")).is_ok_and(|it| it.len() == times);
        let script = "printf x >> runs; sleep 300";
        let mut runner = Arc::into_inner(runner(Arc::new(saw(dir.path(), &[script])))).unwrap();
        runner.question.again = true;
        let mut early = Early::new(1, &Arc::new(runner));
        early.built(&Built { is_from_outside: true, ..inside(&unit(knows(dir.path(), "a", script))) }, nothing);
        assert!(eventually(|| has_run(1)));
        early.built(&program(), nothing);
        assert!(eventually(|| has_run(2)), "somebody has asked to run everything again");
    }

    #[test]
    fn whoever_is_told_where_a_program_is_waits_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let [above, tool, other] = ["above", "tool", "other"].map(|it| dir.path().join(it));
        let mut runs = launch(&above, "touch here");
        runs.variables.insert("CARGO_BIN_EXE_tool".into(), tool.clone().into());
        remember(&above, &runs, &keys());
        // What is there from the last time can be old, and only Cargo knows.
        fs::write(&tool, "").unwrap();
        for is_new in [true, false] {
            let mut early = early(1);
            early.built(&Built { is_from_outside: true, ..inside(&unit(above.clone())) }, nothing);
            early.built(&Built { files: &unit(other.clone()), ..program() }, nothing);
            assert!(early.started.is_empty() && early.waiting.len() == 1);
            early.built(&Built { files: &unit(tool.clone()), is_new, ..program() }, nothing);
            assert!(early.started.len() == 1 && !early.started[0].is_overtaken);
            assert!(eventually(|| early.started[0].task.state.load(Ordering::Acquire) == STARTED));
            assert!(early.take(keys().own(&runs).unwrap().finalize()).is_some());
        }
    }

    /// Cargo names every program of its package to a test, also one that needs a feature that nobody has asked for.
    #[test]
    fn nobody_waits_for_a_program_that_was_not_there_the_last_time_either() {
        let dir = tempfile::tempdir().unwrap();
        let [above, tool, other] = ["above", "tool", "other"].map(|it| dir.path().join(it));
        let mut runs = launch(&above, "touch here");
        let told = [("CARGO_BIN_EXE_tool", &tool), ("CARGO_BIN_EXE_other", &other)];
        runs.variables.extend(told.map(|(name, it)| (name.into(), it.into())));
        remember(&above, &runs, &keys());
        let mut early = early(1);
        early.expect(vec![other.clone()]);
        early.built(&Built { is_from_outside: true, ..inside(&unit(above)) }, nothing);
        assert!(early.started.is_empty(), "this one is still to come");
        early.built(&Built { files: &unit(other), ..program() }, nothing);
        assert!(eventually(|| dir.path().join("here").exists()));
        assert!(early.take(keys().own(&runs).unwrap().finalize()).is_some());
    }

    #[test]
    fn one_that_waits_for_its_turn_is_going_to_find_the_new_program() {
        let dir = tempfile::tempdir().unwrap();
        let mut early = Early::new(1, &runner(Arc::new(saw(dir.path(), &["true"]))));
        early.built(&inside(&unit(knows(dir.path(), "a", "touch here; sleep 300"))), nothing);
        assert!(eventually(|| dir.path().join("here").exists()));
        early.built(&Built { is_from_outside: true, ..inside(&unit(knows(dir.path(), "b", "true"))) }, nothing);
        early.built(&program(), nothing);
        assert_eq!(early.started.iter().map(|it| it.is_overtaken).collect::<Vec<_>>(), [false, false]);
    }

    #[test]
    fn what_was_overtaken_counts_if_everything_is_as_it_was() {
        let restless = PASSES.replace("test a", "test restless");
        for (says, has_passed, is_plain, counts) in [
            (PASSES, false, false, true),
            (&restless, false, false, false),
            (PASSES, false, true, false),
            // With the new program it has passed before, as when somebody undoes an edit.
            ("exit 1", true, false, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let script = format!("touch here; while [ ! -e built ]; do sleep 0.01; done; {says}");
            let past = Arc::new(saw(dir.path(), &[&script]));
            let runner = runner(past.clone());
            let mut early = Early::new(1, &runner);
            let files = unit(knows(dir.path(), "a", &script));
            early.built(&Built { is_from_outside: true, ..inside(&files) }, nothing);
            assert!(eventually(|| dir.path().join("here").exists()));
            early.built(&program(), nothing);
            let known = has_passed.then(|| (launch(&files[0], &script).args, Some(Vec::new())));
            past.0.lock().unwrap().extend(known);
            fs::write(dir.path().join("built"), "").unwrap();
            let started = take(&mut early, &files[0], &script).unwrap();
            let mut lines = 0;
            let said = started.follow(&runner, is_plain, &AtomicBool::new(false), &mut |_| lines += 1);
            assert_eq!((said.is_some(), lines > 0), (counts, counts), "{says}, {is_plain}");
        }
    }
}
