//! One compile: whether somebody has done it already, and what to keep if nobody has.

mod check;
mod keep;
mod link;
mod resume;
mod reuse;
mod same;
mod show;
mod stay;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use chispa_store::{Digest, Store};

use crate::arguments::{Compile, Product, Reason, with_out_dir};
use crate::audience::Audience;
use crate::cache::Cache;
use crate::clippy;
use crate::compiler::{self, Compiled, Compiler, has_crashed};
use crate::dep_info::{self, DepInfo};
use crate::inputs::{Environment, Here, Inputs};
use crate::key::Key;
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
use crate::{libraries, linker, linking, lookup, wrong};

pub(crate) use check::{Checked, How};
pub(crate) use reuse::Miss;
use same::Names;
use show::Lender;

/// A compile that can be shared, with all that is known before doing it.
pub(crate) struct Unit<'a> {
    cache: &'a Cache,
    here: Here<'a>,
    compiler: &'a Compiler,
    /// What Clippy goes by, if it is Clippy.
    opinion: Option<Digest>,
    compile: &'a Compile,
    /// Where the results of the package would be if the cache were wrong about it.
    wrong: PathBuf,
    toolchain: Toolchain,
    /// The name of what it is told to do.
    key: Digest,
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
}

impl<'a> Unit<'a> {
    /// Finds out what the compile depends on. It is an error if we cannot tell.
    pub fn new(
        compiler: &'a Compiler,
        compile: &'a Compile,
        roots: &'a Roots,
        environment: &'a Environment,
        cache: &'a Cache,
    ) -> Result<Self, Reason> {
        let toolchain = toolchain::of(&compiler.program, compile.target.as_deref(), &cache.store)?;
        let mut tools = vec![toolchain.identity];
        if compile.makes != Product::Library {
            tools.push(linker::identity(environment)?);
        }
        let opinion = compiler.is_clippy().then(|| clippy::opinion(environment, roots)).transpose()?;
        let package = environment.get("CARGO_MANIFEST_DIR").map(String::as_str).unwrap_or_default();
        let package = roots.name(package);
        let place = |it: &Cache| wrong::place(&it.root, environment, &package);
        if cache.all().any(|it| place(it).exists()) {
            return Err("the cache was wrong about this package before".into());
        }
        let notes = match roots.is_download {
            true => Notes::default(),
            false => Notes::new(compile.out_dir.join(format!("{}.chispa", compile.stem()))),
        };
        let here = Here::new(roots, environment, &cache.secret, notes);
        let (key, libraries) = (lookup::key(compile, &tools, opinion, &here), lookup::libraries(compile, &here)?);
        let faces = Faces::new(environment);
        let wrong = place(cache);
        Ok(Self { cache, here, compiler, opinion, compile, wrong, toolchain, key, libraries, faces })
    }

    /// The name of what comes out, given how all that the compiler looks at is.
    fn result(&self, state: Digest) -> Digest {
        let mut key = Key::new("result");
        for (what, digest) in [("compile", self.key), ("libraries", self.libraries), ("inputs", state)] {
            key.add(what, &digest.to_string());
        }
        key.digest()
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

    /// Runs the compiler, as Cargo asked for except for the directories that it writes into its outputs. It
    /// is an error if it did not run.
    pub fn compile(&self, args: &[String], build: &Build, turn: Option<Turn>) -> Result<Fresh, Reason> {
        let brought = self.bring_session(args);
        let from_nothing = brought.is_none() && !self.is_remembered();
        let mut audience = Audience::new(brought.is_some());
        let mut fresh = self.compile_once(args, build, turn.as_ref(), &mut audience)?;
        if fresh.is_our_fault() {
            // The library was damaged, and there is a new one now.
            fresh = self.compile_once(args, build, turn.as_ref(), &mut audience)?;
        }
        (fresh.resumed, fresh.from_nothing) = (brought.is_some(), from_nothing);
        if let Some(session) = brought.filter(|_| has_crashed(fresh.status())) {
            self.forget_session(&session);
            audience.start_again();
            fresh = self.compile_once(args, build, turn.as_ref(), &mut audience)?;
        }
        audience.leave();
        // The next one can start while we keep this.
        if let Some(turn) = turn {
            turn.end(fresh.compiled.memory);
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
        let started = Moment::now();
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
        let compiled = compiled.map_err(did_not_start)?;
        // It failed before its library was there, so nobody needs the rest of what it made.
        messages[told..].iter().filter(|it| matches!(it, Message::Text(_))).for_each(|it| self.tell(audience, it));
        let seen = macros.map_or_else(|| self.unseen(), |it| it.seen());
        Ok(Fresh { compiled, messages, resumed: false, from_nothing: false, started, seen, outputs })
    }

    /// The compiler, once it has been told what Cargo asked for except for the directories that it writes into its outputs.
    fn command(&self, args: &[String]) -> Result<Command, Reason> {
        let mut command = self.compiler.command();
        // Ours come first, because the last one wins and that is for the person to decide.
        command.args(self.here.roots.neutral_options());
        if self.can_link() {
            self.forget_objects().map_err(|error| format!("its object files cannot be forgotten: {error}"))?;
            // Without it, the compiler will do it the next time too.
            let _ = linking::linker(&self.cache.root).map(|it| command.arg("-C").arg(linker_option(&it)));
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
        if self.compiler.is_clippy() {
            return Err(Blind::Lost("we cannot see here whether Clippy asks Cargo something".into()));
        }
        // We trust what Cargo downloads, as every other cache does with everything.
        if !self.here.roots.is_download && self.may_run_macros() {
            return Err(Blind::Lost("we cannot see what its macros do here".into()));
        }
        Ok(Seen::default())
    }

    /// Hears that an output is ready. Cargo does not know yet, and whoever starts because of it asks for its digest at
    /// once.
    fn ready(&self, outputs: &mut Outputs, name: &str, seen: impl FnOnce() -> Result<Seen, Blind>, started: Moment) {
        match kind(name) {
            Some(Kind::Metadata) => {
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
        outputs.names = looked.and_then(|it| self.names(&it.sources).ok());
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
        watched.files.extend(self.libraries_for_the_linker(&seen)?);
        watched.add(seen, roots);
        let (inputs, state) = Inputs::take(watched, &self.here, started)?;
        if self.opinion.is_some_and(|it| clippy::opinion(self.here.environment, roots) != Ok(it)) {
            return Err("the configuration of Clippy changed while it was working".into());
        }
        let sources = Sources::new(&self.compile.source, &read, &by_macros, &inputs, roots);
        Ok(Looked { read, inputs, state, sources })
    }

    /// Whether everything that a compile looked at is as it was then. Whoever gives a version a name reads it again, so
    /// this comes after: if somebody has changed it in the meantime, that is the name of another version.
    fn is_still(&self, inputs: &Inputs, state: Digest) -> bool {
        inputs.state(&self.here) == state
    }

    /// The names of the libraries that the linker gets and Cargo does not name.
    fn libraries_for_the_linker(&self, seen: &Seen) -> Result<BTreeSet<String>, Reason> {
        let Compile { makes, dependencies, .. } = self.compile;
        if *makes == Product::Library || !self.compile.can_use_others() {
            return Ok(BTreeSet::new());
        }
        libraries::linked(dependencies, seen, self.here.roots)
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
        let Compile { externs, dependencies, .. } = self.compile;
        let is_named = || externs.iter().filter_map(|it| it.file.as_deref()).any(libraries::is_loadable);
        self.compile.can_use_others() && (is_named() || dependencies.iter().any(|it| libraries::may_have_macros(it)))
    }

    /// Leaves what we know about this crate for the next time. Without it that would only be slower.
    fn save_notes(&self) {
        let _ = self.here.notes.save();
    }

    fn output(&self, name: &str) -> PathBuf {
        self.compile.out_dir.join(name)
    }

    /// The directory of the outputs, as rustc hears of it. What it remembers depends on that, so then it is from where
    /// it runs, if that can be. In another worktree it is the same.
    fn out_dir(&self) -> &Path {
        let whole = &self.compile.out_dir;
        let from_here = self.compile.incremental.as_ref().and_then(|_| self.here.roots.below_here(whole));
        from_here.unwrap_or(whole)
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

/// How the compiler is told which linker to use.
fn linker_option(linker: &Path) -> OsString {
    let mut option = OsString::from("linker=");
    option.push(linker);
    option
}
