//! One compile: whether somebody has done it already, and what to keep if nobody has.
//!
//! `compile` in `serve` tries these in order, and the first one that can do it is the last:
//!
//! 1. One in a hundred of those that nobody waits for is compiled again, only to compare (`check`).
//! 2. The program that is here is the one that would come out (`link`, only on Macs and for quick answers).
//! 3. Somebody has compiled this from the same inputs (`reuse`).
//! 4. Somebody has compiled a version that is the same for rustc (`same`, only for quick answers).
//! 5. Somebody is compiling it now, or did while we waited for a turn. So once more the third one.
//! 6. The linker is enough, because the compiler would make the same object files (`link`, as in 2).
//! 7. The compiler runs. If it remembers nothing here, it starts from what it remembers in another worktree (`resume`).
//!
//! What comes out is kept if we understand all that the compiler did (`keep`), and what is right already is not touched
//! (`stay`). For quick answers there is one thing more. After an edit that others do not see, the crates above go on
//! seeing the metadata that they have already seen, so nothing has to be compiled there (`show`).

mod check;
mod keep;
mod link;
mod resume;
mod reuse;
mod same;
mod show;
mod stay;

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::Arc;

use chispa_store::{Digest, Store};

use crate::arguments::{Compile, Product, Reason, with_out_dir};
use crate::audience::Audience;
use crate::beside;
use crate::cache::Cache;
use crate::clippy;
use crate::compiler::{self, Compiled, Compiler, has_crashed};
use crate::dep_info::{self, DepInfo};
use crate::inputs::{Environment, Here, Inputs};
use crate::installed::Eyes;
use crate::key::Key;
use crate::linker::{self, Linker};
use crate::macros::{Blind, Macros};
use crate::message::Message;
use crate::notes::Notes;
use crate::queue::{Build, Turn};
use crate::relink::{Faces, Kind, kind};
use crate::roots::Roots;
use crate::sources::Sources;
use crate::stamp::Moment;
use crate::toolchain::{self, Toolchain};
use crate::watched::Watched;
use crate::watcher::Seen;
use crate::worker::Worker;
use crate::{libraries, lookup, question, wrong};

pub use check::is_one_to_check;
pub(crate) use check::{Checked, How};
pub(crate) use reuse::Miss;
use same::Names;
use show::Lender;

/// A compile that can be shared, with all that is known before doing it.
pub(crate) struct Unit<'a> {
    cache: &'a Cache,
    worker: Worker<'a>,
    here: Here<'a>,
    compiler: &'a Compiler,
    /// What Clippy goes by, if it is Clippy.
    opinion: Option<Digest>,
    pub compile: &'a Compile,
    /// Where the results of the package would be if the cache were wrong about it.
    wrong: PathBuf,
    toolchain: Toolchain,
    /// The linker, if it starts one.
    linker: Option<Linker>,
    /// The name of what it is told to do.
    key: Digest,
    /// The same whatever links it.
    told: Digest,
    /// The libraries that it has for that.
    libraries: Digest,
    /// What others have seen of the crates of this build, if what they have seen is good enough for them.
    faces: Option<Faces>,
}

/// What came out of a compile, and what we have to know to keep it.
pub(crate) struct Fresh {
    compiled: Compiled,
    messages: Vec<Message>,
    /// Whether rustc started from what it remembers in another worktree.
    resumed: bool,
    /// Whether it remembered nothing at all.
    from_nothing: bool,
    started: Moment,
    /// What its macros looked at, or why we do not know.
    seen: Result<Seen, Blind>,
    outputs: Outputs,
}

/// What we did with the outputs while the compiler was still working.
#[derive(Default)]
struct Outputs {
    /// The one that says what it read, which comes before the others.
    list: Option<String>,
    /// Those that are in the store.
    stored: Vec<(String, Digest)>,
    /// What this version of the crate is called, if we needed it.
    names: Option<Names>,
    /// What others will go on seeing of the crate, once rustc has finished with what it made. Until then nobody hears
    /// that its metadata are ready.
    waiting: Option<Lender>,
    /// What others go on seeing of the crate, if they do not see what rustc made.
    lender: Option<Lender>,
    /// Why nobody can use them, if it is our fault.
    trouble: Option<Reason>,
}

/// What a compile looked at.
struct Looked {
    read: DepInfo,
    inputs: Inputs,
    /// The name of how all of it was.
    state: Digest,
    sources: Sources,
    /// The libraries that the compiler opened, if we know.
    opened: Option<BTreeSet<String>>,
}

impl Fresh {
    pub fn status(&self) -> ExitStatus {
        self.compiled.status
    }

    /// The processor time that it needed, in milliseconds.
    pub fn cost(&self) -> u64 {
        self.compiled.cost
    }

    /// Whether the compiler started from what it remembers in another worktree.
    pub fn resumed(&self) -> bool {
        self.resumed
    }

    /// When the compiler started.
    pub fn started(&self) -> Moment {
        self.started
    }

    /// Whether what the compiler said is only true here. It remembers that too, and would say it again somewhere else.
    pub fn names_a_file(&self) -> bool {
        self.messages.iter().any(Message::names_a_file)
    }

    /// Why nobody can use what came out, although the compiler did its work.
    pub fn trouble(&self) -> Option<&str> {
        self.outputs.trouble.as_deref()
    }

    /// Whether the compiler did not even start, because of the library that we put in it.
    fn is_our_fault(&self) -> bool {
        self.seen == Err(Blind::Outside) && !self.status().success()
    }

    /// Whether the compiler failed because it has lost an object that it remembers, and not because of the code.
    fn lacks_an_object(&self) -> bool {
        !self.status().success() && self.messages.iter().any(Message::lacks_an_object)
    }
}

/// The compiler of a crate, and the linker if it starts one. `eyes` are for the [linker](linker::identity).
fn tools(
    compiler: &Compiler,
    compile: &Compile,
    environment: &Environment,
    cache: &Cache,
    eyes: &Eyes,
) -> Result<(Toolchain, Option<Linker>), Reason> {
    let target = compile.target.as_deref();
    toolchain::has(target, environment)?;
    let toolchain = toolchain::of(&compiler.program, target, &cache.store)?;
    let links = compile.makes.is_linked();
    toolchain.writes_in(&compile.out_dir, links)?;
    if links {
        linker::strips(compile, &toolchain, environment)?;
    }
    // The tests here have toolchains that are not real, for machines that are not there.
    if links && cfg!(not(test)) {
        linker::links_for(&toolchain.host, target)?;
    }
    Ok((toolchain, links.then(|| linker::identity(environment, eyes)).transpose()?))
}

impl<'a> Unit<'a> {
    /// Finds out what the compile depends on. It is an error if we cannot tell. If it belongs to a build, others may
    /// have seen some of that already.
    pub fn new(
        compiler: &'a Compiler,
        compile: &'a Compile,
        roots: &'a Roots,
        environment: &'a Environment,
        cache: &'a Cache,
        build: Option<&Build>,
        worker: Worker<'a>,
    ) -> Result<Self, Reason> {
        let eyes = Eyes::since(build.and_then(Build::started), &cache.store);
        let (toolchain, linker) = tools(compiler, compile, environment, cache, &eyes)?;
        let target = compile.target.as_deref();
        let processor = || question::processor(compiler, toolchain.identity, target, cache);
        let processor = compile.is_native().then(processor).transpose()?;
        let opinion = compiler.is_clippy().then(|| clippy::opinion(environment, roots)).transpose()?;
        let package = environment.get("CARGO_MANIFEST_DIR").map(String::as_str).unwrap_or_default();
        let package = roots.name(package);
        let place = |it: &Cache| wrong::place(&it.root, environment, &package);
        if cache.all().any(|it| place(it).exists()) {
            return Err("the cache was wrong about this package before".into());
        }
        let notes = match roots.is_download {
            true => Notes::default(),
            false => Notes::of(&compile.out_dir, &compile.stem()),
        };
        let digests = Arc::clone(&worker.digests);
        let here = Here { digests, ..Here::new(roots, environment, &cache.secret, notes) };
        let tools: Vec<_> = [toolchain.identity].into_iter().chain(processor).collect();
        let (told, libraries) = (lookup::key(compile, &tools, opinion, &here), lookup::libraries(compile, &here)?);
        let key = linker.as_ref().map_or(told, |it| lookup::with_linker(told, it.identity, &here));
        let faces = Faces::new(environment);
        let wrong = place(cache);
        Ok(Self {
            cache,
            worker,
            here,
            compiler,
            opinion,
            compile,
            wrong,
            toolchain,
            linker,
            key,
            told,
            libraries,
            faces,
        })
    }

    /// The compiler that Cargo wants for it.
    pub fn program(&self) -> &Path {
        &self.compiler.program
    }

    /// The name of what comes out, given how all that the compiler looks at is.
    fn result(&self, state: Digest) -> Digest {
        let mut key = Key::new("result");
        for (what, digest) in [("compile", self.key), ("libraries", self.libraries), ("inputs", state)] {
            key.add(what, &digest.to_string());
        }
        key.digest()
    }

    /// Whether the package is outside of its workspace, and what comes out has its whole path.
    pub fn is_outside(&self) -> bool {
        self.here.roots.package_outside().is_some()
    }

    /// Whether this crate has been compiled here before, so somebody is changing it or what it uses.
    fn is_edit(&self) -> bool {
        self.here.notes.exist()
    }

    /// Where the result goes.
    fn store(&self) -> io::Result<&Store> {
        let edits = || self.cache.edits().ok_or_else(|| io::Error::other("there is no store for edits"));
        if self.is_edit() { edits() } else { Ok(&self.cache.store) }
    }

    fn links_on_linux(&self) -> bool {
        cfg!(target_os = "linux") && self.linker.is_some()
    }

    /// Runs the compiler, as Cargo asked for except for the directories that it writes into its outputs. It
    /// is an error if it did not run.
    pub fn compile(&self, args: &[String], build: &Build, turn: Option<Turn>) -> Result<Fresh, Reason> {
        if self.links_on_linux() {
            // There a linker that the compiler was just starting can escape from whoever only ends the compiler, and it
            // would write over the next build. If nobody can look after it, it is as without us.
            let _ = build.end_when_unwanted();
        }
        let brought = self.bring_session(args);
        let from_nothing = brought.is_none() && !self.is_remembered();
        let mut audience = Audience::new(brought.is_some());
        let mut fresh = self.compile_once(args, build, turn.as_ref(), &mut audience)?;
        if fresh.is_our_fault() {
            // The library was damaged, and there is a new one now.
            fresh = self.compile_once(args, build, turn.as_ref(), &mut audience)?;
        }
        (fresh.resumed, fresh.from_nothing) = (brought.is_some(), from_nothing);
        let at_fault = match brought {
            Some(session) if has_crashed(fresh.status()) => Some(session),
            _ if fresh.lacks_an_object() => self.own_session(args),
            _ => None,
        };
        if let Some(session) = at_fault {
            self.forget_session(&session);
            audience.start_again();
            fresh = self.compile_once(args, build, turn.as_ref(), &mut audience)?;
        }
        audience.leave();
        // The next one can start while we keep this.
        if let Some(turn) = turn {
            turn.end(fresh.status(), fresh.compiled.memory);
        }
        if fresh.is_our_fault() { Err("the compiler did not start with our library in it".into()) } else { Ok(fresh) }
    }

    fn compile_once(
        &self,
        args: &[String],
        build: &Build,
        turn: Option<&Turn>,
        audience: &mut Audience,
    ) -> Result<Fresh, Reason> {
        let started = Moment::on_disk_of(&self.compile.out_dir);
        let did_not_start = |error| format!("the compiler did not start: {error}");
        let mut command = self.command(args)?;
        let macros = self.macros();
        if let Some(macros) = &macros {
            macros.enter(&mut command).map_err(did_not_start)?;
        }
        if let Some(turn) = turn {
            turn.limit(&mut command);
        }
        let (mut outputs, mut messages, mut told) = (Outputs::default(), Vec::new(), 0);
        let is_wanted = || build.is_wanted();
        let compiled = compiler::run(command, is_wanted, io::stdout(), |line| {
            let message = Message::read(line, self.out_dir());
            if let Message::Ready { name, .. } = &message {
                let seen = || macros.as_ref().map_or_else(|| self.unseen(), Macros::seen_so_far);
                self.ready(&mut outputs, name, seen, started);
            }
            messages.push(message);
            if outputs.waiting.is_none() {
                messages[told..].iter().for_each(|it| self.tell(audience, it));
                told = messages.len();
            }
        });
        if self.links_on_linux() {
            // Whoever ends the compiler only looks for what is below it, and its linker may be ours by now.
            build.end_all_if_unwanted();
        }
        let compiled = compiled.map_err(did_not_start)?;
        // It failed before its library was there, so nobody needs the rest of what it made.
        messages[told..].iter().filter(|it| matches!(it, Message::Text(_))).for_each(|it| self.tell(audience, it));
        let seen = macros.map_or_else(|| self.unseen(), |it| it.seen());
        Ok(Fresh { compiled, messages, resumed: false, from_nothing: false, started, seen, outputs })
    }

    /// The compiler, once it has been told what Cargo asked for except for the directories that it writes into its
    /// outputs.
    fn command(&self, args: &[String]) -> Result<Command, Reason> {
        let mut command = self.compiler.command();
        // Ours come first, because the last one wins and that is for the person to decide.
        command.args(self.here.roots.neutral_options());
        if self.can_link() {
            self.forget_objects().map_err(|error| format!("its object files cannot be forgotten: {error}"))?;
            self.link_through_us(&mut command);
        }
        command.args(with_out_dir(args, self.out_dir())?);
        Ok(command)
    }

    /// Passes on something that the compiler says.
    fn tell(&self, audience: &mut Audience, message: &Message) {
        audience.tell(message.line(&self.compile.out_dir, self.here.roots));
    }

    /// What its macros looked at if we do not watch them, which is nothing if there are none.
    fn unseen(&self) -> Result<Seen, Blind> {
        let lost = |why: &str| Err(Blind::Lost(why.into()));
        if self.compiler.is_clippy() {
            return lost("we cannot see here whether Clippy asks Cargo something");
        }
        if !self.may_run_macros() {
            return Ok(Seen::default());
        }
        if !self.here.roots.is_download {
            return lost("we cannot see what its macros do here");
        }
        // A download is compiled in its own folder, which is the same for everybody. But if it has a build script,
        // Cargo also says where it builds, and from there the way up leads to this worktree.
        if self.here.environment.contains_key("OUT_DIR") {
            return lost("its macros know where Cargo builds, and we cannot see what they do here");
        }
        // The rest we trust, as every other cache does with everything.
        Ok(Seen::default())
    }

    /// Hears that an output is ready. Cargo does not know yet, and whoever starts because of it asks for its digest at
    /// once.
    fn ready(&self, outputs: &mut Outputs, name: &str, seen: impl FnOnce() -> Result<Seen, Blind>, started: Moment) {
        match kind(name) {
            Some(Kind::Metadata) => {
                // Without it, it is as without us.
                let _ = self.renew_metadata(name, started);
                let Ok(made) = self.put(name) else { return };
                self.find_lender(outputs, made.1, seen, started);
                outputs.stored.push(made);
            }
            Some(Kind::Library) => {
                if let Some(lender) = outputs.waiting.take() {
                    self.lend(outputs, lender, name);
                }
            }
            None if outputs.list.is_none() => {
                // Without its whole names, what is in it is still right.
                let _ = dep_info::name_outputs(&self.output(name), self.out_dir(), &self.compile.out_dir);
                outputs.list = Some(name.into());
            }
            None => {}
        }
    }

    /// Finds what others have already seen, if this version of the crate shows the same.
    ///
    /// They cannot have it yet. rustc takes its metadata back from where they are, for its library and for the next
    /// time, and it would take these for its own.
    fn find_lender(
        &self,
        outputs: &mut Outputs,
        made: Digest,
        seen: impl FnOnce() -> Result<Seen, Blind>,
        started: Moment,
    ) {
        let Some(list) = outputs.list.as_ref().filter(|_| self.may_have_lender()) else { return };
        let looked = seen().ok().and_then(|seen| self.looked_at(list, seen, started).ok());
        // That reads them again, and somebody can have changed one just before.
        let names = |it: Looked| self.names(&it.sources).ok().filter(|_| self.is_still(&it.inputs, it.state));
        outputs.names = looked.and_then(names);
        outputs.waiting = outputs.names.and_then(|it| self.lender(it.shows, made)).filter(|it| self.prepare(it));
    }

    /// Shows others what they have already seen, now that the library is ready. If we cannot, they see what rustc made.
    fn lend(&self, outputs: &mut Outputs, lender: Lender, library: &str) {
        // Afterwards it is not what rustc made any more, and nobody else can have it.
        let Ok(made) = self.put(library) else { return };
        let metadata = outputs.stored.iter().find(|(name, _)| kind(name) == Some(Kind::Metadata));
        if metadata.is_some_and(|(name, _)| self.lend_metadata(&lender, name).is_ok()) {
            // It has to have the same ones.
            let lent = self.lend_to_library(&lender, library, Some(made.1));
            outputs.trouble = lent.err().map(|error| format!("{library} cannot be written: {error}"));
            outputs.lender = Some(lender);
        }
        outputs.stored.push(made);
    }

    /// All that the compile looked at. It is an error if any of it has changed since it started.
    fn looked_at(&self, list: &str, seen: Seen, started: Moment) -> Result<Looked, Reason> {
        let text = fs::read_to_string(self.output(list)).map_err(|error| format!("{list} cannot be read: {error}"))?;
        let (read, roots) = (DepInfo::read(&text, self.here.environment)?, self.here.roots);
        let by_macros: BTreeSet<_> = seen.files.iter().map(|it| roots.name(it)).collect();
        let mut watched = Watched::new(&read, roots);
        watched.files.extend(self.libraries_inside(&seen)?);
        let opened = seen.opened.clone();
        watched.add(seen, roots);
        // They would be in the code, and what is only checked has none.
        if !self.is_for_others_to_use() {
            watched.dates.clear();
        }
        let (inputs, state) = Inputs::take(watched, &self.here, started)?;
        if self.opinion.is_some_and(|it| clippy::opinion(self.here.environment, roots) != Ok(it)) {
            return Err("the configuration of Clippy changed while it was working".into());
        }
        let sources = Sources::new(&self.compile.source, &read, &by_macros, &inputs, roots);
        Ok(Looked { read, inputs, state, sources, opened })
    }

    /// Whether the tools and the libraries are still the ones in the name of this compile. We read them before it waits
    /// for its turn, which can take minutes, and it is only when it runs that it takes what is there.
    fn is_given_the_same(&self) -> bool {
        let eyes = Eyes::of_ones_own(&self.cache.store);
        let tools = tools(self.compiler, self.compile, self.here.environment, self.cache, &eyes);
        tools.is_ok_and(|(toolchain, linker)| toolchain == self.toolchain && linker == self.linker)
            && lookup::libraries(self.compile, &self.here).is_ok_and(|it| it == self.libraries)
    }

    /// Makes sure that the linker has found all the libraries where we looked before.
    fn finds_libraries(&self, outputs: &[String]) -> Result<(), Reason> {
        let Some(linker) = self.linker.as_ref().filter(|_| self.links_on_linux()) else { return Ok(()) };
        let ours = toolchain::folders(&self.compiler.program, self.compile.target.as_deref(), &self.toolchain.host);
        let given = self.compile.searched.iter().chain(&ours).filter_map(|it| fs::canonicalize(it).ok());
        let folders: Vec<_> = linker.folders.iter().cloned().chain(given).collect();
        let made: Vec<_> = outputs.iter().map(|it| self.output(it)).collect();
        linker::wanted::is_inside(&made, &folders)
    }

    /// Whether everything that a compile looked at is as it was then. Whoever gives a version a name reads it again, so
    /// this comes after: if somebody has changed it in the meantime, that is the name of another version.
    fn is_still(&self, inputs: &Inputs, state: Digest) -> bool {
        inputs.state(&self.here) == state
    }

    /// The names of the libraries that end up in what it makes, and that Cargo does not name.
    fn libraries_inside(&self, seen: &Seen) -> Result<BTreeSet<String>, Reason> {
        let Compile { makes, dependencies, out_dir, .. } = self.compile;
        // Cargo names that folder in `LD_LIBRARY_PATH`, so the linker of Linux looks there also for whoever uses no
        // other crate. It is never the same twice.
        let looks_there = self.links_on_linux() && libraries::are_together(dependencies);
        if *makes == Product::Library || !self.compile.can_use_others() && !looks_there {
            return Ok(BTreeSet::new());
        }
        libraries::linked(dependencies, out_dir, self.compile.gets_metadata_apart(), seen, self.here.roots)
    }

    /// A way to see what macros do, what Clippy starts and which libraries the linker will get, if there may be any and
    /// we have one.
    fn macros(&self) -> Option<Macros> {
        let log = self.output(&format!("{}.watched", self.compile.stem()));
        let macros = || Macros::new(&self.cache.root, log, &self.toolchain.host, self.here.environment);
        // Any other crate can bring some macros, and looking for them takes longer than watching.
        (self.compile.can_use_others() || self.compiler.is_clippy()).then(macros).flatten()
    }

    /// Whether the crate can get at a macro, its own or one that comes through another crate.
    fn may_run_macros(&self) -> bool {
        let Compile { externs, dependencies, out_dir, .. } = self.compile;
        let is_named = || externs.iter().filter_map(|it| it.file.as_deref()).any(libraries::is_loadable);
        self.compile.can_use_others() && (is_named() || libraries::may_have_macros(dependencies, out_dir))
    }

    /// Leaves what we know about this crate for the next time. Without it that would only be slower.
    fn save_notes(&self) {
        let _ = self.here.notes.save();
    }

    fn output(&self, name: &str) -> PathBuf {
        self.compile.out_dir.join(name)
    }

    /// A file for the next time that somebody compiles the crate here, with the name of the crate and this ending.
    fn ours(&self, ending: &str) -> PathBuf {
        beside::ours(&self.compile.out_dir).join(format!("{}.{ending}", self.compile.stem()))
    }

    /// The directory of the outputs, as rustc hears of it. What it remembers depends on that, so then it is from where
    /// it runs, if that can be. In another worktree it is the same. But a dynamic library says where it is to whoever
    /// is linked with it, and that has to be the whole path.
    fn out_dir(&self) -> &Path {
        let whole = &self.compile.out_dir;
        let is_shorter = self.compile.incremental.is_some() && self.compile.makes != Product::Dynamic;
        is_shorter.then(|| self.here.roots.below_here(whole)).flatten().unwrap_or(whole)
    }

    /// Stores an output, and writes down its digest for those who use it.
    fn put(&self, name: &str) -> io::Result<(String, Digest)> {
        let file = self.output(name);
        let blob = self.store()?.put(&file)?;
        self.here.digests.learn(&[(file, blob)])?;
        Ok((name.into(), blob))
    }

    /// The name of the archive with the objects of a program.
    fn archive(&self) -> String {
        format!("{}.objects.a", self.compile.stem())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arguments::Extern;
    use crate::linking;
    use crate::relink::RELINK_VARIABLE;

    /// Leaves in a folder a compiler that only says who it is, and something that looks like a linker.
    fn compiler(folder: &Path) -> Compiler {
        let program = toolchain::testing::compiler(folder, "");
        linker::testing::tools(folder);
        Compiler::split(&[program.display().to_string()]).unwrap().0
    }

    /// Does something with a compile in a worktree, which has a cache and a compiler of its own.
    pub(super) fn with_unit(worktree: &Path, compile: &Compile, more: &[(&str, PathBuf)], test: impl FnOnce(&Unit)) {
        let path = |it: &str| worktree.join(it);
        let (compiler, cache) = (compiler(&path("tools")), Cache::open(&path("cache"), &path("cache")).unwrap());
        let usual = [("PATH", "/usr/bin".into()), ("DEVELOPER_DIR", path("tools"))];
        let all = usual.iter().chain(more).map(|(name, value)| ((*name).to_owned(), value.display().to_string()));
        let (environment, roots) = (all.collect(), Roots::of_member(worktree));
        let unit = Unit::new(&compiler, compile, &roots, &environment, &cache, None, Worker::default());
        test(&unit.unwrap());
    }

    /// Does something with a program, and with its target directory, in each layout of Cargo. Until 1.100 all the
    /// crates of a profile have their outputs together.
    pub(super) fn in_each_layout(test: impl Fn(&Unit, &Path)) {
        for out_dir in ["target/debug/deps", "target/debug/build/tool/2bc67de9803cd479/out"] {
            let dir = tempfile::tempdir().unwrap();
            let path = |it: &str| dir.path().join(it);
            let out_dir = path(out_dir);
            [&out_dir, &out_dir.with_file_name("fingerprint")].iter().for_each(|it| fs::create_dir_all(it).unwrap());
            let compile = Compile { crate_name: "tool".into(), makes: Product::Program, out_dir, ..Compile::default() };
            let more = [(RELINK_VARIABLE, path("target/relink"))];
            with_unit(dir.path(), &compile, &more, |unit| test(unit, &path("target")));
        }
    }

    /// Cargo gives a program the folders of all that its libraries use, and names only its own ones.
    #[test]
    fn what_has_its_libraries_inside_depends_on_those_that_nobody_names_too() {
        let dir = tempfile::tempdir().unwrap();
        let build = |file: &str| dir.path().join("target/debug/build").join(file);
        for library in ["mid/1/out/libmid.rlib", "leaf/2/out/libleaf.rlib"] {
            fs::create_dir_all(build(library).parent().unwrap()).unwrap();
            fs::write(build(library), "").unwrap();
        }
        let inside = |makes: Product| {
            let mid = Extern { name: "mid".into(), file: Some(build("mid/1/out/libmid.rlib")) };
            let compile = Compile {
                makes,
                out_dir: build("tool/3/out"),
                externs: vec![mid],
                dependencies: vec![build("mid/1/out"), build("leaf/2/out")],
                ..Compile::default()
            };
            let mut inside = BTreeSet::new();
            with_unit(dir.path(), &compile, &[], |unit| inside = unit.libraries_inside(&Seen::default()).unwrap());
            inside
        };
        let all = ["<profile>/build/leaf/2/out/libleaf.rlib", "<profile>/build/mid/1/out/libmid.rlib"];
        assert_eq!(inside(Product::Bundle), all.map(str::to_owned).into());
        assert!(inside(Product::Library).is_empty(), "it only reads what they show");
    }

    /// If it does not, all of a program is linked after each edit in it, and nothing says so.
    #[test]
    fn the_linker_finds_the_notes_of_a_program_in_each_layout_of_cargo() {
        in_each_layout(|unit, _| {
            let program = unit.output(&unit.compile.stem());
            assert!(linking::is_new(&program), "nobody has compiled {}", program.display());
            unit.save_notes();
            assert!(!linking::is_new(&program), "somebody has compiled {}", program.display());
        });
    }

    /// The compiler has ended, and we are still keeping what it made while somebody runs `cargo clean`.
    #[test]
    fn what_somebody_has_deleted_does_not_come_back() {
        in_each_layout(|unit, target| {
            let outputs = ["tool", "libtool.rlib"];
            outputs.iter().for_each(|it| fs::write(unit.output(it), "").unwrap());
            unit.name_twice(outputs);
            assert!(outputs.iter().all(|it| unit.second_name(it).exists()), "{}", unit.compile.out_dir.display());
            fs::remove_dir_all(target).unwrap();
            unit.name_twice(outputs);
            unit.save_notes();
            assert!(!target.exists(), "{}", unit.compile.out_dir.display());
        });
    }
}
