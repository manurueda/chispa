//! What the build script of a downloaded package does, once for all the worktrees.
//!
//! When the program of such a script is ready, a very small one takes its place, and the script stays next to it
//! (`stand_in`). Cargo runs that one, and it starts us. If somebody has run the same script, all that it left and said is
//! here again. If nobody has, it runs with a library of ours inside (`watcher/script.rs`), and we keep what it did.
//!
//! As with a compile, there are two names. The first one has the script itself, the compiler and all that Cargo tells the
//! script. Under it there is a list of what it looked at (`looked`), and how all of that is here gives the second one.
//!
//! The programs that a script starts belong to the system, most of them, and the system does not let us in. We answer for
//! a few, whose words say what they read and write (`programs`). If it starts any other, if it writes outside of its own
//! directory, or if it does anything else that we cannot follow, it runs in every worktree.

#[cfg(test)]
mod bench;
mod imports;
mod kept;
mod log;
mod looked;
mod places;
mod programs;
mod real;
mod said;
mod stand_in;
mod variables;
mod verdict;

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus};
use std::time::{Duration, Instant};

use chispa_store::Digest;

use crate::arguments::Reason;
use crate::cache::Cache;
use crate::compiler::{self, Compiler};
use crate::inputs::{Environment, Here};
use crate::journal::Outcome;
use crate::key::Key;
use crate::notes::Notes;
use crate::queue::Build;
use crate::serve::{Done, protected, write_down};
use crate::{hide_mistakes, review, room, sys, toolchain};

use kept::Kept;
use looked::Looked;
use places::Places;
use real::Ran;
pub(crate) use stand_in::take_place;

/// What the stand-in tells us first. After it come the script itself, and the name that Cargo gave it.
pub(crate) const WORD: &str = "--build-script";

/// A script that needs less processor time than this, in milliseconds, and starts nothing is left alone.
const QUICK: u64 = 20;

/// How long we wait for what an earlier build left in the directory of the script. It ends as soon as it knows.
const PATIENCE: Duration = Duration::from_secs(1);

/// What changes with every update of the system.
const SYSTEM: &str = "/System/Library/CoreServices/SystemVersion.plist";

/// Does what a build script did before, or runs it. Whatever goes wrong with us, it runs as if we were not here.
pub(crate) fn run(words: &[OsString], environment: &Environment, cache: Option<&Path>) -> ExitCode {
    let [program, name] = words else {
        eprintln!("chispa: this is for what we leave in the place of a build script");
        return ExitCode::FAILURE;
    };
    hide_mistakes();
    match cache.map(|it| protected(|| serve(Path::new(program), name, environment, it))) {
        Some(Ok(status)) => end(status),
        _ => alone(program, name),
    }
}

/// Ends as the script did, so that Cargo says the same.
fn end(status: ExitStatus) -> ExitCode {
    if let Some(signal) = status.signal() {
        sys::die_of(signal);
    }
    compiler::code(status)
}

/// Becomes the script.
fn alone(program: &OsStr, name: &OsStr) -> ExitCode {
    let error = Command::new(program).arg0(name).exec();
    eprintln!("chispa: {} cannot run: {error}", program.display());
    ExitCode::FAILURE
}

/// `place` is the cache of everybody. It is an error if the script has not run: whoever asks has to run it.
fn serve(program: &Path, name: &OsStr, environment: &Environment, place: &Path) -> Result<ExitStatus, Reason> {
    let started = Instant::now();
    let output = environment.get("OUT_DIR").map(Path::new);
    let cache = Cache::open(&review::cache(place, output, environment)?, place)?;
    let build = Build::new(place, environment);
    let here = env::current_dir().map_err(|error| format!("we are nowhere: {error}"))?;
    let digest = Digest::of_file(program).map_err(|error| format!("the script cannot be read: {error}"))?;
    if !is_worth_it(digest, &here, environment, &cache) {
        return Err("it is not worth it".into());
    }
    let done = protected(|| {
        build.end_when_unwanted().map_err(|error| format!("we cannot look after it: {error}"))?;
        let places = Places::new(&here, program, environment)?;
        Script::new(program, name, digest, &places, environment, &cache)?.serve(&build)
    });
    write_down(&cache, &title(environment), here, started, &done);
    done.map(|it| it.status)
}

/// Whether to look into what a script does. If it is known that nobody else can use that, the journal gets the reason, with
/// what the script needed when we looked: we do not see what it needs now.
fn is_worth_it(script: Digest, here: &Path, environment: &Environment, cache: &Cache) -> bool {
    let Some(verdict) = verdict::of(script, cache) else { return true };
    let done = Done { outcome: Outcome::Alone, unshared: Some(verdict.why), ..Done::before(verdict.cost) };
    write_down(cache, &title(environment), here.into(), Instant::now(), &Ok(done));
    false
}

/// What the journal calls the script of a package.
fn title(environment: &Environment) -> String {
    format!("the build script of {}", environment.get("CARGO_PKG_NAME").map_or("a package", |it| it))
}

/// A build script that Cargo wants to run, with all that is known before it does.
struct Script<'a> {
    cache: &'a Cache,
    here: Here<'a>,
    places: &'a Places,
    program: &'a Path,
    /// How Cargo calls it.
    name: &'a OsStr,
    /// What the program is.
    digest: Digest,
    /// The kind of machine for which it was compiled.
    host: String,
    /// The name of the script with what Cargo tells it.
    key: Digest,
}

impl<'a> Script<'a> {
    fn new(
        program: &'a Path,
        name: &'a OsStr,
        digest: Digest,
        places: &'a Places,
        environment: &'a Environment,
        cache: &'a Cache,
    ) -> Result<Self, Reason> {
        if env::vars_os().any(|(name, value)| name.to_str().is_none() || value.to_str().is_none()) {
            return Err("there is a variable that is not text".into());
        }
        let variable = |name: &str| environment.get(name).ok_or_else(|| format!("Cargo does not say {name}"));
        let (rustc, _) = Compiler::split(&[variable("RUSTC")?.clone()]).ok_or("there is no compiler")?;
        let rustc = rustc.find(environment).ok_or("there is no compiler")?;
        let target = variable("TARGET")?;
        let toolchain = toolchain::of(&rustc.program, Some(target), &cache.store)?;
        let system = Digest::of_file(Path::new(SYSTEM)).map_err(|error| format!("{SYSTEM} cannot be read: {error}"))?;
        let key = first_name([digest, toolchain.identity, system], places, environment);
        let here = Here::new(&places.roots, environment, &cache.secret, Notes::default());
        Ok(Self { cache, here, places, program, name, digest, host: toolchain.host, key })
    }

    /// Uses what somebody has, or runs the script. It is an error if it has not run.
    fn serve(&self, build: &Build) -> Result<Done, Reason> {
        let held = self.places.hold(PATIENCE)?;
        if let Ok(kept) = self.reuse() {
            return Ok(Done::before(kept.cost));
        }
        let _flight = self.cache.flight(self.key, build.priority);
        // Somebody may have finished it in the meantime, or found out that nobody else can use it.
        let why = match self.reuse() {
            Ok(kept) => return Ok(Done::before(kept.cost)),
            Err(why) => Some(why),
        };
        if let Some(verdict) = verdict::of(self.digest, self.cache) {
            return Err(verdict.why);
        }
        let was_empty = self.places.is_empty();
        let ran = self.run(build).inspect_err(|why| {
            verdict::give(self.digest, why, 0, self.cache);
            // It runs again without us, and then it finds what Cargo has left there and nothing else.
            let _ = was_empty.then(|| self.places.make_empty());
        })?;
        // From here on the script has spoken, and whatever happens to us changes nothing.
        let (outcome, unshared) = self.after(&ran, was_empty, held, build);
        Ok(Done { status: ran.status, outcome, why, unshared, cost: ran.cost, resumed: false })
    }

    /// What becomes of a run that is over, and why nobody else can use it if that is so.
    fn after(&self, ran: &Ran, was_empty: bool, held: File, build: &Build) -> (Outcome, Option<Reason>) {
        let only_here = |why: &str| (Outcome::Alone, Some(why.to_owned()));
        if !ran.status.success() {
            // Maybe because of us, so the next time it does without.
            verdict::give(self.digest, "it failed", ran.cost, self.cache);
            return (Outcome::Failed, None);
        }
        if !was_empty {
            return only_here("there was something in its directory before");
        }
        // Whatever it started has this too, for as long as it is there.
        drop(held);
        let Ok(_held) = self.places.hold(Duration::ZERO) else {
            return only_here("something that it started is still there");
        };
        match protected(|| self.keep(ran, build)) {
            Ok(()) => (Outcome::Kept, None),
            Err(why) => {
                verdict::give(self.digest, &why, ran.cost, self.cache);
                only_here(&why)
            }
        }
    }

    /// The name of what the script does, given how all that it looks at is.
    fn result(&self, state: Digest) -> Digest {
        let mut key = Key::new("what a script did");
        key.add("script", &self.key.to_string());
        key.add("state", &state.to_string());
        key.digest()
    }

    /// Does what the script did somewhere else. Cargo hears nothing until everything is in its place. If there is nothing
    /// to do, says why.
    fn reuse(&self) -> Result<Kept, Reason> {
        let mut why = "nobody had run it like this yet";
        for (_, looked) in self.cache.records::<Looked>(self.key) {
            why = "what it looks at is not as it was";
            for (store, kept) in self.cache.records::<Kept>(self.result(looked.state(self.places, &self.here))) {
                if kept.put_back(self.places, store).unwrap_or(false) {
                    // Without this the next one would only be slower.
                    let _ = looked.renewed(&self.here).map(|it| self.cache.store.record(&self.key, &it, &[]));
                    kept.say(&self.places.roots);
                    return Ok(kept);
                }
                why = "what it did is not in the store any more";
                // The script finds it as Cargo left it, and not with a part of what we were doing.
                let _ = self.places.make_empty();
            }
        }
        Err(why.into())
    }

    fn run(&self, build: &Build) -> Result<Ran, Reason> {
        real::run(self.program, self.name, self.places, &self.host, &self.cache.root, self.here.environment, build)
    }

    /// Keeps what the script did, if we understand all of it.
    fn keep(&self, ran: &Ran, build: &Build) -> Result<(), Reason> {
        let store = &self.cache.store;
        let acts = ran.acts.as_ref().map_err(Clone::clone)?;
        if acts.starts.is_empty() && ran.cost < QUICK {
            return Err("it takes less time than looking for what it did".into());
        }
        imports::check(self.program, acts, &ran.library)?;
        let (looked, state) = Looked::take(ran, acts, self.places, &self.here)?;
        let kept = Kept::take(ran, &acts.seen.variables, &self.here, self.places, store)?;
        // Cargo lets nobody else write there until it ends. If it is still here, all that we have stored is of this script.
        build.end_if_unwanted();
        let recorded = store.record(&self.result(state), &kept, &kept.blobs());
        recorded.and_then(|()| store.record(&self.key, &looked, &[])).map_err(|error| cannot_be_kept(&error))?;
        let _ = room::grew(self.cache.place(), kept.size(self.places));
        Ok(())
    }
}

/// The name of a script with all that is known before it runs. What these three are does not depend on the worktree.
fn first_name([script, toolchain, system]: [Digest; 3], places: &Places, environment: &Environment) -> Digest {
    let mut key = Key::new("script");
    key.add("script", &script.to_string());
    key.add("toolchain", &toolchain.to_string());
    key.add("system", &system.to_string());
    key.add("package", &places.package.to_string_lossy());
    for (name, value) in environment.iter().filter(|(name, _)| variables::is_of_cargo(name)) {
        key.add(name, &places.roots.neutral(value));
    }
    key.digest()
}

fn cannot_be_kept(error: &io::Error) -> Reason {
    format!("it cannot be kept: {error}")
}

/// Where the script itself is, once there is a stand-in for it.
fn next_to(stand_in: &Path) -> PathBuf {
    stand_in.with_file_name(stand_in::SCRIPT)
}

#[cfg(test)]
mod tests {
    use super::bench::Bench;
    use super::*;

    #[test]
    fn all_that_is_known_before_a_script_runs_is_in_its_name() {
        let bench = Bench::new();
        let [a, b] = [b"a", b"b"].map(|it| Digest::of(it));
        let name = |these: [Digest; 3], worktree: &str, more: &[(&str, &str)]| {
            bench.at(worktree, more, |places, here| first_name(these, places, here.environment))
        };
        let usual = name([a; 3], "one", &[]);
        assert_eq!(name([a; 3], "two", &[("NUM_JOBS", "1"), ("SOMETHING", "1")]), usual);
        for these in [[b, a, a], [a, b, a], [a, a, b]] {
            assert_ne!(name(these, "one", &[]), usual);
        }
        for more in [("OPT_LEVEL", "3"), ("DYLD_LIBRARY_PATH", "/opt/lib")] {
            assert_ne!(name([a; 3], "one", &[more]), usual, "{more:?}");
        }
        let environment = bench.environment("one", &[]);
        let mut places = bench.places("one", &environment);
        places.package.push("another");
        assert_ne!(first_name([a; 3], &places, &environment), usual);
    }
}
