//! Our place among all the builds of the machine, which together run no more compilers than it has room for.
//!
//! Nothing that goes wrong here is an error: without a turn, the compiler runs as it would without us.

use std::io;
use std::os::unix::process::parent_id;
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use chispa_permits::{Capacity, Peaks, Permit, Permits, Priority, Request, Turn as Answer};

use crate::inputs::Environment;
use crate::sys;

/// The variable that says how urgent the work of a build is: `answer`, `awaited`, `background` or `idle`.
pub const PRIORITY_VARIABLE: &str = "CHISPA_PRIORITY";

/// What always stays free for whatever does not ask, in bytes. A guess: a browser and an editor.
const SET_ASIDE: u64 = 4 << 30;

/// How often to look whether somebody still wants the result.
const LOOK: Duration = Duration::from_secs(1);

/// The same while there is something of ours that writes where the next build does.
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
pub(crate) struct Build {
    cache: PathBuf,
    /// The Cargo that started us.
    process: u32,
    pub priority: Priority,
}

/// Leave to run one compiler.
#[derive(Debug)]
pub(crate) struct Turn {
    permit: Permit,
    /// Whether it took a while, in which others may have done the same work.
    pub had_to_wait: bool,
    name: String,
    peaks: Peaks,
}

impl Build {
    pub fn new(cache: &Path, environment: &Environment) -> Self {
        let priority = match environment.get(PRIORITY_VARIABLE).map(String::as_str) {
            Some("awaited") => Priority::Awaited,
            Some("background") => Priority::Background,
            Some("idle") => Priority::Idle,
            _ => Priority::Answer,
        };
        Self { cache: cache.into(), process: parent_id(), priority }
    }

    /// Waits until there is room for one more compiler. Nothing if we cannot tell.
    ///
    /// Whoever has a turn must not wait for others, because they may be waiting for one.
    pub fn turn(&self, name: &str) -> Option<Turn> {
        let peaks = peaks(&self.cache);
        let request = Request {
            name: name.into(),
            client: self.process,
            cores: 1,
            bytes: peaks.expected(name),
            priority: self.priority,
        };
        let mut answer = permits(&self.cache).ok()?.ask(request, Duration::ZERO);
        let mut had_to_wait = false;
        loop {
            answer = match answer.ok()? {
                Answer::Now(permit) => return Some(Turn { permit, had_to_wait, name: name.into(), peaks }),
                Answer::NotYet(waiting) => {
                    // Others need the room.
                    self.end_if_unwanted();
                    waiting.wait(LOOK)
                }
            };
            had_to_wait = true;
        }
    }

    /// Whether the Cargo that started us is still there. If it is not, nobody wants what we do, and the next build may
    /// be writing in the same places.
    pub fn is_wanted(&self) -> bool {
        parent_id() == self.process
    }

    /// Ends this process if nobody wants what it does.
    pub fn end_if_unwanted(&self) {
        if !self.is_wanted() {
            process::exit(1);
        }
    }

    /// From now on, ends this process as soon as nobody wants what it does, with all that it has started.
    pub fn end_when_unwanted(&self) -> io::Result<()> {
        let process = self.process;
        // On a Mac, the first process of the system is never a Cargo. Ours was gone before we were here.
        if cfg!(target_os = "macos") && process == 1 {
            process::exit(1);
        }
        let look = move || {
            while parent_id() == process {
                thread::sleep(LOOK_CLOSELY);
            }
            let _nobody_starts = STARTING.lock();
            sys::end_children(process::id());
            process::exit(1);
        };
        thread::Builder::new().spawn(look).map(|_| ())
    }

    /// Starts a program that goes with us when nobody wants what we do.
    pub fn start(&self, command: &mut Command) -> io::Result<Child> {
        let _starting = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
        command.spawn()
    }
}

impl Turn {
    /// Lets the compiler use as many threads as it may.
    pub fn limit(&self, compiler: &mut Command) {
        let _ = self.permit.limit(compiler);
    }

    /// The compiler has ended, and we remember the memory that it took for the next time.
    pub fn end(self, memory: u64) {
        let _ = self.peaks.record(&self.name, memory);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(cache: &Path, priority: &str) -> Build {
        Build::new(cache, &[(PRIORITY_VARIABLE.to_owned(), priority.to_owned())].into())
    }

    #[test]
    fn a_turn_says_whose_it_is_and_how_urgent() {
        let dir = tempfile::tempdir().unwrap();
        let cache = &dir.path().join("cache");
        for (said, priority) in [
            ("answer", Priority::Answer),
            ("awaited", Priority::Awaited),
            ("background", Priority::Background),
            ("idle", Priority::Idle),
            ("whatever", Priority::Answer),
        ] {
            let turn = build(cache, said).turn("leaf").unwrap();
            let claims = permits(cache).unwrap().claims().unwrap();
            let [claim] = claims.as_slice() else { panic!("{claims:?}") };
            assert_eq!((claim.name.as_str(), claim.client, claim.cores), ("leaf", parent_id(), 1));
            assert_eq!((claim.priority, claim.is_held(), turn.had_to_wait), (priority, true, false));
        }
        assert_eq!(Build::new(cache, &Environment::new()).priority, Priority::Answer);
    }

    #[test]
    fn it_asks_for_the_memory_that_the_last_one_took() {
        let dir = tempfile::tempdir().unwrap();
        let build = build(dir.path(), "answer");
        let asked = |name| {
            let _turn = build.turn(name).unwrap();
            permits(dir.path()).unwrap().claims().unwrap()[0].bytes
        };
        let unknown = asked("leaf");
        build.turn("leaf").unwrap().end(100 << 20);
        assert_eq!((asked("leaf"), asked("mid")), (125 << 20, unknown));
    }

    #[test]
    fn without_a_place_for_the_permits_nobody_waits() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("permits"), "a file").unwrap();
        assert!(build(dir.path(), "answer").turn("leaf").is_none());
        assert!(build(Path::new("/dev/null/x"), "answer").turn("leaf").is_none());
    }
}
