//! Test programs that start as soon as they are built, while Cargo is still building others.
//!
//! Cargo only says how to start them when it has built everything. Until then we go by what it said the last time that
//! somebody told the tests the same. If in the end it says something else, or a library that they need is another one,
//! what ran early does not count.
//!
//! A test that sees its package from outside may run any program of the workspace. Cargo tells it where those of its own
//! package are, and it waits until those are there. If another one is built after it has started, it goes on as long as
//! somebody can say in the end whether it has looked at it. If nobody can, it starts again.
//!
//! On macOS there is more to gain than the time of the tests: the system looks through each new program before it runs
//! for the first time, one after another, and this way that queue moves while there is something else to wait for.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use std::{io, thread};

use blake3::Hash;

use super::folders;
use super::keys::Keys;
use super::launch::{Launch, Variables};
use super::memory::Memory;
use super::past::{How, Runner, Said};
use crate::cargo::Built;

/// Next to what a launch is about, how it was the last time.
const REMEMBERED: &str = "launch";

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
    keys: Keys,
    started: Vec<Started>,
}

/// Something that can start before Cargo asks for it.
#[derive(Clone)]
struct Candidate {
    launch: Launch,
    /// How it went the last time.
    memory: Memory,
    /// Then it may run any program of the workspace.
    is_from_outside: bool,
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
}

enum News {
    Line(String),
    Ended(io::Result<Said>),
}

impl Early {
    /// Up to so many at the same time.
    pub fn new(slots: usize, runner: &Arc<Runner>) -> Self {
        let (tasks, receiver) = mpsc::channel::<Arc<Task>>();
        let receiver = Arc::new(Mutex::new(receiver));
        for _ in 0..slots.max(1) {
            let (receiver, runner) = (Arc::clone(&receiver), Arc::clone(runner));
            // It ends by itself when there cannot be more tasks. Whoever has started one takes care of it.
            thread::spawn(move || {
                loop {
                    let task = receiver.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok(task) = task else { break };
                    task.run(&runner);
                }
            });
        }
        let (runner, keys) = (Arc::clone(runner), Keys::new(&runner.question));
        Self { runner, tasks, waiting: Vec::new(), programs: HashSet::new(), keys, started: Vec::new() }
    }

    /// Something is there. If it is new and we know how it is tested, that starts as soon as it can. `memory` says how
    /// something went the last time, and what others disturb does not start while the compiler runs.
    pub fn built(&mut self, it: &Built, memory: impl Fn(&Launch) -> Memory) {
        if it.is_program {
            self.programs.extend(it.files.iter().cloned());
        }
        if it.is_program && it.is_new {
            self.overtake();
        }
        let known = it.files.iter().filter(|_| it.is_new).filter_map(|file| remembered(file, &self.keys));
        let known = known.map(|launch| (memory(&launch), launch));
        self.waiting.extend(known.filter(|(memory, _)| !memory.is_alone()).map(|(memory, launch)| Candidate {
            launch,
            memory,
            is_from_outside: it.is_from_outside,
        }));
        let Self { waiting, programs, keys, .. } = self;
        let has_programs = |launch: &Launch, ours: &Variables| {
            let mut told = launch.programs().filter(|it| ours.get(it.0) != Some(it.1));
            told.all(|it| programs.contains(Path::new(it.1)))
        };
        let is_ready = |it: &mut Candidate| has_programs(&it.launch, &keys.ours) && has_libraries(&it.launch, keys);
        let ready: Vec<_> = waiting.extract_if(.., is_ready).collect();
        ready.into_iter().for_each(|it| self.start(it));
    }

    /// Somebody has built a program. Whoever is running may have run the one from before.
    fn overtake(&mut self) {
        let Self { runner, started, waiting, .. } = self;
        let again = started.extract_if(.., |it| it.may_have_run_others() && !it.can_go_on(runner));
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
fn has_libraries(launch: &Launch, keys: &mut Keys) -> bool {
    launch.libraries().all(Path::exists) && folders::needed(launch).all(|it| keys.folders.code(it).is_some())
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

    fn run(&self, runner: &Runner) {
        let send = self.send.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some(send) = send.filter(|_| self.moves_on(STARTED)) else { return };
        // Whoever listens may be gone, and then it has been told to stop.
        let line = &mut |line: &str| _ = send.send(News::Line(line.into()));
        let said = runner.run(&self.candidate.launch, self.candidate.is_plain(), &self.stop, line);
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
            Ok(said) if is_plain && (self.is_overtaken || said.how == How::Known) => false,
            Ok(said) if self.is_overtaken => said.passed && runner.holds(&self.task.candidate.launch),
            _ => true,
        };
        counts.then(|| {
            lines.iter().for_each(|it| line(it));
            said
        })
    }

    /// Whether it is running, or has run, and so may have run other programs of the workspace. One that has to wait for
    /// its turn is going to find all those that are there now.
    fn may_have_run_others(&self) -> bool {
        self.task.candidate.is_from_outside && self.task.state.load(Ordering::Acquire) == STARTED
    }

    /// Whether somebody can say in the end if a program that is new now matters to it.
    fn can_go_on(&self, runner: &Runner) -> bool {
        let candidate = &self.task.candidate;
        self.is_overtaken || !(candidate.is_plain() || runner.question.again) && runner.has_seen(&candidate.launch)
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

/// How something was started the last time for the same tests, with the variables as they are now. If the note came
/// with a copy of another place, it is about what is there.
fn remembered(file: &Path, keys: &Keys) -> Option<Launch> {
    Launch::read(&beside(file, keys), keys.ours.clone()).filter(|it| it.made() == file)
}

/// Remembers how something is started. Not being able to only means that it will not start early.
pub(super) fn remember(file: &Path, launch: &Launch, keys: &Keys) {
    if remembered(file, keys).as_ref() != Some(launch) {
        _ = launch.write(&beside(file, keys), &keys.ours);
    }
}

/// There is one for each thing that somebody tells the tests. Those that are ignored do not start by themselves because
/// somebody asked for them once.
fn beside(file: &Path, keys: &Keys) -> PathBuf {
    let mut name: OsString = file.into();
    name.push(format!(".{REMEMBERED}-{}.chispa", &keys.told.to_hex()[..16]));
    name.into()
}

/// For the tests of whoever starts something early.
#[cfg(test)]
pub(super) mod testing {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// The same launch, as if this file were the program. It starts the other one.
    pub fn about(file: &Path, launch: Launch) -> Launch {
        if !file.exists() {
            fs::write(file, format!("#!/bin/sh\nexec {} \"$@\"\n", launch.program.display())).unwrap();
            fs::set_permissions(file, Permissions::from_mode(0o755)).unwrap();
        }
        Launch { program: file.into(), ..launch }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Instant;

    use super::super::asked;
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
        Built { files, is_new: true, is_program: false, is_from_outside: false }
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

    #[test]
    fn what_somebody_asked_for_another_day_does_not_start() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a");
        for (told, starts) in [(["--", "--ignored"], false), (["-p", "leaf"], true)] {
            let mut keys = keys();
            keys.told = asked::told(&told.map(Into::into));
            remember(&file, &launch(&file, "true"), &keys);
            let mut early = early(1);
            early.built(&inside(std::slice::from_ref(&file)), nothing);
            assert_eq!(early.started.len(), usize::from(starts), "{told:?}");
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
        let script = "touch here; sleep 1; touch survived";
        let mut early = early(1);
        early.built(&inside(&unit(knows(dir.path(), "a", script))), nothing);
        assert!(eventually(|| dir.path().join("here").exists()));
        let begin = Instant::now();
        drop(early);
        assert!(begin.elapsed() < Duration::from_millis(900), "it is stopped, and not waited for");
        thread::sleep(Duration::from_millis(1200));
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
            // Once more changes nothing, because somebody knows already that it can go on.
            (0..2).for_each(|_| early.built(&program(), nothing));
            assert!(eventually(|| has_run(runs)));
            let started = take(&mut early, &files[0], script).unwrap();
            assert_eq!(started.is_overtaken, is_from_outside && runs == 1);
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
