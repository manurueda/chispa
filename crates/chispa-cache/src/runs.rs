//! What test programs said, for every worktree.
//!
//! A program that passed would pass again if it is the same one, starts in the same way and finds everything that it
//! looks at as it was. So whoever runs one lets us see what it looks at (`chispa-witness`). If it passes, what it said
//! is kept under the contents of all that, by names that mean the same in every worktree. Nobody runs it again until
//! some of it changes, there or anywhere else.
//!
//! What counts of the program itself is what runs (`mach`). After an edit most of the programs that Cargo links again
//! are what they were, because the linker leaves out what they do not use.
//!
//! What counts of a file that it reads is what is in it and who can use it, and of one that it only asks about, how
//! long it is and who can use it. How old it is does not count, because in the next worktree it is always another one.
//!
//! `rustdoc` tests the documentation of a library in the same way: it compiles, links and runs what is written there.
//! If there is nothing to test, it only looks at what the other libraries show, and after most edits that is the same.
//! Of the library itself it reads the sources, and they count as they are compiled, with the examples (`chispa-edge`).
//! So nothing is tested again because of a comment or a unit test.
//!
//! If a program is another one, only the tests that can reach something that has changed have to run ([`parts`]).
//!
//! # What is not kept
//!
//! - What failed.
//! - What did something that we cannot follow. `chispa-witness` says what that is. The system does not let anybody look
//!   into its own programs either, and there are a few for which we answer (`closed`).
//! - What left something behind outside its temporary directory, or took something away. In another worktree nobody
//!   would have done that.
//!
//! # Where a wrong answer could still come from
//!
//! This is only for quick answers, which somebody confirms later.
//!
//! - A program that passes sometimes, because it goes by chance, by how busy the machine is, by the hour, by the date
//!   in another time zone or by how old a file is.
//! - One that finds in its temporary directory something that another one has left there.
//! - One that makes something out of the directory of the worktree in which the directory cannot be seen any more, such
//!   as its length, or out of its name alone, unless that is the name of something outside (`called`). An example is
//!   `config/<name>.toml` in the worktree.
//! - An example in the documentation of a library that reads the sources of that library as a text.

mod groups;
mod parts;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::iter;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chispa_edge::{Compile, RULES};
use chispa_store::Digest;
use chispa_witness::{Blind, Closed, Known, Seen, Witness};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};

use crate::arguments::Reason;
use crate::cache::Cache;
use crate::digests::Digests;
use crate::inputs::{Environment, Here, Inputs};
use crate::journal::{Entry, Journal, Outcome, Waited};
use crate::key::Key;
use crate::notes::Notes;
use crate::roots::{PROFILE, Roots};
use crate::rustdoc::Rustdoc;
use crate::shared::Shared;
use crate::sources::Sources;
use crate::stamp::Moment;
use crate::watched::Watched;
use crate::{closed, linker, review, sys};
use groups::Group;
pub use parts::Parts;

/// A program that ran for less than this, in milliseconds, runs whole the next time. To see what its tests reach could
/// take as long. For longer ones, [`groups`] says whether it pays.
const SHORT: u64 = 1000;

/// A test program, as somebody is about to start it.
#[derive(Clone, Copy)]
pub struct Run<'a> {
    /// The file.
    pub program: &'a Path,
    /// What Cargo made for it: the program itself, or for `rustdoc` the library whose documentation it tests.
    pub made: &'a Path,
    /// What it is told.
    pub args: &'a [OsString],
    /// Where it starts.
    pub dir: &'a Path,
    /// All the variables that it gets.
    pub variables: &'a BTreeMap<OsString, OsString>,
    /// The worktree that it is about.
    pub worktree: &'a Path,
    /// Where it puts what it needs for a moment, if that is only for the tests of this worktree.
    pub temporary: Option<&'a Path>,
}

/// What is known about test programs.
pub struct Runs {
    place: PathBuf,
    matters: fn(&str) -> bool,
    /// What is known about the libraries and programs that they look at, which are the same for many of them.
    digests: Arc<Digests>,
    /// Which tests of a program go together, and what they reach, if all of it runs for so many milliseconds.
    groups: fn(&Path, u64) -> Result<Vec<Group>, Reason>,
}

/// What a program said, for whoever would run it the next time.
pub struct Said<'a, T, E> {
    /// All of it. Nothing if only some of its tests ran.
    pub whole: Option<&'a T>,
    /// How each test ended, with its name if it gave one.
    pub tests: Vec<(Option<&'a str>, E)>,
}

/// What somebody writes down about a program while it runs.
pub struct Look {
    log: PathBuf,
    /// What the program and all that it works with are called before it starts.
    key: Digest,
    since: Moment,
    started: Instant,
}

/// What we keep of a program that has passed.
#[derive(Serialize, Deserialize)]
struct Passed<T> {
    said: T,
    /// How long it ran, in milliseconds.
    took: u64,
}

impl Look {
    /// Nothing if Cargo did not make the program, because next to it there is no place for anything of ours.
    fn new(runs: &Runs, run: &Run) -> Option<Self> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let key = Scene::new(runs, run).ok()?.key;
        // The same one can be running already for somebody else.
        let name = format!("{}-{}.watched", process::id(), NUMBER.fetch_add(1, Ordering::Relaxed));
        let log = beside(run.made, &name);
        let since = Moment::on_disk_of(log.parent()?);
        Some(Self { log, key, since, started: Instant::now() })
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.log);
    }
}

impl Runs {
    /// Whether anybody can see here what a program looks at. Where nobody can, nothing is ever known about any of them,
    /// and it would take a while to find that out for each one.
    pub const fn are_kept() -> bool {
        chispa_witness::can_look()
    }

    /// What is in the cache of that directory. `matters` says whether a variable means anything to a program that goes
    /// through all of them, or only says something of the terminal or the person.
    pub fn new(place: PathBuf, matters: fn(&str) -> bool) -> Self {
        Self { place, matters, digests: Arc::default(), groups: groups::groups }
    }

    /// What a program said the last time that it was the same and everything was as it is now.
    pub fn known<T: DeserializeOwned>(&self, run: &Run) -> Option<T> {
        let started = Instant::now();
        let Passed { said, took } = self.find(run)?;
        self.note(run, Outcome::Reused, None, started.elapsed(), took);
        Some(said)
    }

    /// Whether that is known. For whoever has just run it and wants to know if it would say the same now, so nobody has
    /// to hear that this one did not run.
    pub fn holds(&self, run: &Run) -> bool {
        let is_known = |(parts, _): (Parts<IgnoredAny>, _)| parts.unknown.is_empty();
        self.find::<IgnoredAny>(run).is_some() || self.find_parts(run).is_some_and(is_known)
    }

    fn find<T: DeserializeOwned>(&self, run: &Run) -> Option<Passed<T>> {
        let scene = Scene::new(self, run).ok()?;
        let (cache, here) = (&scene.cache, scene.here());
        cache.records::<Sources>(scene.key).find_map(|(_, looked)| {
            let result = scene.result(scene.state(&looked, &here).ok()?);
            let (_, passed) = cache.records::<Passed<T>>(result).next()?;
            // Without this the next one would only be slower.
            let renewed = looked.rest.renewed(&here.notes);
            let _ = renewed.map(|rest| cache.store.record(&scene.key, &Sources { rest, ..looked }, &[]));
            let _ = here.notes.save();
            Some(passed)
        })
    }

    /// Whether a program that starts like this has shown us what it looks at, here or in another worktree.
    pub fn has_seen(&self, run: &Run) -> bool {
        Scene::new(self, run).is_ok_and(|it| it.cache.records::<Sources>(it.key).next().is_some())
    }

    /// Prepares a program to show us what it looks at. Nothing if we cannot look here.
    pub fn watch(&self, run: &Run, program: &mut Command) -> Option<Look> {
        let look = Look::new(self, run)?;
        Witness::new(&self.place)?.enter(program, &look.log).ok()?;
        Some(look)
    }

    /// Keeps what a program said, once it has ended and passed. Says whether it would pass again here as long as nobody
    /// touches anything. One that asks somebody in the network could fail all the same.
    pub fn keep<T: Serialize, E: Serialize>(&self, run: &Run, look: Look, said: &Said<T, E>) -> bool {
        let elapsed = look.started.elapsed();
        let took = millis(elapsed);
        let links = |it: &Closed| run.is_documentation() && linker::is_one(it.program);
        let knows = |it: &Closed| if links(it) { Some(Known::default()) } else { closed::looks_at(it) };
        let (kept, is_restless) = match chispa_witness::read(&look.log, &own_directories(run), &knows) {
            Ok(seen) => (self.keep_both(run, &look, seen, said, took), false),
            Err(Blind { why, is_restless }) => (Err(why), is_restless),
        };
        let outcome = if kept.is_ok() { Outcome::Kept } else { Outcome::Alone };
        self.note(run, outcome, kept.err(), elapsed, took);
        !is_restless
    }

    /// Keeps all that a program said, if it ran whole, and what each of its tests did.
    fn keep_both<T: Serialize, E: Serialize>(
        &self,
        run: &Run,
        look: &Look,
        seen: Seen,
        Said { whole, tests }: &Said<T, E>,
        took: u64,
    ) -> Result<(), Reason> {
        let is_worth_it = parts::has_parts(run) && (whole.is_none() || took >= SHORT);
        let parts = is_worth_it.then(|| self.keep_parts(run, look, seen.clone(), tests, took, whole.is_some()));
        match whole {
            Some(said) => self.keep_seen(run, look, seen, tests.is_empty(), &Passed { said, took }),
            None => parts.unwrap_or(Ok(())),
        }
    }

    /// The cache for what somebody runs: this one, or the one of a worktree [under review](review).
    fn place(&self, run: &Run) -> Result<PathBuf, Reason> {
        review::cache(&self.place, Some(run.worktree), &Environment::new())
    }

    /// Writes down what happened, for whoever asks why something runs again.
    fn note(&self, run: &Run, outcome: Outcome, unshared: Option<Reason>, took: Duration, cost: u64) {
        let Ok(place) = self.place(run) else { return };
        // It is a pity if it cannot be written, and nothing else.
        let _ = Journal::of_tests(&place).add(&Entry {
            at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),
            what: run.name(),
            here: run.worktree.into(),
            outcome,
            why: None,
            unshared,
            took: millis(took),
            // Test programs do not ask for a turn.
            waited: Waited::default(),
            cost,
            resumed: false,
        });
    }

    fn keep_seen<T: Serialize>(
        &self,
        run: &Run,
        look: &Look,
        seen: Seen,
        is_empty: bool,
        said: &T,
    ) -> Result<(), Reason> {
        let scene = self.after(run, look, &seen)?;
        let (store, here) = (&scene.cache.store, scene.here());
        let own = (!run.is_documentation()).then(|| run.program.to_path_buf());
        let programs = seen.programs.into_iter().chain(own).collect();
        let watched = scene.watched(Seen { programs, ..seen }, is_empty)?;
        let files = scene.sources(run, &watched.files);
        let (inputs, state) = Inputs::take(watched, &here, look.since)?;
        let as_compiled = files.and_then(|it| scene.as_compiled(it, &inputs, state, &here));
        // Without that, every letter of the sources counts.
        let (looked, state) = as_compiled.unwrap_or((Sources { files: Vec::new(), rest: inputs }, state));
        let keep = || {
            if store.records::<Sources>(&scene.key).first() != Some(&looked) {
                store.record(&scene.key, &looked, &[])?;
            }
            store.replace(&scene.result(state), said, &[])
        };
        let _ = here.notes.save();
        keep().map_err(|error| format!("it cannot be stored: {error}"))
    }

    /// The scene of a program that has ended, if it left everything as it was and nobody has changed how it starts.
    fn after(&self, run: &Run, look: &Look, seen: &Seen) -> Result<Scene, Reason> {
        if let Some(changed) = seen.written.first() {
            let is_there = changed.symlink_metadata().is_ok();
            let (verb, end) = if is_there { ("leaves", "behind") } else { ("takes", "away") };
            return Err(format!("it {verb} {} {end}", changed.display()));
        }
        let scene = Scene::new(self, run)?;
        if scene.key != look.key {
            return Err("somebody changed what it works with while it was running".into());
        }
        Ok(scene)
    }
}

impl Run<'_> {
    fn is_documentation(&self) -> bool {
        self.program != self.made
    }

    /// What it is called, for people.
    fn name(&self) -> String {
        let name = self.made.file_stem().unwrap_or_default().to_string_lossy();
        // What comes after the last one is a hash of Cargo.
        let name = name.rsplit_once('-').map_or(&*name, |it| it.0);
        if !self.is_documentation() {
            return name.into();
        }
        format!("{} (documentation)", name.strip_prefix("lib").unwrap_or(name))
    }
}

/// Everything that is needed to find what is known about a program.
struct Scene {
    cache: Cache,
    roots: Roots,
    environment: Environment,
    matters: fn(&str) -> bool,
    digests: Arc<Digests>,
    /// If it tests documentation.
    rustdoc: Option<Rustdoc>,
    /// The name of the program and of how it starts.
    key: Digest,
    /// Where to leave how everything that it looks at was the last time.
    notes: PathBuf,
    /// Where to leave what is read in the sources of a library whose documentation is tested.
    summaries: PathBuf,
}

impl Scene {
    fn new(runs: &Runs, run: &Run) -> Result<Self, Reason> {
        let variables = run.variables.iter().map(|(name, value)| Ok((text(name)?.into(), text(value)?.into())));
        let environment = variables.collect::<Result<_, Reason>>()?;
        let roots = Roots::of_program(run.made, run.worktree, run.temporary, Shared::new(&environment));
        let roots = roots.ok_or_else(|| format!("Cargo did not make {}", run.made.display()))?;
        let cache = Cache::open(&runs.place(run)?, &runs.place)?;
        let rustdoc = || Rustdoc::of(run.program, run.args, &roots, &environment, &cache.store);
        let rustdoc = run.is_documentation().then(rustdoc).transpose()?;
        let mut key = Key::new("run");
        key.add("system", &sys::system());
        key.add("program", &roots.name(text(run.program.as_os_str())?));
        // It always knows where it is, and many look for their project from there upwards.
        key.add("way up", &format!("{:?}", roots.way_up(PROFILE)));
        key.add("directory", &roots.name(text(run.dir.as_os_str())?));
        for arg in run.args {
            key.add("argument", &roots.neutral(text(arg)?));
        }
        if let Some(rustdoc) = &rustdoc {
            key.add("rustdoc", &rustdoc.identity().to_string());
        }
        let key = key.digest();
        let mut place = Key::new("notes");
        place.add("run", &key.to_string());
        // If somebody moves the worktree, what is written there is about another place.
        place.add("roots", &roots.digest().to_string());
        Ok(Self {
            notes: beside(run.made, &format!("{}.looked", &place.digest().to_string()[..16])),
            summaries: beside(run.made, "summaries"),
            matters: runs.matters,
            digests: Arc::clone(&runs.digests),
            cache,
            roots,
            environment,
            rustdoc,
            key,
        })
    }

    fn here(&self) -> Here<'_> {
        let notes = Notes::new(self.notes.clone());
        let digests = Arc::clone(&self.digests);
        let here = Here::new(&self.roots, &self.environment, &self.cache.secret, notes);
        Here { matters: self.matters, counts_permissions: true, digests, ..here }
    }

    /// The sources of the library whose documentation is tested, the root of the crate before the others. Nothing for
    /// any other program.
    fn sources(&self, run: &Run, files: &BTreeSet<String>) -> Option<Vec<String>> {
        let root = self.rustdoc.as_ref().and_then(|_| Rustdoc::root(run.args))?;
        let root = self.roots.name(run.dir.join(root).to_str()?);
        // What Cargo makes and what it downloads is not for anybody to edit.
        let is_source = |it: &&String| it.ends_with(".rs") && !it.starts_with(['<', '/']) && **it != root;
        files.contains(&root).then(|| iter::once(&root).chain(files.iter().filter(is_source)).cloned().collect())
    }

    /// What a program has looked at if these sources count as they are compiled, and the name of how that was. `state`
    /// is its name if every letter counts. Nothing if we cannot tell what the sources say.
    fn as_compiled(
        &self,
        files: Vec<String>,
        inputs: &Inputs,
        state: Digest,
        here: &Here,
    ) -> Option<(Sources, Digest)> {
        let looked = Sources { rest: inputs.without(&files.iter().cloned().collect()), files };
        let named = self.state(&looked, here).ok()?;
        // If somebody has changed a source since then, that is the name of another version.
        (inputs.state(here) == state).then_some((looked, named))
    }

    /// The name of how everything that a program looks at is.
    fn state(&self, looked: &Sources, here: &Here) -> Result<Digest, Reason> {
        let rest = looked.rest.state(here);
        if looked.files.is_empty() {
            return Ok(rest);
        }
        let mut key = Key::new("documentation");
        key.add("rules", RULES);
        key.add("sources", &looked.edge(here, &self.summaries, &Compile::default())?.placed.to_string());
        key.add("everything but the sources", &rest.to_string());
        Ok(key.digest())
    }

    /// The name of what comes out, given how everything that it looks at is.
    fn result(&self, state: Digest) -> Digest {
        let mut key = Key::new("run result");
        key.add("run", &self.key.to_string());
        key.add("inputs", &state.to_string());
        key.digest()
    }

    /// What a program has looked at, by the names that it has in every worktree. It is an error if some of it has none.
    fn watched(&self, seen: Seen, is_empty: bool) -> Result<Watched, Reason> {
        let seen = match &self.rustdoc {
            Some(rustdoc) => rustdoc.without_itself(seen)?,
            None => seen,
        };
        let name = |path: &PathBuf| {
            let name = self.roots.name(text(path.as_os_str())?);
            // Then it is another way to write a path of this worktree, and nobody would know what it is in the next
            // one.
            if self.roots.are_in(name.as_bytes()) { Err(format!("it looks at {name}")) } else { Ok(name) }
        };
        let names = |paths: &mut dyn Iterator<Item = &PathBuf>| paths.map(name).collect::<Result<_, Reason>>();
        let profile = self.roots.paths_of_profile();
        let is_made = |it: &&PathBuf| profile.iter().any(|profile| it.starts_with(profile));
        // Some open folders as if they were files.
        let (folders, files): (Vec<_>, Vec<_>) = seen.files.iter().partition(|it| it.is_dir());
        // If there was nothing to compile, nobody has used the code of a library.
        let is_library = |it: &&PathBuf| it.extension().is_some_and(|it| it == "rlib");
        let (shows, files): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|it| self.rustdoc.is_some() && is_empty && is_made(it) && is_library(it));
        // rustc looks for libraries where Cargo leaves them.
        let (libraries, folders): (Vec<_>, Vec<_>) =
            folders.into_iter().chain(&seen.folders).partition(|it| self.rustdoc.is_some() && is_made(it));
        // Nobody links again what is not made here, so there all of it counts.
        let (programs, others): (Vec<_>, Vec<_>) = seen.programs.iter().partition(is_made);
        Ok(Watched {
            files: names(&mut files.into_iter().chain(others).chain(&seen.known))?,
            folders: names(&mut folders.into_iter())?,
            shows: names(&mut shows.into_iter())?,
            libraries: names(&mut libraries.into_iter())?,
            present: names(&mut seen.present.iter())?,
            absent: names(&mut seen.absent.iter())?,
            links: names(&mut seen.links.iter())?,
            variables: seen.variables,
            programs: names(&mut programs.into_iter())?,
            sizes: names(&mut seen.dated.iter())?,
            all_variables: !seen.all_variables.is_empty(),
            date: seen.clock,
            // For a program the way up counts anyway: see `Scene::new`.
            ..Watched::default()
        })
    }
}

/// Where a program puts what is of no interest to anybody else, however that is written.
fn own_directories(run: &Run) -> Vec<PathBuf> {
    let of_cargo = run.variables.get(OsStr::new("CARGO_TARGET_TMPDIR")).map(Path::new);
    let all = run.temporary.into_iter().chain(of_cargo);
    all.flat_map(|it| [Some(it.to_owned()), it.canonicalize().ok()]).flatten().collect()
}

fn millis(it: Duration) -> u64 {
    it.as_millis() as u64
}

/// A file next to a program, which goes away with it.
fn beside(program: &Path, name: &str) -> PathBuf {
    let mut file = program.as_os_str().to_owned();
    file.push(".");
    file.push(name);
    file.into()
}

fn text(it: &OsStr) -> Result<&str, Reason> {
    it.to_str().ok_or_else(|| format!("{} is not text", it.display()))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::thread::sleep;
    use std::time::Duration;

    use chispa_process::write_script;
    use tempfile::TempDir;

    use super::*;
    use crate::rlib::testing::library;

    pub(super) const PROGRAM: &str = "target/debug/build/leaf/2bc67de9803cd479/out/leaf-2bc67de9803cd479";
    /// Where the linker is, for whoever has one.
    const TOOLS: &str = "apple";

    /// Two worktrees of a project and a cache for both.
    pub(super) struct Desk {
        dir: TempDir,
        pub(super) runs: Runs,
    }

    impl Desk {
        pub(super) fn new() -> Self {
            let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
            let runs = Runs::new(dir.path().join("cache"), |it| it != "SESSION");
            let desk = Self { dir, runs };
            desk.make("one");
            desk.make("two");
            // What is as new as the start of a program can have changed while it was running.
            sleep(Duration::from_millis(20));
            desk
        }

        /// Makes a worktree in which Cargo has built the project.
        fn make(&self, worktree: &str) {
            let root = self.root(worktree);
            self.write(worktree, PROGRAM, &format!("code of {}", root.display()));
            self.write(worktree, "target/debug/tool", &format!("tool of {}", root.display()));
            self.write(worktree, "target/debug/cc", "a compiler");
            self.write(worktree, "target/debug/made/in.txt", "1 2 3");
            self.write(worktree, "leaf/data/in.txt", "1 2 3");
            self.write(worktree, "leaf/Cargo.toml", "[package]");
        }

        pub(super) fn root(&self, worktree: &str) -> PathBuf {
            self.dir.path().join(worktree)
        }

        pub(super) fn write(&self, worktree: &str, file: &str, text: &str) {
            let file = self.root(worktree).join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }

        /// What every run of the program looks at, in a worktree.
        pub(super) fn seen(&self, worktree: &str) -> Seen {
            let paths = |all: &[&str]| all.iter().map(|it| self.root(worktree).join(it)).collect();
            Seen {
                files: paths(&["leaf/data/in.txt", "leaf"]),
                known: paths(&["target/debug/cc"]),
                folders: paths(&["leaf/data", "target/debug/made"]),
                dated: paths(&["leaf/Cargo.toml"]),
                present: paths(&["leaf"]),
                absent: paths(&["leaf/data/out.txt"]),
                variables: ["HOME".into(), "CARGO_MANIFEST_DIR".into()].into(),
                programs: paths(&["target/debug/tool"]),
                ..Seen::default()
            }
        }

        /// Does something with the program as it starts in a worktree.
        pub(super) fn run<T>(&self, worktree: &str, args: &[&str], then: impl FnOnce(&Run) -> T) -> T {
            let root = self.root(worktree);
            let args: Vec<_> = args.iter().map(OsString::from).collect();
            let package = root.join("leaf").into_os_string();
            let tools = self.root(TOOLS).into_os_string();
            let usual = [("HOME", "/home/a".into()), ("PATH", "/usr/bin".into()), ("DEVELOPER_DIR", tools)];
            let variables = usual.into_iter().chain([("CARGO_MANIFEST_DIR", package)]);
            let variables = variables.map(|(name, value)| (name.into(), value)).collect();
            then(&Run {
                program: &root.join(PROGRAM),
                made: &root.join(PROGRAM),
                args: &args,
                dir: &root.join("leaf"),
                variables: &variables,
                worktree: &root,
                temporary: None,
            })
        }

        /// Keeps what a program said that has looked at all this.
        fn keep(&self, run: &Run, seen: Seen, is_empty: bool) -> Result<(), Reason> {
            let look = Look::new(&self.runs, run).ok_or("nobody looks at this one")?;
            self.runs.keep_seen(run, &look, seen, is_empty, &Passed { said: "all is well", took: 1500 })
        }

        /// Runs it in the first worktree, where it looks at all this.
        fn passes(&self, seen: Seen) -> Result<(), Reason> {
            self.run("one", &["--quiet"], |run| self.keep(run, seen, false))
        }

        fn known(&self, worktree: &str) -> Option<String> {
            let known = self.run(worktree, &["--quiet"], |run| self.runs.known(run));
            assert_eq!(self.run(worktree, &["--quiet"], |run| self.runs.holds(run)), known.is_some());
            known
        }
    }

    #[test]
    fn what_passed_in_a_worktree_is_known_in_all() {
        let desk = Desk::new();
        assert_eq!(desk.known("one"), None);
        desk.passes(desk.seen("one")).unwrap();
        for worktree in ["one", "two", "two"] {
            assert_eq!(desk.known(worktree).as_deref(), Some("all is well"), "{worktree}");
        }
        assert_eq!(desk.run("one", &["--quiet", "adds"], |run| desk.runs.known::<String>(run)), None, "less tests");
    }

    /// None of this is among what a program looks at.
    #[test]
    fn a_program_that_starts_in_another_way_is_another_one() {
        let (desk, another) = (Desk::new(), PROGRAM.replace("2bc67de9803cd479", "3bc67de9803cd479"));
        desk.write("one", &another, "other code");
        desk.passes(desk.seen("one")).unwrap();
        let is_known = |worktree: &str, program: &str, dir: &str| {
            let (program, dir) = (desk.root(worktree).join(program), desk.root(worktree).join(dir));
            let start = |run: &Run| desk.runs.holds(&Run { program: &program, made: &program, dir: &dir, ..*run });
            desk.run(worktree, &["--quiet"], start)
        };
        assert!(is_known("one", PROGRAM, "leaf") && is_known("two", PROGRAM, "leaf"));
        assert!(!is_known("one", &another, "leaf"));
        assert!(!is_known("one", PROGRAM, "leaf/data"), "what it calls by a short name is somewhere else");
        let target = desk.root("two/target");
        fs::create_dir(target.join("chispa")).unwrap();
        fs::rename(target.join("debug"), target.join("chispa/debug")).unwrap();
        assert!(!is_known("two", &PROGRAM.replace("debug", "chispa/debug"), "leaf"), "it is further from the sources");
    }

    #[test]
    fn a_program_keeps_what_it_said_each_time_that_it_was_told_something_else() {
        let desk = Desk::new();
        for (args, said) in [(&["--quiet"][..], "two tests passed"), (&["--quiet", "adds"], "one test passed")] {
            let keep = |run: &Run| {
                let look = Look::new(&desk.runs, run).unwrap();
                desk.runs.keep_seen(run, &look, desk.seen("one"), false, &Passed { said, took: 1500 })
            };
            desk.run("one", args, keep).unwrap();
        }
        assert_eq!(desk.known("two").as_deref(), Some("two tests passed"));
    }

    /// The code that runs there can change what we write down about it.
    #[test]
    fn what_passed_under_review_is_known_only_there() {
        let (desk, git) = (Desk::new(), "one/.git");
        fs::create_dir(desk.root(git)).unwrap();
        review::begin(&desk.root(git), "0123456789abcdef0123456789abcdef").unwrap();
        // A folder that is as new as the start of a program can have been moved while it was running.
        sleep(Duration::from_millis(20));
        desk.passes(desk.seen("one")).unwrap();
        assert!(desk.known("one").is_some() && desk.known("two").is_none());
        // What the others know is known there too.
        desk.run("two", &[], |run| desk.keep(run, desk.seen("two"), false)).unwrap();
        assert!(desk.run("one", &[], |run| desk.runs.known::<String>(run)).is_some());
        let ours = Journal::of_tests(&desk.runs.place).entries();
        assert!(ours.iter().all(|it| it.here != desk.root("one")), "{ours:?}");
    }

    #[test]
    fn anything_that_it_looks_at_can_change_what_it_says() {
        let changes: [(&str, &str); 8] = [
            (PROGRAM, "other code"),
            ("target/debug/tool", "another tool"),
            ("target/debug/cc", "another compiler"),
            ("leaf/data/in.txt", "1 2 4"),
            ("leaf/data/another.txt", ""),
            ("target/debug/made/another.txt", ""),
            ("leaf/data/out.txt", ""),
            ("leaf/Cargo.toml", "[package]\n"),
        ];
        for (file, text) in changes {
            let desk = Desk::new();
            desk.passes(desk.seen("one")).unwrap();
            let before = fs::read_to_string(desk.root("two").join(file)).ok();
            desk.write("two", file, text);
            assert_eq!(desk.known("two"), None, "{file}");
            assert!(desk.known("one").is_some(), "{file}");
            match before {
                Some(before) => desk.write("two", file, &before),
                None => fs::remove_file(desk.root("two").join(file)).unwrap(),
            }
            assert!(desk.known("two").is_some(), "{file} is as it was");
        }
        let desk = Desk::new();
        desk.passes(desk.seen("one")).unwrap();
        desk.write("two", "README.md", "nobody reads this");
        assert!(desk.known("two").is_some());
    }

    /// An editor that writes a file again as a new one can forget who could run it.
    #[test]
    fn who_can_run_or_read_a_file_is_part_of_what_a_program_finds() {
        const TOOL: &str = "leaf/tool.sh";
        const SIZE: &str = "leaf/Cargo.toml";
        const DATA: &str = "leaf/data/in.txt";
        let desk = Desk::new();
        let allow = |worktree: &str, file: &str, mode| {
            fs::set_permissions(desk.root(worktree).join(file), Permissions::from_mode(mode)).unwrap();
        };
        let changes = [(TOOL, 0o755, 0o644), (SIZE, 0o644, 0o600), (DATA, 0o644, 0o755)];
        for worktree in ["one", "two"] {
            desk.write(worktree, TOOL, "#!/bin/sh");
            changes.iter().for_each(|(file, usual, _)| allow(worktree, file, *usual));
        }
        sleep(Duration::from_millis(20));
        let seen = desk.seen("one");
        desk.passes(Seen { programs: &seen.programs | &[desk.root("one").join(TOOL)].into(), ..seen }).unwrap();
        for (file, usual, other) in changes {
            allow("two", file, other);
            assert_eq!(desk.known("two"), None, "{file}");
            allow("two", file, usual);
            assert!(desk.known("two").is_some(), "{file} is as it was");
        }
    }

    /// It can look at more after an edit, or in another worktree.
    #[test]
    fn it_does_not_always_look_at_the_same() {
        let desk = Desk::new();
        desk.passes(desk.seen("one")).unwrap();
        desk.write("one", "leaf/data/in.txt", "see also more.txt");
        assert_eq!(desk.known("one"), None);
        sleep(Duration::from_millis(20));
        let seen = desk.seen("one");
        let more = desk.root("one").join("more.txt");
        desk.passes(Seen { absent: &seen.absent | &[more].into(), ..seen }).unwrap();
        assert!(desk.known("one").is_some() && desk.known("two").is_some(), "each one with its own list");
        desk.write("one", "more.txt", "");
        desk.write("two", "more.txt", "");
        assert!(desk.known("one").is_none() && desk.known("two").is_some());
    }

    #[test]
    fn what_nobody_can_follow_is_not_kept() {
        let desk = Desk::new();
        let refused = |change: &dyn Fn(&mut Seen)| {
            let mut seen = desk.seen("one");
            change(&mut seen);
            let why = desk.passes(seen).unwrap_err();
            assert_eq!(desk.known("one"), None, "{why}");
            why
        };
        let one = desk.root("one");
        assert!(refused(&|seen| _ = seen.written.insert(one.join("leaf/data/in.txt"))).contains("behind"));
        // It was there before, and in the next worktree it still is.
        assert!(refused(&|seen| _ = seen.written.insert(one.join("leaf/data/old.txt"))).contains("away"));
        // Perhaps a link leads there, and in the next worktree it does not.
        let odd = PathBuf::from(format!("/private{}/leaf/data/in.txt", one.display()));
        assert!(refused(&|seen| _ = seen.files.insert(odd.clone())).contains("looks at"));
        assert!(refused(&|seen| _ = seen.files.insert(one.join("nothing"))).contains("cannot be read"));
    }

    /// The system says where a program is without links.
    #[test]
    fn a_target_directory_can_be_behind_a_link() {
        let desk = Desk::new();
        fs::create_dir(desk.root("disk")).unwrap();
        for worktree in ["one", "two"] {
            let (target, real) = (desk.root(worktree).join("target"), desk.root("disk").join(worktree));
            fs::rename(&target, &real).unwrap();
            std::os::unix::fs::symlink(&real, target).unwrap();
            // As the compiler leaves it, if a macro asks where that is.
            desk.write(worktree, PROGRAM, &format!("code of {}/debug", real.display()));
        }
        sleep(Duration::from_millis(20));
        desk.passes(Seen { programs: [desk.root("disk/one/debug/tool")].into(), ..desk.seen("one") }).unwrap();
        assert!(desk.known("two").is_some());
        desk.write("two", "target/debug/tool", "another tool");
        assert!(desk.known("two").is_none() && desk.known("one").is_some(), "each one has its own");
    }

    /// As `dotenvy` does if there is no `.env` in the worktree.
    #[test]
    fn one_that_looks_above_its_worktree_may_find_something_else_from_another_folder() {
        let desk = Desk::new();
        for worktree in ["one", "two", "others/two"] {
            desk.make(worktree);
            // The path of one of them is longer, and what counts of a program is as long as it is.
            ["target/debug/tool", PROGRAM].iter().for_each(|it| desk.write(worktree, it, "code"));
        }
        sleep(Duration::from_millis(20));
        let above: BTreeSet<_> = [desk.root(".env")].into();
        let seen = desk.seen("one");
        desk.passes(Seen { absent: &seen.absent | &above, ..seen }).unwrap();
        assert!(desk.known("two").is_some());
        assert!(desk.known("others/two").is_some(), "there is nothing for this one either");
        desk.write("others", ".env", "of the others");
        assert!(desk.known("others/two").is_none());
        fs::remove_file(desk.root("others/.env")).unwrap();
        fs::write(desk.root(".env"), "of all").unwrap();
        sleep(Duration::from_millis(20));
        let seen = desk.seen("one");
        desk.passes(Seen { files: &seen.files | &above, ..seen }).unwrap();
        assert!(desk.known("two").is_some());
        assert!(desk.known("others/two").is_none(), "nobody knows which way it went");
    }

    #[test]
    fn what_changed_while_it_was_running_is_not_kept() {
        for file in ["leaf/data/in.txt", "target/debug/tool", PROGRAM, "leaf/Cargo.toml"] {
            let desk = Desk::new();
            let kept = desk.run("one", &[], |run| {
                let look = Look::new(&desk.runs, run).unwrap();
                sleep(Duration::from_millis(20));
                desk.write("one", file, "changed");
                desk.runs.keep_seen(run, &look, desk.seen("one"), false, &"")
            });
            assert!(kept.unwrap_err().contains("changed"), "{file}");
        }
    }

    #[test]
    fn a_program_that_goes_through_all_the_variables_depends_on_those_that_matter() {
        let desk = Desk::new();
        desk.passes(Seen { all_variables: [desk.root("one").join(PROGRAM)].into(), ..desk.seen("one") }).unwrap();
        let is_known_with = |name: &str| desk.run("two", &["--quiet"], |run| desk.is_known_with(run, name));
        assert!(is_known_with("SESSION"));
        assert!(!is_known_with("RUST_LOG"));
    }

    #[test]
    fn a_program_that_is_not_of_cargo_is_nothing_to_us() {
        let desk = Desk::new();
        desk.run("one", &[], |run| {
            assert!(Look::new(&desk.runs, run).is_some());
            let program = Path::new("/usr/bin/true");
            let run = Run { program, made: program, ..*run };
            assert!(Look::new(&desk.runs, &run).is_none(), "there is no place for us in that directory");
            assert!(desk.runs.known::<String>(&run).is_none());
        });
    }

    #[test]
    fn it_can_be_asked_why_something_runs_again() {
        let desk = Desk::new();
        desk.passes(desk.seen("one")).unwrap();
        desk.known("two").unwrap();
        // Nobody has watched this one.
        let said = Said { whole: Some(&""), tests: vec![(Some("a"), ())] };
        let keep = |run: &Run| desk.runs.keep(run, Look::new(&desk.runs, run).unwrap(), &said);
        assert!(desk.run("one", &[], keep), "it is as good as ever");
        let entries = Journal::of_tests(&desk.dir.path().join("cache")).entries();
        let said: Vec<_> = entries.iter().map(|it| (&*it.what, &*it.here, it.outcome, it.unshared.is_some())).collect();
        let (one, two) = (desk.root("one"), desk.root("two"));
        assert_eq!(said, [("leaf", &*two, Outcome::Reused, false), ("leaf", &*one, Outcome::Alone, true)]);
        assert_eq!(entries[0].cost, 1500, "what nobody had to wait for");
    }

    const LIBRARY: &str = "target/debug/build/leaf/7bc67de9803cd479/out/libleaf-7bc67de9803cd479.rlib";
    const BELOW: &str = "target/debug/build/deep/8bc67de9803cd479/out/libdeep-8bc67de9803cd479.rlib";
    const SOURCE: &str = "// It is here.\n\n/// ```\n/// leaf::one();\n/// ```\npub fn one() -> u8 {\n    1\n}\n";

    impl Desk {
        /// With a library that uses another one, and a toolchain to test its documentation.
        fn with_documentation() -> Self {
            let desk = Self::new();
            desk.write(".", "toolchain/lib/librustc_driver.dylib", "a compiler");
            desk.write(".", "toolchain/lib/rustlib/mine/lib/libstd.rlib", "a library");
            fs::create_dir(desk.root("toolchain/bin")).unwrap();
            let says = "#!/bin/sh\necho host: mine\necho release: 1.100.1\n";
            write_script(&desk.root("toolchain/bin/rustdoc"), says).unwrap();
            linker::testing::tools(&desk.root(TOOLS));
            for worktree in ["one", "two"] {
                desk.write(worktree, LIBRARY, &library("leaf", "code of leaf"));
                desk.write(worktree, BELOW, &library("deep", "code of deep"));
                desk.write(worktree, "leaf/src/lib.rs", SOURCE);
                desk.write(worktree, "leaf/README.md", "// What it is.\n");
            }
            sleep(Duration::from_millis(20));
            desk
        }

        /// Does something with the documentation as somebody tests it in a worktree.
        fn document<T>(&self, worktree: &str, args: &[&str], then: impl FnOnce(&Run) -> T) -> T {
            let (program, made) = (self.root("toolchain/bin/rustdoc"), self.root(worktree).join(LIBRARY));
            self.run(worktree, args, |run| then(&Run { program: &program, made: &made, ..*run }))
        }

        /// What `rustdoc` looks at, besides what `more` has.
        fn read(&self, more: Seen) -> Seen {
            let (one, below) = (self.root("one"), self.root("one").join(BELOW));
            let files = ["../toolchain/lib/librustc_driver.dylib", LIBRARY, BELOW, "leaf/src/lib.rs", "leaf/README.md"];
            Seen {
                files: files.iter().map(|it| one.join(it)).map(|it| it.canonicalize().unwrap()).collect(),
                folders: [below.parent().unwrap().into(), self.root("toolchain/lib"), one.join("leaf/data")].into(),
                programs: [self.root("toolchain/bin/rustc")].into(),
                ..more
            }
        }

        /// Tests the documentation in the first worktree. Nobody has tested it in the second one.
        fn documents(&self, seen: Seen, is_empty: bool) -> Result<(), Reason> {
            self.document("one", &["--test", "src/lib.rs"], |run| self.keep(run, self.read(seen), is_empty))
        }

        fn is_documented(&self, worktree: &str) -> bool {
            self.document(worktree, &["--test", "src/lib.rs"], |run| self.runs.known::<String>(run)).is_some()
        }

        /// The same if a program has one more variable.
        fn is_known_with(&self, run: &Run, variable: &str) -> bool {
            let mut variables = run.variables.clone();
            variables.insert(variable.into(), "7".into());
            self.runs.known::<String>(&Run { variables: &variables, ..*run }).is_some()
        }
    }

    #[test]
    fn documentation_is_tested_once_too() {
        let changes: [(&str, &str, String, bool, bool); 15] = [
            ("two", "README.md", "nobody reads this".into(), true, true),
            ("two", "leaf/src/lib.rs", SOURCE.replace("here", "there"), true, true),
            ("two", "leaf/src/lib.rs", format!("{SOURCE}#[cfg(test)]\nmod tests {{}}\n"), true, true),
            ("two", "leaf/src/lib.rs", SOURCE.replace("one();", "one( );"), false, false),
            ("two", "leaf/src/lib.rs", SOURCE.replace("    1", "    2"), false, false),
            ("two", "leaf/src/lib.rs", format!("// Now it is below.\n{SOURCE}"), false, false),
            // An example can print this one, or go through that folder.
            ("two", "leaf/README.md", "// What it was.\n".into(), false, false),
            ("two", "leaf/data/another.txt", String::new(), false, false),
            ("two", BELOW, library("deep, with more", "code of deep"), false, false),
            // Whoever only wants to know what there is to test does not run any of this.
            ("two", BELOW, library("deep", "other code"), false, true),
            ("two", &BELOW.replace(".rlib", ".launch.chispa"), "ours".into(), true, true),
            ("two", &BELOW.replace("libdeep", "libdeeper"), library("another", ""), false, false),
            (".", "toolchain/lib/librustc_driver.dylib", "a newer one".into(), false, false),
            (".", "toolchain/lib/rustlib/mine/lib/libstd.rlib", "a newer one".into(), false, false),
            (TOOLS, "usr/bin/ld", "a newer one".into(), false, false),
        ];
        for (place, file, text, is_known, is_known_if_empty) in changes {
            for (is_empty, is_known) in [(false, is_known), (true, is_known_if_empty)] {
                let desk = Desk::with_documentation();
                desk.documents(Seen::default(), is_empty).unwrap();
                assert!(desk.is_documented("one") && desk.is_documented("two"));
                assert!(desk.known("two").is_none(), "that is another program");
                desk.write(place, file, &text);
                assert_eq!(desk.is_documented("two"), is_known, "{file}: {text}, and empty: {is_empty}");
            }
        }
    }

    #[test]
    fn another_compiler_while_it_was_running_is_not_kept_either() {
        let desk = Desk::with_documentation();
        let kept = desk.document("one", &["--test"], |run| {
            let look = Look::new(&desk.runs, run).unwrap();
            desk.write(".", "toolchain/lib/librustc_driver.dylib", "a newer one");
            desk.runs.keep_seen(run, &look, desk.read(Seen::default()), false, &"")
        });
        assert!(kept.unwrap_err().contains("while it was running"));
    }

    /// What its own programs do is the same whatever the others are called.
    #[test]
    fn rustdoc_can_go_through_all_the_variables_and_what_it_tests_cannot() {
        for (who, is_known) in [("toolchain/bin/rustdoc", true), ("an example", false)] {
            let desk = Desk::with_documentation();
            desk.documents(Seen { all_variables: [desk.root(who)].into(), ..Seen::default() }, false).unwrap();
            let is_known_with =
                |name| desk.document("two", &["--test", "src/lib.rs"], |run| desk.is_known_with(run, name));
            assert!(is_known_with("SESSION"));
            assert_eq!(is_known_with("RUST_LOG"), is_known, "{who}");
        }
    }

    #[test]
    fn what_the_linker_looks_at_has_to_be_known() {
        let desk = Desk::with_documentation();
        // Only a Mac has the second one.
        let programs = ["/usr/bin/cc", "/usr/bin/xcrun"].map(PathBuf::from);
        let links = || Seen { known: programs.iter().filter(|it| it.exists()).cloned().collect(), ..Seen::default() };
        assert!(desk.documents(links(), false).is_ok());
        let args = ["--test", "-C", "link-arg=/t/z.o"];
        let kept = |seen: Seen| desk.document("one", &args, |run| desk.keep(run, desk.read(seen), false));
        assert!(kept(links()).unwrap_err().contains("link"));
        assert!(kept(Seen::default()).is_ok(), "nobody has linked anything");
    }

    #[test]
    fn its_own_directories_are_known_by_all_their_names() {
        let desk = Desk::new();
        let link = desk.dir.path().join("link");
        std::os::unix::fs::symlink(desk.root("one"), &link).unwrap();
        let own = desk.run("one", &[], |run| own_directories(&Run { temporary: Some(&link), ..*run }));
        assert_eq!(own, [link, desk.root("one")]);
    }
}
