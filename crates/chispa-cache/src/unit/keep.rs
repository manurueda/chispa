//! Keeps what a compile made for the next one who needs it.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::path::Path;

use chispa_link::Recipe;
use chispa_store::Digest;
use memchr::memmem;

use super::{Fresh, Looked, Outputs, Unit};
use crate::arguments::{Product, Reason};
use crate::compiler::Compiled;
use crate::dep_info::DepInfo;
use crate::inputs::Inputs;
use crate::macros::Blind;
use crate::message::Message;
use crate::queue::Build;
use crate::record::{Record, Said, Tie};
use crate::{archive, inputs, libraries, mach, program, room, ties};

/// Why most of the results that are only good where they were made are.
const INSIDE: &str = "it has its own directory inside";

impl Unit<'_> {
    /// Keeps a result, if we understand everything that the compile did. Says why only this worktree can use
    /// it, if that is so.
    pub fn keep(&self, fresh: Fresh, build: &Build) -> Result<Option<Reason>, Reason> {
        let kept = self.keep_result(fresh, build);
        self.save_notes();
        kept
    }

    fn keep_result(&self, fresh: Fresh, build: &Build) -> Result<Option<Reason>, Reason> {
        let is_too_much = (self.is_edit() && self.compile.makes == Product::Program).then(|| {
            "a program is only kept the first time, because it is large and changes with every edit".to_owned()
        });
        if let Some(why) = is_too_much.as_ref().filter(|_| !self.can_link()) {
            return Err(why.clone());
        }
        let Fresh { compiled, messages, from_nothing, started, seen, outputs, .. } = fresh;
        let Outputs { stored, names, lender, .. } = outputs;
        let seen = seen.map_err(|why| match why {
            Blind::Lost(why) => why,
            Blind::Outside => "our library did not start".into(),
        })?;
        let Compiled { stdout, cost, .. } = compiled;
        let messages: Vec<_> = messages.into_iter().filter(|it| !it.is_about_the_machine()).collect();
        if messages.iter().any(Message::names_a_file) {
            return Err("a message names a file that is only here".into());
        }
        let ready = messages.iter().filter_map(|it| match it {
            Message::Ready { name, emit } => Some((name.as_str(), emit.as_str())),
            Message::Text(_) => None,
        });
        let (lists, outputs): (Vec<_>, Vec<_>) = ready.partition(|(_, emit)| *emit == "dep-info");
        let &[(list, _)] = lists.as_slice() else { return Err("rustc did not say what it read".into()) };
        let stdout = String::from_utf8(stdout).map_err(|_| "it printed something that is not text")?;
        let Looked { read, inputs, state, sources, opened } = self.looked_at(list, seen, started)?;
        if let Some(file) = self.assembles_files(&read) {
            return Err(format!("{file} may have the assembler read a file that nobody names"));
        }
        let is_drawn = messages.iter().any(|it| matches!(it, Message::Text(_)));
        let said = Said {
            width: is_drawn.then(|| self.compile.width.clone().unwrap_or_default()),
            list: (list.into(), read.with_paths(|it| self.here.roots.neutral(it))),
            messages: messages.clone(),
            stdout,
            cost,
        };
        // Without this the next one would only be slower. After Cargo has ended, the objects may be somebody else's.
        let can_link = self.can_link() && build.is_wanted();
        let objects = can_link.then(|| self.leave_objects(&inputs, state, &said).ok()).flatten();
        if let Some(why) = is_too_much {
            return Err(why);
        }

        let outputs: Vec<_> = outputs.iter().map(|(name, _)| *name).collect();
        let unreadable = |error: io::Error| format!("it cannot be read: {error}");
        let own = self.tie(&read, opened.as_ref(), &said).map_err(unreadable)?;
        let inside = self.are_inside(outputs.iter().map(|it| self.output(it))).map_err(unreadable)?;
        let why = own.or(inside.then_some(INSIDE));
        let mut kept = Vec::new();
        for name in outputs {
            let early = stored.iter().find(|(early, _)| early == name).cloned();
            let output = early.map_or_else(|| self.put(name), Ok);
            kept.push(output.map_err(|error| format!("{name} cannot be stored: {error}"))?);
        }
        let recipe = objects.as_ref().and_then(|_| self.recipe().ok());
        // What only its libraries have inside is not in its objects, and whoever links them has his own libraries.
        let is_shared = |it: &Recipe| own.is_none() && self.are_inside(it.objects()).is_ok_and(|it| !it);
        let is_shared = recipe.as_ref().is_some_and(is_shared);
        let packed = self.is_for_people().then(|| self.pack(recipe.as_ref())).transpose();
        let packed = packed.map_err(|error| format!("its objects cannot be stored: {error}"))?.flatten();
        // Cargo lets nobody else write there until it ends. If it is still here, all that we have stored is ours.
        if !build.is_wanted() {
            return Err("Cargo ended before it did, and the next one may have written in the same places".into());
        }
        if let (true, Some(objects), Some(recipe), Some((_, archive))) = (is_shared, objects, &recipe, &packed) {
            let _ = self.share_objects(objects, recipe, *archive);
        }
        kept.extend(packed);
        let names = names.or_else(|| self.names(&sources).ok().filter(|_| self.is_still(&inputs, state)));
        let record = Record {
            tie: why.map(|why| Tie { to: self.here.roots.digest(), why: why.into() }),
            made_in: if self.is_for_people() { self.here.roots.paths_of_profile() } else { Vec::new() },
            from_nothing,
            placed: names.map(|it| it.placed),
            shows: names.map(|it| it.shows),
            outputs: kept,
            said,
        };
        let size = |(name, _): &(String, Digest)| fs::metadata(self.output(name)).map_or(0, |it| it.len());
        let size = record.outputs.iter().map(size).sum();
        let blobs: Vec<_> = record.outputs.iter().map(|(_, blob)| *blob).collect();
        self.name_twice(record.outputs.iter().map(|(name, _)| name.as_str()));
        let result = self.result(state);
        let recorded = self.store().and_then(|it| it.record(&result, &record, &blobs));
        recorded.and_then(|()| self.keep_list(&inputs)).map_err(|error| format!("it cannot be stored: {error}"))?;
        // Without this, the next version that is the same is only slower.
        let _ = names.map(|it| self.keep_same(it, &sources, result, &record.said));
        self.remember(&record, lender.as_ref());
        // Then the next one that stores something will notice that there is too much.
        let _ = room::grew(self.cache.place(), size);
        Ok(record.tie.map(|it| it.why))
    }

    /// Writes down what this crate looks at, if it is news. That is how the next one finds the result.
    fn keep_list(&self, inputs: &Inputs) -> io::Result<()> {
        let store = &self.cache.store;
        if store.records::<Inputs>(&self.key).first() == Some(inputs) {
            return Ok(());
        }
        store.record(&self.key, inputs, &[])
    }

    /// Whether somebody will run what this makes, and may want to know where it failed. The programs that
    /// only Cargo runs, and the libraries that only the compiler loads, keep the names that they had.
    pub(super) fn is_for_people(&self) -> bool {
        self.compile.makes == Product::Program && !self.compile.crate_name.starts_with("build_script_")
    }

    /// Stores the objects of a program, if it has any: those that debuggers look for, and those for whoever links it
    /// again.
    fn pack(&self, recipe: Option<&Recipe>) -> io::Result<Option<(String, Digest)>> {
        let (program, archive) = (self.output(&self.compile.stem()), self.output(&self.archive()));
        let mut objects = program::objects(&program)?;
        let others = recipe.into_iter().flat_map(Recipe::objects).filter(|it| !objects.iter().any(|own| own == it));
        objects.extend(others.map(Path::to_owned).collect::<Vec<_>>());
        if objects.is_empty() {
            return Ok(None);
        }
        archive::write(&objects, &archive)?;
        let blob = self.store()?.put(&archive);
        // Here the program uses the objects themselves.
        fs::remove_file(&archive)?;
        Ok(Some((self.archive(), blob?)))
    }

    /// Why a result is only good where it was made, by what the compiler read and said. What came out can say it too.
    fn tie(&self, read: &DepInfo, opened: Option<&BTreeSet<String>>, said: &Said) -> io::Result<Option<&'static str>> {
        let roots = self.here.roots;
        // What git knows about a worktree is somewhere else, under its name.
        let is_of_git = |it: &String| Path::new(it).components().any(|it| it.as_os_str() == ".git");
        if read.files.iter().any(is_of_git) {
            return Ok(Some("it reads the files of git, and each worktree has its own"));
        }
        for variable in &read.variables {
            if self.here.environment.get(variable).is_some_and(|it| roots.are_in(it.as_bytes()))
                && self.uses_value(&read.files, opened, variable)?
            {
                return Ok(Some(INSIDE));
            }
        }
        let is_said = said.messages.iter().any(|it| it.says_where(roots)) || roots.are_in(said.stdout.as_bytes());
        Ok(is_said.then_some(INSIDE))
    }

    /// The source that may have the assembler read other files, if there is one. Those that Cargo downloads have them
    /// with them, and nobody edits them.
    pub(super) fn assembles_files<'a>(&self, read: &'a DepInfo) -> Option<&'a String> {
        let assembles = |it: &&String| {
            // If it cannot be read, nobody knows.
            let source = inputs::read(&self.here.roots.path(it));
            source.map_or(true, |it| ties::assembles_files(&String::from_utf8_lossy(&it)))
        };
        read.files.iter().filter(|_| !self.here.roots.is_download).find(assembles)
    }

    /// Whether one of these files has a directory of this worktree inside.
    fn are_inside(&self, files: impl IntoIterator<Item: AsRef<Path>>) -> io::Result<bool> {
        for file in files {
            let file = File::open(file)?;
            if self.here.roots.are_in_file(&file, &mach::parts(&file)?)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether the code may do anything with a variable besides including a file.
    fn uses_value(&self, files: &[String], opened: Option<&BTreeSet<String>>, variable: &str) -> io::Result<bool> {
        let mut is_mentioned = false;
        for file in files {
            // Whatever is included can be code, also if its name does not say so.
            let source = inputs::read(&self.here.roots.path(file))?;
            if memmem::find(&source, variable.as_bytes()).is_none() {
                continue;
            }
            if ties::uses_value(&String::from_utf8_lossy(&source), variable) {
                return Ok(true);
            }
            is_mentioned = true;
        }
        // The macros of other crates that ask for `OUT_DIR` include what the build script generated. If one does
        // anything else with it, nobody knows.
        Ok(variable != "OUT_DIR" && (!is_mentioned || self.others_may_ask(opened, variable)))
    }

    /// Whether a macro of another crate may have asked for a variable too. rustc does not say how many did.
    fn others_may_ask(&self, opened: Option<&BTreeSet<String>>, variable: &str) -> bool {
        let Some(libraries) = opened else { return self.compile.can_use_others() };
        let mut others = libraries.iter().map(Path::new).filter(|it| !libraries::comes_with_the_compiler(it));
        others.any(|it| libraries::may_write(it, variable))
    }
}
