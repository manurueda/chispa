//! Stock Rust, with the tests of every program at the same time and without those that nothing touched.
//!
//! [Cargo builds](by_cargo), and we remember how. If somebody edits a source after that, we do [the same again](again)
//! without it. What it does afterwards takes long in a workspace: it runs every test program, one after another, also
//! those that no edit can have changed. This engine takes over that part too.
//!
//! Its answers need to be confirmed, because of four shortcuts:
//!
//! - **After such an edit we say what has to be made again**, by what each thing was made of, and not Cargo.
//! - **A program that passed is not run again** while the program, its arguments, its variables and the
//!   files of its package are the same. A test can depend on more than that: the time, the network, a file
//!   somewhere else. If somebody has [seen what it looks at](Past), all of that has to be the same. If only the program
//!   is another one, that somebody may know which of its tests cannot reach anything that has changed. Then only the
//!   others run.
//! - **Programs run at the same time**, and from the moment that they are built. They can disturb each other, so the
//!   tests of one that fails run again alone before we believe it, and all of the program if they do not fail in the
//!   same way then. One that passes thanks to another one is not noticed. Nor is a test that was disturbed, if it needs
//!   others of its program and fails in the same place without them.
//! - **The examples in the documentation are compiled [together](examples)**. One that fails is compiled apart before
//!   we believe it. One that passes because it can use what is not stable is not noticed.

mod above;
mod again;
mod apart;
mod asked;
mod build;
mod by_cargo;
mod dates;
mod dep_info;
mod early;
mod examples;
mod failure;
mod files;
mod folders;
mod keys;
mod launch;
mod links;
mod lock;
mod make;
mod many;
mod memory;
mod metadata;
mod names;
mod noted;
mod notes;
mod part;
mod past;
mod plan;
mod profiles;
mod queue;
mod reason;
mod recipe;
mod tell;
mod unit;
mod watch;

use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::{io, thread};

use blake3::{Hash, Hasher};

use crate::cargo::{self, Cargo, Heard};
use crate::{Action, Answer, Description, Done, Engine, Event, Finish, Question, Test, options};
use again::Lesson;
use build::{Build, Start};
use by_cargo::Did;
pub use by_cargo::helper;
pub use dates::{forget_made, forget_made_with_others, forget_older};
use early::Early;
use files::{Files, Workspace};
use keys::Keys;
pub use launch::Launch;
pub use links::{Linked, Links};
pub use lock::{Lock, alone};
use memory::Memory;
pub use metadata::date_metadata;
use past::{How, Runner, Said};
pub use past::{Keep, Partly, Past};
pub use profiles::{asked_profiles, profiles};
use queue::{Job, Queue, Ran};
pub use reason::{NEWEST_CARGO, OLDEST_CARGO, Reason};

/// How a program ends when a test of it fails, and Cargo too.
const FAILED: i32 = 101;

/// Who knows which tests did not have to run. It is enough to say it once.
const WHICH: &str = " (`chispa explain` says which)";

/// Somebody who hears why Cargo builds, each time that it has to.
type Observer = dyn Fn(&Reason) + Send + Sync;

/// Stock Rust, with the tests of every program at the same time and without those that nothing touched.
pub struct Quick {
    stock: Arc<Cargo>,
    helper: PathBuf,
    past: Arc<dyn Past>,
    links: Arc<dyn Links>,
    observer: Option<Box<Observer>>,
}

impl Quick {
    /// The name of this engine.
    pub const NAME: &str = "quick";

    /// `helper` is a program that calls [`helper`] before anything else.
    pub fn new(stock: Cargo, helper: PathBuf) -> Self {
        Self { stock: Arc::new(stock), helper, past: Arc::new(()), links: Arc::new(()), observer: None }
    }

    /// The same one, but it also goes by what somebody knows of the test programs of other places.
    pub fn knowing(self, past: Arc<dyn Past>) -> Self {
        Self { past, ..self }
    }

    /// The same one, but somebody links here the programs above an edit, if they can.
    pub fn linking(self, links: Arc<dyn Links>) -> Self {
        Self { links, ..self }
    }

    /// The same one, but somebody hears why Cargo has to build, each time that it does.
    pub fn observed(self, observer: impl Fn(&Reason) + Send + Sync + 'static) -> Self {
        Self { observer: Some(Box::new(observer)), ..self }
    }

    fn runner(&self, question: &Question) -> Runner {
        let (stock, dir) = (Arc::clone(&self.stock), question.dir.clone());
        let can_join = move || stock.describe(&dir).is_ok_and(|it| examples::can_join(&it.version));
        let can_join = LazyLock::new(Box::new(can_join) as Box<dyn FnOnce() -> bool + Send>);
        Runner { past: Arc::clone(&self.past), question: question.clone(), can_join }
    }

    /// If Cargo has to build, leaves in `why` the reason.
    fn ask(
        &self,
        question: &Question,
        stop: &AtomicBool,
        say: &mut dyn FnMut(&str),
        why: &mut Option<Reason>,
    ) -> io::Result<Vec<Event>> {
        let slots = many::processors().div_ceil(2);
        let runner = Arc::new(self.runner(question));
        // So that whoever has examples does not have to wait for it either.
        thread::spawn({
            let runner = Arc::clone(&runner);
            move || _ = LazyLock::force(&runner.can_join)
        });
        // How a program went the last time, unless somebody knows better.
        let remembered = |launch: &Launch| {
            let mut memory = Memory::read(&memory_of(launch));
            if memory.passed.is_some() && runner.knows_better(launch, &memory) {
                memory.passed = None;
            }
            memory
        };
        // While the compiler runs too, half of them.
        let mut early = Early::new(slots.div_ceil(2), &runner);
        // Whoever only builds the tests may have a reason not to run them, not even for a moment.
        let only_builds = options::has(&question.args, "--no-run");
        // Before Cargo makes anything, so that nobody goes by this once that has to be made again.
        let plan = asked::file(question);
        // Before anybody reads a source, so that whatever changes later counts as an edit.
        let files = Files::read(&question.root);
        let (built, did) = self.build(question, &plan, &files, stop, why, &mut |heard| {
            match heard {
                Heard::Line(line) | Heard::Diagnostic(line) => say(line),
                _ if only_builds => {}
                Heard::Programs(all) => early.expect(all),
                Heard::Order(all) => {
                    early.asks(&all);
                    if !keep_going(question) {
                        early.stops_at_a_failure(&all, |it| Memory::read(&memory_of(it)).has_failed());
                    }
                }
                Heard::Built(it) => early.built(&it, remembered),
                Heard::Artifact(_) | Heard::Script(_) | Heard::Nothing => {}
            }
            early.look(say);
        })?;
        let lesson = did.map(|did| Lesson::new(question, plan.ok(), did, &built));
        let built = match built {
            Build::Ready(built) => built,
            Build::Over(events) => {
                lesson.into_iter().for_each(|it| it.learn(&files));
                return Ok(events);
            }
        };

        let packages = built.starts.iter().map(|it| package(&it.launch)).collect();
        let workspace = Workspace::new(&question.root, &files, packages);
        let keys = Keys::new(question);
        let mut programs = many::each(built.starts.into_iter(), |Start { launch, name, title, rerun, untold }| {
            early::remember(launch.made(), &launch, &keys);
            let own_key = keys.own(&launch);
            let own = own_key.as_ref().map(Hasher::finalize);
            let key = own_key.and_then(|it| workspace.name(it, &package(&launch), untold));
            let (file, mut memory) = (memory_of(&launch), remembered(&launch));
            if question.doubtful.contains(&name) {
                memory.doubt();
            }
            let job = Job { name, title, launch, key, memory, started: Mutex::new(None) };
            Program { job, own, file, rerun }
        });
        // What started early counts only if it started like this.
        programs.iter_mut().for_each(|it| it.job.started = Mutex::new(it.own.and_then(|own| early.take(own))));
        // Those that nobody asked for in the end stop here.
        drop(early);
        let queue = Queue { runner: &runner, slots, keep_going: keep_going(question), stop };
        let (tests, failure, cpu_seconds) = thread::scope(|scope| {
            // Nobody waits for this while there are tests to run.
            scope.spawn(|| lesson.map(|it| it.learn(&files)));
            run(programs, &queue, say)
        })?;
        let done = Done {
            result: if failure.is_none() { Finish::Passed } else { Finish::Failed },
            tests: tests.len(),
            cpu_seconds: built.cpu_seconds + cpu_seconds,
            exit_code: Some(failure.unwrap_or(0)),
            warnings: built.warnings,
            note: None,
        };
        Ok(tests.into_iter().map(Event::Test).chain([Event::Done(done)]).collect())
    }

    /// Builds what a question needs, by the `plan` in this file. If Cargo had to do it, says also what it did, and
    /// leaves the reason in `why`.
    fn build(
        &self,
        question: &Question,
        plan: &Result<PathBuf, Reason>,
        files: &Files,
        stop: &AtomicBool,
        why: &mut Option<Reason>,
        hear: &mut dyn FnMut(Heard),
    ) -> io::Result<(Build, Option<Did>)> {
        let known = |file: &PathBuf| again::build(question, file, files, &*self.links, stop, hear);
        let reason = match plan.as_ref().map_err(Clone::clone).and_then(known) {
            Ok(built) => return Ok((built, None)),
            Err(_) if stop.load(Ordering::Relaxed) => return Err(io::Error::other("it was stopped")),
            Err(reason) => reason,
        };
        self.observer.iter().for_each(|it| it(&reason));
        *why = Some(reason);
        if let Some(target) = &question.target_dir {
            date_metadata(target);
            let (all, asked) = (profiles(target), asked_profiles(&question.args, None));
            // Another Cargo may be building this too, with the files of before. What it makes comes later, and then
            // nobody could tell. Ours would wait for it anyway.
            let ours: Vec<_> = all.iter().filter(|it| asked.iter().any(|name| it.ends_with(name))).cloned().collect();
            let _alone = alone(&ours, stop, &mut |line| hear(Heard::Line(line)));
            // Nobody has asked Git here, so all of them count.
            dates::forget(&question.root, &all, files.packages(), files.older(), &[]);
        }
        let (built, did) = by_cargo::build(&self.helper, question, stop, hear)?;
        Ok((built, Some(did)))
    }
}

impl Engine for Quick {
    fn describe(&self, dir: &Path) -> Result<Description, String> {
        let stock = self.stock.describe(dir)?;
        let version = format!("{} with chispa {}", stock.version, env!("CARGO_PKG_VERSION"));
        Ok(Description { engine: Self::NAME.into(), version, ..stock })
    }

    fn answer(&self, question: &Question, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Answer {
        let mut why = None;
        let answer = cargo::answer_as(self, &question.dir, || {
            if question.action != Action::Test {
                return vec![cargo::cannot_tell(format!("{} only runs tests", Self::NAME))];
            }
            let events = self.ask(question, stop, say, &mut why);
            events.unwrap_or_else(|error| vec![cargo::cannot_tell(error.to_string())])
        });
        // Answers are kept, and nothing that is kept says where a worktree is.
        let here = format!("{}/", question.root.display());
        let note = why.map(|it| format!("Cargo had to build, because {it}").replace(&here, ""));
        Answer { note, ..answer }
    }

    fn takes_wrapper(&self) -> bool {
        true
    }
}

/// A test program, with what we know about it.
struct Program {
    job: Job,
    /// The name of the program and of what it was built from, as the build left them.
    own: Option<Hash>,
    /// Where its memory is.
    file: PathBuf,
    /// What to give Cargo so that it runs only this one.
    rerun: String,
}

impl Program {
    /// The tests that passed the last time, if nothing has changed since.
    fn known(&self) -> Option<&[Test]> {
        let (key, tests) = self.job.memory.passed.as_ref()?;
        (Some(key) == self.job.key.as_ref()).then_some(tests)
    }

    /// Whether all that is still what the build left. A plain Cargo can build in the same directory, or empty it, and
    /// what it is making again is not there for a while. So a failure means nothing if this is not so.
    fn is_as_built(&self, question: &Question) -> bool {
        self.own.is_some() && self.own == Keys::new(question).own(&self.job.launch).map(|it| it.finalize())
    }

    /// What Cargo says of one that has failed. A test says by itself why it fails, but one that takes its program with
    /// it does not.
    fn failure(&self, status: ExitStatus) -> String {
        let launch = &self.job.launch;
        let what = if launch.is_documentation() { "doctest" } else { "test" };
        let failed = format!("error: {what} failed, to rerun pass `{}`", self.rerun);
        if status.code() == Some(FAILED) {
            return failed;
        }
        let program = launch.program.display();
        format!("{failed}\n\nCaused by:\n  process didn't exit successfully: `{program}` ({status})\n")
    }
}

/// Runs what has to be run, and gives the tests in order, the exit code if anything failed, and the cost.
fn run(programs: Vec<Program>, queue: &Queue, say: &mut dyn FnMut(&str)) -> io::Result<(Vec<Test>, Option<i32>, f64)> {
    let mut which = WHICH;
    let mut tell = |it: String, say: &mut dyn FnMut(&str)| say(&format!("{it}{}", std::mem::take(&mut which)));
    let known = programs.iter().filter_map(Program::known).map(<[_]>::len);
    reused(known, "nothing has touched").into_iter().for_each(|it| tell(it, say));
    let jobs: Vec<&Job> = programs.iter().filter(|it| it.known().is_none()).map(|it| &it.job).collect();
    let ran = queue.run(&jobs, say)?;
    if queue.stop.load(Ordering::Relaxed) {
        return Err(io::Error::other("it was stopped"));
    }
    let whole = "would do the same as before";
    for (is_whole, why) in [(true, whole), (false, "only ran the tests that reach what has changed")] {
        let said = ran.iter().flatten().map(|it| &it.said).filter(|it| it.is_remembered());
        let said = said.filter(|it| (it.how == How::Known) == is_whole);
        reused(said.map(Said::remembered), why).into_iter().for_each(|it| tell(it, say));
    }
    let mut ran = ran.into_iter();
    let (mut all, mut failure, mut cpu_seconds) = (Vec::new(), None, 0.0);
    let again = |tests: &[Test]| tests.iter().map(|it| Test { cached: true, ..it.clone() }).collect::<Vec<_>>();
    for program in &programs {
        if let Some(tests) = program.known() {
            all.extend(again(tests));
            continue;
        }
        let Some(Ran { said, alone }) = ran.next().flatten() else { continue };
        let key = program.job.key.clone().filter(|_| said.how != How::Restless);
        let memory = program.job.memory.after(key, &said.tests, said.passed, alone).lasting(said.took);
        // Not being able to remember only costs running it again.
        _ = memory.write(&program.file);
        cpu_seconds += said.cpu_seconds;
        all.extend(if said.how == How::Known { again(&said.tests) } else { said.tests });
        if !said.passed {
            if !program.is_as_built(&queue.runner.question) {
                return Err(io::Error::other("somebody else has built in the same directory meanwhile"));
            }
            for line in program.failure(said.status).lines() {
                say(line);
            }
            failure = Some(if queue.keep_going { FAILED } else { said.status.code().unwrap_or(FAILED) });
            if !queue.keep_going {
                break;
            }
        }
    }
    Ok((all, failure, cpu_seconds))
}

/// What to say of the programs that did not have to run, or not whole, given how many tests did not.
fn reused(programs: impl Iterator<Item = usize>, why: &str) -> Option<String> {
    let (tests, programs) = programs.fold((0, 0), |all, it| (all.0 + it, all.1 + 1));
    let said =
        || format!("      Reused {} from {} that {why}", count(tests, "result"), count(programs, "test program"));
    (programs > 0).then(said)
}

/// `1 result`, `2 results`
fn count(many: usize, what: &str) -> String {
    format!("{many} {what}{}", if many == 1 { "" } else { "s" })
}

/// Where we remember what happened the last time that this was started with these arguments.
fn memory_of(launch: &Launch) -> PathBuf {
    let args = launch.args.iter().fold(Hasher::new(), |mut all, arg| {
        all.update(arg.as_bytes()).update(&[0]);
        all
    });
    notes::about(launch.made(), "memory").join(notes::hash(&args))
}

fn package(launch: &Launch) -> PathBuf {
    launch.variable("CARGO_MANIFEST_DIR").map_or_else(|| launch.dir.clone(), PathBuf::from)
}

fn keep_going(question: &Question) -> bool {
    options::has(&question.args, "--no-fail-fast")
}
