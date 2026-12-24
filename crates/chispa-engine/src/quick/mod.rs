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
//!   somewhere else. If somebody has [seen what it looks at](Past), all of that has to be the same.
//! - **Programs run at the same time**, and from the moment that they are built. They can disturb each other, so one
//!   that fails is run again alone before we believe it. One that passes thanks to another one is not noticed.
//! - **The examples in the documentation are compiled [together](examples)**. One that fails is compiled apart before we
//!   believe it. One that passes because it can use what is not stable is not noticed.

mod again;
mod apart;
mod asked;
mod build;
mod by_cargo;
mod dep_info;
mod early;
mod examples;
mod files;
mod folders;
mod keys;
mod launch;
mod lock;
mod make;
mod memory;
mod notes;
mod part;
mod past;
mod plan;
mod queue;
mod reason;
mod recipe;
mod tell;
mod unit;
mod watch;

use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::{io, thread};

use blake3::Hasher;

use crate::cargo::{self, Cargo, Heard};
use crate::{Action, Answer, Description, Done, Engine, Event, Finish, Question, Test};
use again::Lesson;
use build::{Build, Start};
use by_cargo::Did;
pub use by_cargo::helper;
use early::Early;
use files::Files;
use keys::Keys;
pub use launch::Launch;
use memory::Memory;
use past::{How, Runner};
pub use past::{Keep, Past};
use queue::{Job, Queue, Ran};
pub use reason::{NEWEST_CARGO, OLDEST_CARGO, Reason};

/// Somebody who hears why Cargo builds, each time that it has to.
type Observer = dyn Fn(&Reason) + Send + Sync;

/// Stock Rust, with the tests of every program at the same time and without those that nothing touched.
pub struct Quick {
    stock: Cargo,
    helper: PathBuf,
    past: Arc<dyn Past>,
    observer: Option<Box<Observer>>,
}

impl Quick {
    /// The name of this engine.
    pub const NAME: &str = "quick";

    /// `helper` is a program that calls [`helper`] before anything else.
    pub fn new(stock: Cargo, helper: PathBuf) -> Self {
        Self { stock, helper, past: Arc::new(()), observer: None }
    }

    /// The same one, but it also goes by what somebody knows of the test programs of other places.
    pub fn knowing(self, past: Arc<dyn Past>) -> Self {
        Self { past, ..self }
    }

    /// The same one, but somebody hears why Cargo has to build, each time that it does.
    pub fn observed(self, observer: impl Fn(&Reason) + Send + Sync + 'static) -> Self {
        Self { observer: Some(Box::new(observer)), ..self }
    }

    fn ask(&self, question: &Question, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> io::Result<Vec<Event>> {
        let slots = thread::available_parallelism().map_or(1, |it| it.get().div_ceil(2));
        let can_join = self.stock.describe(&question.dir).is_ok_and(|it| examples::can_join(&it.version));
        let runner = Arc::new(Runner { past: Arc::clone(&self.past), question: question.clone(), can_join });
        // How a program went the last time. If somebody has seen what it looks at, that says more than we know.
        let remembered = |launch: &Launch| {
            let mut memory = Memory::read(&memory_of(launch));
            memory.passed.take_if(|_| question.again || runner.has_seen(launch));
            memory
        };
        // While the compiler runs too, half of them.
        let mut early = Early::new(slots.div_ceil(2), &runner);
        // Before anybody reads a source, so that whatever changes later counts as an edit.
        let files = Files::read(&question.root);
        let (built, did) = self.build(question, &files, stop, &mut |heard| match heard {
            Heard::Line(line) | Heard::Diagnostic(line) => say(line),
            Heard::Built(it) => early.built(&it, remembered),
            Heard::Artifact(_) | Heard::Script(_) => {}
        })?;
        let lesson = did.map(|did| Lesson::new(question, did, &built));
        let built = match built {
            Build::Ready(built) => built,
            Build::Over(events) => {
                lesson.into_iter().for_each(|it| it.learn(&files));
                return Ok(events);
            }
        };

        let packages: Vec<_> = built.starts.iter().map(|it| package(&it.launch)).collect();
        let workspace = Workspace { root: &question.root, files: &files, packages };
        let mut keys = Keys::new(question);
        let programs = built.starts.into_iter().map(|Start { launch, name, title }| {
            early::remember(launch.made(), &launch, &keys.ours);
            let own_key = keys.own(&launch);
            // What started early counts only if it started like this.
            let started = own_key.as_ref().and_then(|key| early.take(key.finalize()));
            let key = own_key.and_then(|it| workspace.name(it, &package(&launch)));
            let (file, mut memory) = (memory_of(&launch), remembered(&launch));
            if question.doubtful.contains(&name) {
                memory.doubt();
            }
            let job = Job { name, title, launch, memory, started: Mutex::new(started) };
            Program { job, key, file }
        });
        let programs = programs.collect();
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
        };
        Ok(tests.into_iter().map(Event::Test).chain([Event::Done(done)]).collect())
    }

    /// Builds what a question needs. If Cargo had to do it, says also what it did.
    fn build(
        &self,
        question: &Question,
        files: &Files,
        stop: &AtomicBool,
        hear: &mut dyn FnMut(Heard),
    ) -> io::Result<(Build, Option<Did>)> {
        let reason = match again::build(question, files, stop, hear) {
            Ok(built) => return Ok((built, None)),
            Err(_) if stop.load(Ordering::Relaxed) => return Err(io::Error::other("it was stopped")),
            Err(reason) => reason,
        };
        self.observer.iter().for_each(|it| it(&reason));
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
        cargo::answer_as(self, &question.dir, || {
            if question.action != Action::Test {
                return vec![cargo::cannot_tell(format!("{} only runs tests", Self::NAME))];
            }
            self.ask(question, stop, say).unwrap_or_else(|error| vec![cargo::cannot_tell(error.to_string())])
        })
    }

    fn takes_wrapper(&self) -> bool {
        true
    }
}

/// The sources around the test programs.
struct Workspace<'a> {
    root: &'a Path,
    files: &'a Files,
    packages: Vec<PathBuf>,
}

impl Workspace<'_> {
    /// The name of a test program and of all that it depends on, if we know all of it. It starts with that of the
    /// program.
    fn name(&self, own_key: Hasher, package: &Path) -> Option<String> {
        let own = own_key.finalize();
        Some(format!("{own}{}", self.add_files(own_key, package)?.finalize()))
    }

    /// Adds to a key the files that the tests of a package may read, if we know them all.
    fn add_files(&self, mut key: Hasher, package: &Path) -> Option<Hasher> {
        let others: Vec<_> = self.packages.iter().map(PathBuf::as_path).filter(|it| *it != package).collect();
        self.files.add_to(&mut key, self.root, package, &others)?;
        Some(key)
    }
}

/// A test program, with what we know about it.
struct Program {
    job: Job,
    /// All that it depends on, as far as we look. Without it, it always runs.
    key: Option<String>,
    /// Where its memory is.
    file: PathBuf,
}

impl Program {
    /// The tests that passed the last time, if nothing has changed since.
    fn known(&self) -> Option<&[Test]> {
        let (key, tests) = self.job.memory.passed.as_ref()?;
        (Some(key) == self.key.as_ref()).then_some(tests)
    }
}

/// Runs what has to be run, and gives the tests in order, the exit code if anything failed, and the cost.
fn run(programs: Vec<Program>, queue: &Queue, say: &mut dyn FnMut(&str)) -> io::Result<(Vec<Test>, Option<i32>, f64)> {
    reused(programs.iter().filter_map(Program::known), "nothing has touched").iter().for_each(|it| say(it));
    let jobs: Vec<&Job> = programs.iter().filter(|it| it.known().is_none()).map(|it| &it.job).collect();
    let ran = queue.run(&jobs, say)?;
    if queue.stop.load(Ordering::Relaxed) {
        return Err(io::Error::other("it was stopped"));
    }
    let known = ran.iter().flatten().filter(|it| it.said.how == How::Known).map(|it| &it.said.tests[..]);
    reused(known, "would do the same as before").iter().for_each(|it| say(it));
    let mut ran = ran.into_iter();
    let (mut all, mut failure, mut cpu_seconds) = (Vec::new(), None, 0.0);
    let again = |tests: &[Test]| tests.iter().map(|it| Test { cached: true, ..it.clone() }).collect::<Vec<_>>();
    for program in &programs {
        if let Some(tests) = program.known() {
            all.extend(again(tests));
            continue;
        }
        let Some(Ran { said, alone }) = ran.next().flatten() else { continue };
        let key = program.key.clone().filter(|_| said.how != How::Restless);
        let memory = program.job.memory.after(key, &said.tests, said.passed, alone).lasting(said.took);
        // Not being able to remember only costs running it again.
        _ = memory.write(&program.file);
        cpu_seconds += said.cpu_seconds;
        all.extend(if said.how == How::Known { again(&said.tests) } else { said.tests });
        if !said.passed {
            say(&format!("error: test failed in {}", program.job.name));
            failure = Some(if queue.keep_going { 101 } else { said.exit_code.unwrap_or(101) });
            if !queue.keep_going {
                break;
            }
        }
    }
    Ok((all, failure, cpu_seconds))
}

/// What to say of the programs that did not have to run, given their tests.
fn reused<'a>(programs: impl Iterator<Item = &'a [Test]>, why: &str) -> Option<String> {
    let (tests, programs) = programs.fold((0, 0), |all, it| (all.0 + it.len(), all.1 + 1));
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
    let mut file = launch.made().as_os_str().to_owned();
    file.push(format!(".{}.chispa", &args.finalize().to_hex()[..16]));
    file.into()
}

fn package(launch: &Launch) -> PathBuf {
    launch.variable("CARGO_MANIFEST_DIR").map_or_else(|| launch.dir.clone(), PathBuf::from)
}

fn keep_going(question: &Question) -> bool {
    question.args.iter().take_while(|it| *it != "--").any(|it| it == "--no-fail-fast")
}
