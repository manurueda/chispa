//! Our place among all the builds of the machine, which together run no more compilers than it has room for.
//!
//! Nothing that goes wrong here is an error: without a turn, the compiler runs as it would without us.

use std::ffi::OsStr;
use std::os::unix::process::parent_id;
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{io, mem, thread};

use chispa_permits::{Capacity, Peaks, Permit, Permits, Priority, Request, Turn as Answer};
use chispa_process::Ended;
use chispa_store::{Digest, Flight};

use crate::cache::Cache;
use crate::inputs::Environment;
use crate::journal::Waited;
use crate::stamp::Moment;
use crate::{family, sys};

/// The variable that says how urgent the work of a build is: `answer`, `awaited` or `background`.
pub const PRIORITY_VARIABLE: &str = "CHISPA_PRIORITY";

/// What always stays free for whatever does not ask, in bytes. A guess: a browser and an editor.
const SET_ASIDE: u64 = 4 << 30;

/// What a command line without the name of a crate counts as.
const UNKNOWN: &str = "something else";

/// What decides how much memory a compile of some crate takes. In what Cargo says, each of these is a word of its own.
const WEIGHTY: [&str; 5] = ["--emit=", "--test", "debuginfo=", "lto", "opt-level="];

/// How often to look whether somebody still wants the result.
const LOOK: Duration = Duration::from_secs(1);

/// The same while there is something of ours that writes where the next build does, or somebody waits for us to end.
const LOOK_CLOSELY: Duration = Duration::from_millis(50);

/// Whoever starts a program has this in the meantime, so that nobody ends us without knowing about that one.
static STARTING: Mutex<()> = Mutex::new(());

/// The permits of everybody who uses the cache in this directory.
pub fn permits(cache: &Path) -> io::Result<Permits> {
    Ok(Permits::new(cache.join("permits"), room()?))
}

/// What there is on this machine for all the builds together.
pub fn room() -> io::Result<Capacity> {
    Capacity::here(SET_ASIDE)
}

/// The memory that their work took the last times.
pub fn peaks(cache: &Path) -> Peaks {
    Peaks::new(cache.join("peaks"))
}

/// The build that we work for.
#[derive(Debug)]
pub(crate) struct Build<'a> {
    cache: PathBuf,
    above: Above,
    /// What tells a thread that builds in here that nobody wants what it does any more.
    stop: Option<&'a AtomicBool>,
    pub priority: Priority,
    /// The package that Cargo compiles.
    package: String,
    waited: Mutex<Waited>,
}

/// Who wants what we do.
#[derive(Debug, Clone, Copy)]
struct Above {
    /// Whoever has started us, which is almost always Cargo, or this process if a thread of it is the one that works.
    parent: u32,
    /// The Cargo that has started them, if there is another program between. One that takes the place of rustc too,
    /// has us start after it, and stays there when Cargo goes.
    cargo: Option<u32>,
}

/// Leave to run one compiler.
#[derive(Debug)]
pub(crate) struct Turn {
    permit: Permit,
    /// Whether it took a while, in which others may have done the same work.
    pub had_to_wait: bool,
    job: String,
    peaks: Peaks,
}

impl<'a> Build<'a> {
    pub fn new(cache: &Path, environment: &Environment) -> Self {
        let said = environment.get(PRIORITY_VARIABLE).map(String::as_str);
        let priority = Priority::ALL.into_iter().find(|it| said == Some(it.name())).unwrap_or(Priority::Answer);
        let package = environment.get("CARGO_PKG_NAME").cloned().unwrap_or_default();
        Self { cache: cache.into(), above: Above::us(), stop: None, priority, package, waited: Mutex::default() }
    }

    /// The same for a thread of whoever builds, which goes on until `stop` says that nobody wants the result.
    pub fn in_thread(cache: &Path, environment: &Environment, stop: &'a AtomicBool) -> Self {
        let above = Above { parent: process::id(), cargo: None };
        Self { above, stop: Some(stop), ..Self::new(cache, environment) }
    }

    /// The right to be the only one of all builds doing something. Nothing if we lost our patience.
    pub fn flight(&self, cache: &Cache, what: Digest) -> Option<Flight> {
        self.count(|it| &mut it.for_the_same, || cache.flight(what, self.priority))
    }

    /// When it started, if the system says so.
    pub fn started(&self) -> Option<Moment> {
        sys::started(self.above.build()).map(Moment::from)
    }

    /// Waits until there is room for one more compiler. Nothing if we cannot tell.
    ///
    /// Whoever has a turn must not wait for others, because they may be waiting for one.
    pub fn turn(&self, compiler: &Path, args: &[impl AsRef<str>]) -> Option<Turn> {
        let (job, peaks) = (self.job(compiler, args), peaks(&self.cache));
        let request = Request {
            name: name(args).into(),
            client: self.above.build(),
            cores: 1,
            bytes: peaks.expected(&job),
            priority: self.priority,
        };
        let answer = permits(&self.cache).ok()?.ask(request, Duration::ZERO).ok()?;
        let had_to_wait = matches!(answer, Answer::NotYet(_));
        let is_over = || {
            // Others need the room.
            self.end_if_unwanted();
            !self.is_wanted()
        };
        let look = if self.stop.is_some() { LOOK_CLOSELY } else { LOOK };
        let permit = self.count(|it| &mut it.for_a_turn, || answer.unless(look, is_over)).ok()??;
        if had_to_wait {
            // The one before us may have ended because the Cargo of both is gone, and we have not looked since.
            self.end_if_unwanted();
        }
        Some(Turn { permit, had_to_wait, job, peaks })
    }

    /// How long we have waited for others since somebody asked this the last time.
    pub fn waited(&self) -> Waited {
        mem::take(&mut *self.waited.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Does something that waits for others, and counts how long that takes.
    fn count<T>(&self, of: impl FnOnce(&mut Waited) -> &mut u64, wait: impl FnOnce() -> T) -> T {
        let started = Instant::now();
        let done = wait();
        let mut waited = self.waited.lock().unwrap_or_else(PoisonError::into_inner);
        *of(&mut waited) += started.elapsed().as_millis() as u64;
        done
    }

    /// What a program goes by for as long as nobody knows how much memory it takes to link it.
    pub fn unknown_program(&self, compiler: &Path, args: &[impl AsRef<str>]) -> Option<Digest> {
        let job = self.job(compiler, args);
        let is_unknown = is_program(args) && peaks(&self.cache).expected(&job).is_none();
        is_unknown.then(|| Digest::of(job.as_bytes()))
    }

    /// The work that a command line asks for, for whoever wants to know how much memory it takes. To check a crate and
    /// to link its tests go by the same name, and need very different amounts. And in one build many packages have a
    /// program with the same name: `build_script_build`, or `integration`.
    fn job(&self, compiler: &Path, args: &[impl AsRef<str>]) -> String {
        let compiler = compiler.file_name().and_then(OsStr::to_str);
        let weighty = args.iter().map(AsRef::as_ref).filter(|arg| WEIGHTY.iter().any(|it| arg.starts_with(it)));
        [self.package.as_str(), name(args)].into_iter().chain(compiler).chain(weighty).collect::<Vec<_>>().join(" ")
    }

    /// Whether the Cargo that started us is still there. If it is not, nobody wants what we do, and the next build may
    /// be writing in the same places.
    pub fn is_wanted(&self) -> bool {
        self.stop.map_or_else(|| self.above.is_there(), |it| !it.load(Ordering::Relaxed))
    }

    /// Ends this process if nobody wants what it does. If it is only a thread of it, the process has more to do.
    pub fn end_if_unwanted(&self) {
        if self.stop.is_none() && !self.is_wanted() {
            process::exit(1);
        }
    }

    /// From now on, ends this process as soon as nobody wants what it does, with all that it has started.
    pub fn end_when_unwanted(&self) -> io::Result<()> {
        let above = self.above;
        // On a Mac, the first process of the system is never a Cargo. Ours was gone before we were here.
        if cfg!(target_os = "macos") && above.parent == 1 {
            process::exit(1);
        }
        self.end_if_unwanted();
        family::adopt();
        let look = move || {
            while above.is_there() {
                thread::sleep(LOOK_CLOSELY);
            }
            end_all();
        };
        thread::Builder::new().spawn(look).map(|_| ())
    }

    /// Ends this process if nobody wants what it does, with all that it has started. For whoever has called
    /// [`Self::end_when_unwanted`] and may see it before that thread does.
    pub fn end_all_if_unwanted(&self) {
        if self.stop.is_none() && !self.is_wanted() {
            end_all();
        }
    }

    /// Starts a program that goes with us when nobody wants what we do.
    pub fn start(&self, command: &mut Command) -> io::Result<Child> {
        start(command)
    }

    /// Waits for one of those. If it ends because nobody wants what we do, we end here too: it has not failed, and
    /// nobody may remember that it did.
    pub fn wait(&self, program: Child) -> io::Result<Ended> {
        let ended = chispa_process::wait(program);
        // Whoever ends us has this until we are gone.
        drop(STARTING.lock());
        ended
    }
}

impl Above {
    fn us() -> Self {
        let is_cargo = |name: &str| name == "cargo";
        let parent = parent_id();
        let theirs = sys::about(parent).filter(|(name, _)| !is_cargo(name)).map(|(_, theirs)| theirs);
        let cargo = theirs.filter(|it| sys::about(*it).is_some_and(|(name, _)| is_cargo(&name)));
        Self { parent, cargo }
    }

    /// The number of the build.
    fn build(self) -> u32 {
        self.cargo.unwrap_or(self.parent)
    }

    /// Whether they are still there. When a program goes, what it has started is somebody else's.
    ///
    /// If Cargo was gone before we looked for the first time, that one looks as if it had started us. But Cargo reads
    /// all that we say, and then nobody does.
    fn is_there(self) -> bool {
        let is_theirs = |cargo| sys::about(self.parent).is_some_and(|(_, parent)| parent == cargo);
        let is_ours = parent_id() == self.parent && self.cargo.is_none_or(is_theirs);
        is_ours && !sys::is_unheard(&io::stderr())
    }
}

impl Turn {
    /// Lets the compiler use as many threads as it may.
    pub fn limit(&self, compiler: &mut Command) {
        let _ = self.permit.limit(compiler);
    }

    /// The compiler has ended, and we remember the memory that it took for the next time.
    pub fn end(self, status: ExitStatus, memory: u64) {
        let _ = self.permit.remember(&self.peaks, &self.job, memory, status.success());
    }
}

/// Ends this process with all that it has started. If two threads come here, the second one waits until we are gone.
fn end_all() -> ! {
    let _nobody_starts = STARTING.lock();
    family::end(process::id());
    process::exit(1)
}

/// Starts a program, unless somebody is [ending](Build::end_when_unwanted) all that we have started.
pub(crate) fn start(command: &mut Command) -> io::Result<Child> {
    let _starting = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
    command.spawn()
}

/// The name of the crate that a command line is about.
pub(crate) fn name(args: &[impl AsRef<str>]) -> &str {
    value(args, "--crate-name").unwrap_or(UNKNOWN)
}

/// What comes after an option, which Cargo writes as another word.
pub(crate) fn value<'a>(args: &'a [impl AsRef<str>], option: &str) -> Option<&'a str> {
    args.iter().map(AsRef::as_ref).skip_while(|it| *it != option).nth(1)
}

/// Whether Cargo wants something that has to be linked. Of a library it wants the metadata too.
fn is_program(args: &[impl AsRef<str>]) -> bool {
    args.iter().any(|it| it.as_ref() == "--emit=dep-info,link")
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    const LIBRARY: &str = "--crate-name leaf --emit=dep-info,metadata,link -C opt-level=3 -C metadata=1";

    fn build(cache: &Path, priority: &str) -> Build<'static> {
        Build::new(cache, &[(PRIORITY_VARIABLE.to_owned(), priority.to_owned())].into())
    }

    fn turn(build: &Build, compiler: &str, line: &str) -> Option<Turn> {
        build.turn(Path::new(compiler), &line.split(' ').collect::<Vec<_>>())
    }

    #[test]
    fn a_turn_says_whose_it_is_and_how_urgent() {
        let dir = tempfile::tempdir().unwrap();
        let cache = &dir.path().join("cache");
        for (said, priority) in [
            ("answer", Priority::Answer),
            ("awaited", Priority::Awaited),
            ("background", Priority::Background),
            ("whatever", Priority::Answer),
        ] {
            let turn = turn(&build(cache, said), "rustc", LIBRARY).unwrap();
            let claims = permits(cache).unwrap().claims().unwrap();
            let [claim] = claims.as_slice() else { panic!("{claims:?}") };
            assert_eq!((claim.name.as_str(), claim.client, claim.cores), ("leaf", parent_id(), 1));
            assert_eq!((claim.priority, claim.is_held(), turn.had_to_wait), (priority, true, false));
        }
        assert_eq!(Build::new(cache, &Environment::new()).priority, Priority::Answer);
    }

    #[test]
    fn it_says_for_how_long_it_has_waited_since_the_last_time() {
        let dir = tempfile::tempdir().unwrap();
        let build = build(dir.path(), "answer");
        let all =
            Request { name: "all".into(), client: parent_id(), cores: u32::MAX, bytes: None, priority: build.priority };
        let Ok(Answer::Now(all)) = permits(dir.path()).unwrap().ask(all, Duration::ZERO) else { panic!("it is empty") };
        thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(Duration::from_millis(200));
                drop(all);
            });
            assert!(turn(&build, "rustc", LIBRARY).unwrap().had_to_wait);
        });
        let waited = build.waited();
        assert!((100..20_000).contains(&waited.for_a_turn) && waited.for_the_same == 0, "{waited:?}");
        assert_eq!(build.waited(), Waited::default());
    }

    #[test]
    fn it_goes_by_the_name_of_its_crate() {
        assert_eq!(name(&["--edition=2021", "--crate-name", "leaf", "a.rs"]), "leaf");
        assert_eq!((name(&["a.rs"]), name(&["--crate-name"])), (UNKNOWN, UNKNOWN));
    }

    #[test]
    fn whoever_is_above_is_there_until_one_of_them_goes() {
        let (parent, us) = (parent_id(), process::id());
        let theirs = sys::about(parent).unwrap().1;
        for (above, is_there, build) in [
            (Above { parent, cargo: None }, true, parent),
            (Above { parent, cargo: Some(theirs) }, true, theirs),
            // Whoever started us is not theirs any more, and then we are not ours.
            (Above { parent, cargo: Some(us) }, false, us),
            (Above { parent: us, cargo: None }, false, us),
        ] {
            assert_eq!((above.is_there(), above.build()), (is_there, build), "{above:?}");
        }
    }

    #[test]
    fn it_asks_for_the_memory_that_the_last_one_like_it_took() {
        let dir = tempfile::tempdir().unwrap();
        let build = build(dir.path(), "answer");
        let asked = |compiler, line: &str| turn(&build, compiler, line).unwrap().permit.bytes();
        let unknown = asked("rustc", LIBRARY);
        turn(&build, "rustc", LIBRARY).unwrap().end(ExitStatus::default(), 100 << 20);
        assert_eq!(asked("/another/rustc", &LIBRARY.replace("metadata=1", "metadata=2")), 125 << 20);
        assert_eq!(asked("clippy-driver", LIBRARY), unknown);
        for (this, that) in [("leaf", "mid"), (",link", ""), ("opt-level=3", "opt-level=0")] {
            assert_eq!(asked("rustc", &LIBRARY.replace(this, that)), unknown, "{that}");
        }
        for more in ["--test", "-C lto", "-C debuginfo=2"] {
            assert_eq!(asked("rustc", &format!("{LIBRARY} {more}")), unknown, "{more}");
        }
    }

    #[test]
    fn what_fails_says_only_that_it_takes_more() {
        let dir = tempfile::tempdir().unwrap();
        let build = build(dir.path(), "answer");
        let turn = || turn(&build, "rustc", LIBRARY).unwrap();
        let (failed, unknown) = (ExitStatus::from_raw(1 << 8), turn().permit.bytes());
        turn().end(failed, 1);
        assert_eq!(turn().permit.bytes(), unknown);
        turn().end(failed, unknown + 1);
        assert!(turn().permit.bytes() > unknown);
    }

    /// Whoever ends us has looked for all that we have started. One more would stay, and write where the next build
    /// does.
    #[test]
    fn nothing_starts_any_more_once_somebody_ends_us() {
        const ASKED: &str = "CHISPA_QUEUE_ASKED";
        if env::var_os(ASKED).is_some() {
            let build = build(Path::new("/nowhere"), "answer");
            build.end_when_unwanted().unwrap();
            // Later there may be no time to say anything.
            println!("\nthis is the end");
            Command::new("/bin/kill").args(["-9", &parent_id().to_string()]).status().unwrap();
            while STARTING.try_lock().is_ok() {
                thread::sleep(Duration::from_millis(1));
            }
            let _ = build.start(&mut Command::new("/usr/bin/true"));
            println!("\nit went on");
            return;
        }
        let us = env::current_exe().unwrap();
        let test = "queue::tests::nothing_starts_any_more_once_somebody_ends_us";
        // Without something else to do, a shell becomes the program that it starts.
        let script = format!("{ASKED}=1 '{}' --exact {test} --nocapture; true", us.display());
        let output = Command::new("/bin/sh").args(["-c", &script]).output().unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(said.contains("this is the end") && !said.contains("it went on"), "{said}");
    }

    #[test]
    fn a_thread_that_waits_for_its_turn_can_be_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let build = Build::in_thread(dir.path(), &Environment::new(), &stop);
        assert!(build.is_wanted());
        // It is of the same build, because one that does nothing else would not wait.
        let all = Request {
            name: "all".into(),
            client: build.above.build(),
            cores: Capacity::here(0).unwrap().cores,
            bytes: Some(0),
            priority: build.priority,
        };
        let _all = permits(dir.path()).unwrap().ask(all, Duration::ZERO).unwrap();
        thread::scope(|scope| {
            let waits = scope.spawn(|| turn(&build, "rustc", LIBRARY).is_some());
            while !waits.is_finished() && permits(dir.path()).unwrap().claims().unwrap().len() < 2 {
                thread::sleep(Duration::from_millis(1));
            }
            stop.store(true, Ordering::Relaxed);
            assert!(!waits.join().unwrap());
        });
        build.end_if_unwanted();
        assert!(!build.is_wanted(), "and we are still here");
    }

    #[test]
    fn without_a_place_for_the_permits_nobody_waits() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("permits"), "a file").unwrap();
        assert!(turn(&build(dir.path(), "answer"), "rustc", LIBRARY).is_none());
        assert!(turn(&build(Path::new("/dev/null/x"), "answer"), "rustc", LIBRARY).is_none());
    }
}
