//! Keeps what a compile made for the next one who needs it.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::path::Path;

use chispa_link::Recipe;
use chispa_store::Digest;
use memchr::memmem;

use super::link::Objects;
use super::{Fresh, Looked, Outputs, Unit};
use crate::arguments::Reason;
use crate::compiler::Compiled;
use crate::dep_info::DepInfo;
use crate::inputs::Inputs;
use crate::macros::Blind;
use crate::message::Message;
use crate::queue::Build;
use crate::record::{Record, Said, Tie};
use crate::stamp::Moment;
use crate::watcher::Seen;
use crate::{archive, bitcode, inputs, libraries, mach, program, room, ties};

/// Why most of the results that are only good where they were made are.
const INSIDE: &str = "it has its own directory inside";

/// What a compile did, when we understand all of it.
struct Understood {
    looked: Looked,
    said: Said,
    /// The names of what it made, but for the list of what it read.
    outputs: Vec<String>,
}

impl Unit<'_> {
    /// Keeps a result, if we understand everything that the compile did. Says why only this worktree can use
    /// it, if that is so.
    pub fn keep(&self, fresh: Fresh, build: &Build) -> Result<Option<Reason>, Reason> {
        let kept = self.keep_result(fresh, build);
        self.save_notes();
        kept
    }

    fn keep_result(&self, fresh: Fresh, build: &Build) -> Result<Option<Reason>, Reason> {
        let large = self.compile.makes.name_if_large().filter(|_| self.is_edit());
        let is_too_much = large
            .map(|it| format!("{it} is only kept the first time, because it is large and changes with every edit"));
        if let Some(why) = is_too_much.as_ref().filter(|_| !self.can_link()) {
            return Err(why.clone());
        }
        let Fresh { compiled, messages, from_nothing, started, seen, outputs: ours, .. } = fresh;
        let Understood { looked, said, outputs } = self.understand(compiled, messages, seen, started)?;
        let Looked { read, inputs, state, sources, opened } = looked;
        // Without this the next one would only be slower. After Cargo has ended, the objects may be somebody else's.
        let can_link = self.can_link() && build.is_wanted();
        let objects = can_link.then(|| self.leave_objects(&inputs, state, &said).ok()).flatten();
        if let Some(why) = is_too_much {
            return Err(why);
        }

        let unreadable = |error: io::Error| format!("it cannot be read: {error}");
        let own = self.tie(&read, opened.as_ref(), &said).map_err(unreadable)?;
        let inside = self.are_inside(outputs.iter().map(|it| self.output(it))).map_err(unreadable)?;
        // We have read the sources again to know this, and somebody can have changed one just before.
        if !self.is_still(&inputs, state) {
            return Err("somebody has changed it since the compiler read it".into());
        }
        let why = own.or(inside.then_some(INSIDE));
        let Outputs { stored, names, lender, .. } = ours;
        let mut kept = Vec::new();
        for name in &outputs {
            let early = stored.iter().find(|(early, _)| early == name).cloned();
            let output = early.map_or_else(|| self.put(name), Ok);
            kept.push(output.map_err(|error| format!("{name} cannot be stored: {error}"))?);
        }
        kept.extend(self.keep_objects(&kept, objects, own.is_none(), build)?);
        let names = names.or_else(|| {
            let names = self.wants_names().then(|| self.names(&sources).ok()).flatten();
            names.filter(|_| self.is_still(&inputs, state))
        });
        let record = Record {
            tie: why.map(|why| Tie { to: self.here.roots.digest(), why: why.into() }),
            made_in: if self.compile.is_for_people() { self.here.roots.paths_of_profile() } else { Vec::new() },
            from_nothing,
            placed: names.map(|it| it.placed),
            shows: names.map(|it| it.shows),
            unnamed: self.may_want_names_later().then(|| sources.clone()),
            outputs: kept,
            said,
        };
        let size = |(name, _): &(String, Digest)| fs::metadata(self.output(name)).map_or(0, |it| it.len());
        let size = record.outputs.iter().map(size).sum();
        self.name_twice(record.outputs.iter().map(|(name, _)| name.as_str()));
        let result = self.result(state);
        self.write_down(&result, &record, &inputs).map_err(|error| format!("it cannot be stored: {error}"))?;
        // Without this, the next version that is the same is only slower.
        let _ = names.map(|it| self.keep_same(it, &sources, result, &record.said));
        self.remember(&record, lender.as_ref());
        // Then the next one that stores something will notice that there is too much.
        let _ = room::grew(self.cache.place(), size);
        Ok(record.tie.map(|it| it.why))
    }

    /// What a compile did, as whoever gets its result has to hear of it.
    fn understand(
        &self,
        compiled: Compiled,
        messages: Vec<Message>,
        seen: Result<Seen, Blind>,
        started: Moment,
    ) -> Result<Understood, Reason> {
        let seen = seen.map_err(|why| match why {
            Blind::Lost(why) => why,
            Blind::Outside => "our library did not start".into(),
        })?;
        let messages: Vec<_> = messages.into_iter().filter(|it| !it.is_about_the_machine()).collect();
        if messages.iter().any(Message::names_a_file) {
            return Err("a message names a file that is only here".into());
        }
        let ready = |is_list: bool| {
            let names = messages.iter().filter_map(|it| match it {
                Message::Ready { name, emit } if (emit == "dep-info") == is_list => Some(name.clone()),
                _ => None,
            });
            names.collect::<Vec<_>>()
        };
        let (Ok([list]), outputs) = (<[_; 1]>::try_from(ready(true)), ready(false)) else {
            return Err("rustc did not say what it read".into());
        };
        self.finds_libraries(&outputs)?;
        let stdout = String::from_utf8(compiled.stdout).map_err(|_| "it printed something that is not text")?;
        let looked = self.looked_at(&list, seen, started)?;
        if let Some(file) = self.assembles_files(&looked.read) {
            return Err(format!("{file} may have the assembler read a file that nobody names"));
        }
        if let Some(file) = self.names_any_file(&looked.read) {
            return Err(format!("{file} names a library that may not be called like one"));
        }
        if let Some(library) = self.assembles_files_of(&looked.inputs) {
            return Err(format!("{library} may have the assembler read a file that nobody names"));
        }
        // The last, because what is above is never shared, and whoever asks why wants to know that.
        if !self.is_given_the_same() {
            return Err("the compiler, the linker or a library changed while it waited or worked".into());
        }
        let said = Said {
            width: self.compile.width.clone(),
            list: (list, self.list_for_others(&looked.read)),
            messages,
            stdout,
            cost: compiled.cost,
        };
        Ok(Understood { looked, said, outputs })
    }

    /// The list of what the compiler read, where everybody finds their own files. Some macros name what they include by
    /// where it is behind a link.
    fn list_for_others(&self, read: &DepInfo) -> DepInfo {
        let roots = self.here.roots;
        read.with_paths(|it| roots.neutral(&roots.given(it)))
    }

    /// Stores the objects of what the linker made, and has them ready for other worktrees if they are good there.
    /// `is_free` says that nothing else ties the result to this one.
    fn keep_objects(
        &self,
        made: &[(String, Digest)],
        objects: Option<Objects>,
        is_free: bool,
        build: &Build,
    ) -> Result<Option<(String, Digest)>, Reason> {
        let recipe = objects.as_ref().and_then(|_| self.recipe().ok());
        // What only its libraries have inside is not in its objects, and whoever links them has his own libraries.
        let is_shared = |it: &Recipe| is_free && self.are_inside(it.objects()).is_ok_and(|it| !it);
        let is_shared = recipe.as_ref().is_some_and(is_shared);
        let packed = self.compile.is_for_people().then(|| self.pack(made, recipe.as_ref())).transpose();
        let packed = packed.map_err(|error| format!("its objects cannot be stored: {error}"))?.flatten();
        // Cargo lets nobody else write there until it ends. If it is still here, all that we have stored is ours.
        if !build.is_wanted() {
            return Err("Cargo ended before it did, and the next one may have written in the same places".into());
        }
        if let (true, Some(objects), Some(recipe), Some((_, archive))) = (is_shared, objects, &recipe, &packed) {
            let _ = self.share_objects(objects, recipe, *archive);
        }
        Ok(packed)
    }

    fn write_down(&self, result: &Digest, record: &Record, inputs: &Inputs) -> io::Result<()> {
        let blobs: Vec<_> = record.outputs.iter().map(|(_, blob)| *blob).collect();
        self.store()?.record(result, record, &blobs)?;
        self.keep_list(inputs)
    }

    /// Writes down what this crate looks at, if it is news. That is how the next one finds the result.
    fn keep_list(&self, inputs: &Inputs) -> io::Result<()> {
        let store = &self.cache.store;
        if store.records::<Inputs>(&self.key).first() == Some(inputs) {
            return Ok(());
        }
        store.record(&self.key, inputs, &[])
    }

    /// Stores the objects of what the linker made, if it has any: those that debuggers look for, and those for whoever
    /// links it again.
    fn pack(&self, made: &[(String, Digest)], recipe: Option<&Recipe>) -> io::Result<Option<(String, Digest)>> {
        let archive = self.output(&self.archive());
        let objects: io::Result<Vec<_>> = made.iter().map(|(name, _)| program::objects(&self.output(name))).collect();
        let mut objects = objects?.concat();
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

    /// The source that may have the assembler read other files, if there is one. What Cargo downloads has them with it,
    /// and nobody edits them. But if there is a build script, it can leave another one each time.
    pub(super) fn assembles_files<'a>(&self, read: &'a DepInfo) -> Option<&'a String> {
        let are_always_the_same = self.here.roots.is_download && !self.here.environment.contains_key("OUT_DIR");
        let assembles = |it: &&String| {
            // If it cannot be read, nobody knows.
            let source = inputs::read(&self.here.roots.path(it));
            source.map_or(true, |it| ties::assembles_files(&String::from_utf8_lossy(&it)))
        };
        read.files.iter().filter(|_| !are_always_the_same).find(assembles)
    }

    /// The source that may name a library that does not end like one, if rustc has a folder where it can find it.
    /// Downloads count too: the script of another one can leave it, and Cargo tells everybody above about its folder.
    fn names_any_file<'a>(&self, read: &'a DepInfo) -> Option<&'a String> {
        if self.compile.searched.is_empty() {
            return None;
        }
        let names = |it: &&String| {
            // If it cannot be read, nobody knows.
            let source = inputs::read(&self.here.roots.path(it));
            source.map_or(true, |it| ties::names_any_file(&String::from_utf8_lossy(&it)))
        };
        read.files.iter().find(names)
    }

    /// The library that may have the assembler read other files for this program, if there is one. With `lto` that only
    /// happens now, and in the library there is nothing of what they say. Those that Cargo downloads count too, because
    /// a build script can have left such a file.
    fn assembles_files_of(&self, inputs: &Inputs) -> Option<String> {
        if !self.compile.has_lto() {
            return None;
        }
        let roots = self.here.roots;
        let named = self.compile.externs.iter().filter_map(|it| Some(roots.name(&it.file.as_ref()?.to_string_lossy())));
        let libraries: BTreeSet<_> = named.chain(inputs.files().map(str::to_owned)).collect();
        let assembles = |it: &String| File::open(roots.path(it)).and_then(|it| bitcode::assembles_files(&it));
        // If it cannot be read, nobody knows.
        let mut libraries = libraries.into_iter().filter(|it| libraries::is_for_the_linker(it.as_ref()));
        libraries.find(|it| assembles(it).unwrap_or(true))
    }

    /// Whether one of these files has a directory of this worktree inside.
    fn are_inside(&self, files: impl IntoIterator<Item: AsRef<Path>>) -> io::Result<bool> {
        let roots = self.here.roots;
        for path in files {
            let (path, file) = (path.as_ref(), File::open(&path)?);
            let may_have_bitcode = libraries::is_for_the_linker(path) && self.compile.may_have_bitcode();
            if roots.are_in_file(&file, &mach::parts(&file)?)? || (may_have_bitcode && roots.are_in_bitcode(&file)?) {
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
        // The compiler reads the metadata of the crate itself back, and we know its sources.
        let own = format!("lib{}.rmeta", self.compile.stem());
        let is_another = |it: &&Path| !libraries::comes_with_the_compiler(it) && !it.ends_with(&own);
        libraries.iter().map(Path::new).filter(is_another).any(|it| libraries::may_write(it, variable))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::super::tests::with_unit;
    use super::*;
    use crate::arguments::{Compile, Extern, Product};

    /// Writes some files of a worktree.
    fn write(worktree: &Path, files: &[(&str, &str)]) {
        for (file, text) in files {
            let file = worktree.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
    }

    /// What rustc says of a compile that read these files and may have asked for a variable.
    fn read(files: &[&str], variable: Option<&str>) -> DepInfo {
        let each: String = files.iter().map(|it| format!("{it}:\n")).collect();
        let asked = variable.map(|it| format!("\n# env-dep:{it}\n")).unwrap_or_default();
        DepInfo::read(&format!("a.d: {}\n\n{each}{asked}", files.join(" ")), &Default::default()).unwrap()
    }

    fn compile(worktree: &Path) -> Compile {
        Compile { out_dir: worktree.join("target/debug/deps"), ..Compile::default() }
    }

    /// The first file, the first message and the first library of a crate say nothing, as those of most crates.
    #[test]
    fn whatever_says_where_it_was_made_ties_a_result_to_that_place() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &[
                ("src/lib.rs", "mod other;"),
                ("src/includes.rs", r#"include!(concat!(env!("OUT_DIR"), "/table.rs"));"#),
                ("src/says.rs", r#"pub const PLACE: &str = env!("OUT_DIR");"#),
            ],
        );
        let out = dir.path().join("target/debug/build/leaf/2bc67de9803cd479/out");
        with_unit(dir.path(), &compile(dir.path()), &[("OUT_DIR", out)], |unit| {
            let tie = |files: &[&str], variable: Option<&str>, messages: &[&str]| {
                let messages = messages.iter().map(|it| Message::Text((*it).into())).collect();
                let said = Said { width: None, list: Default::default(), messages, stdout: String::new(), cost: 0 };
                unit.tie(&read(files, variable), None, &said).unwrap()
            };
            let harmless = "a warning";
            assert_eq!(tie(&["src/lib.rs", "src/includes.rs"], Some("OUT_DIR"), &[harmless]), None);
            assert_eq!(tie(&["src/lib.rs", "src/says.rs"], Some("OUT_DIR"), &[]), Some(INSIDE));
            assert!(tie(&["src/lib.rs", ".git/HEAD"], None, &[]).unwrap().contains("the files of git"));
            let names_it = format!("a warning about {}/src/lib.rs", dir.path().display());
            assert_eq!(tie(&["src/lib.rs"], None, &[harmless, &names_it]), Some(INSIDE));
            // rustc says that somebody has asked for it, so the name was put together somewhere.
            assert!(unit.uses_value(&["src/lib.rs".into()], None, "PLACE").unwrap());
        });
    }

    #[test]
    fn whoever_has_the_target_directory_behind_a_link_leaves_others_a_list_of_their_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let [worktree, disk] = ["w", "disk"].map(|it| dir.path().canonicalize().unwrap().join(it));
        write(&disk, &[("debug/build/leaf/1/out/table", "")]);
        write(&worktree, &[("src/lib.rs", "")]);
        symlink(&disk, worktree.join("target")).unwrap();
        with_unit(&worktree, &compile(&worktree), &[], |unit| {
            for folder in [&disk, &worktree.join("target")] {
                let made = folder.join("debug/build/leaf/1/out/table").display().to_string();
                let list = unit.list_for_others(&read(&["src/lib.rs", &made], None));
                assert_eq!(list.files, ["src/lib.rs", "<profile>/build/leaf/1/out/table"], "{}", folder.display());
            }
        });
    }

    #[test]
    fn any_source_can_name_a_library_that_does_not_end_like_one() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &[("src/lib.rs", "mod native;"), ("src/native.rs", r#"#[link(name = ":native.bin")]"#)]);
        let sources = read(&["src/lib.rs", "src/native.rs"], None);
        let named = |searched: Vec<_>| {
            let mut named = None;
            let compile = Compile { searched, ..compile(dir.path()) };
            with_unit(dir.path(), &compile, &[], |unit| named = unit.names_any_file(&sources).cloned());
            named
        };
        assert_eq!(named(Vec::new()), None, "there is nowhere to look for it");
        assert_eq!(named(vec![dir.path().join("native")]).unwrap(), "src/native.rs");
        fs::remove_file(dir.path().join("src/native.rs")).unwrap();
        assert_eq!(named(vec![dir.path().join("native")]).unwrap(), "src/native.rs", "who knows what it said");
    }

    #[test]
    fn a_library_that_nobody_can_read_may_have_the_assembler_read_files_for_a_program_with_lto() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &[("target/debug/deps/liba.rlib", "nothing"), ("target/debug/deps/libb.rlib", "nothing")]);
        let compile = |settings: &[&str]| {
            let compile = compile(dir.path());
            let externs = ["a", "b"]
                .map(|it| Extern { name: it.into(), file: Some(compile.out_dir.join(format!("lib{it}.rlib"))) });
            let settings = settings.iter().map(|it| (*it).to_owned()).collect();
            // This one has all that it uses inside, and no linker makes it.
            Compile { makes: Product::Bundle, externs: externs.into(), settings, ..compile }
        };
        let library = dir.path().join("target/debug/deps/libb.rlib");
        for (settings, expected) in [(&["-Clto=fat"][..], Some("<profile>/deps/libb.rlib")), (&[][..], None)] {
            with_unit(dir.path(), &compile(settings), &[], |unit| {
                assert_eq!(unit.assembles_files_of(&Inputs::default()), None);
                fs::remove_file(&library).unwrap();
                assert_eq!(unit.assembles_files_of(&Inputs::default()).as_deref(), expected, "{settings:?}");
            });
            fs::write(&library, "nothing").unwrap();
        }
    }

    #[test]
    fn a_result_is_only_for_everybody_if_none_of_its_files_has_the_worktree_inside() {
        let dir = tempfile::tempdir().unwrap();
        let place = format!("made in {}", dir.path().display());
        write(dir.path(), &[("clean.o", "code"), ("placed.o", &place)]);
        let [clean, placed] = ["clean.o", "placed.o"].map(|it| dir.path().join(it));
        with_unit(dir.path(), &compile(dir.path()), &[], |unit| {
            assert!(!unit.are_inside([&clean, &clean]).unwrap());
            assert!(unit.are_inside([&clean, &placed]).unwrap() && unit.are_inside([&placed, &clean]).unwrap());
            // LLVM takes seven bits for each letter of a text of C, so nobody finds it byte by byte.
            let bits: Vec<_> = place.bytes().flat_map(|letter| (0..7).map(move |at| letter >> at & 1)).collect();
            let byte = |bits: &[u8]| bits.iter().rev().fold(0, |byte, bit| byte << 1 | bit);
            let library = dir.path().join("libleaf.rlib");
            fs::write(&library, bits.chunks(8).map(byte).collect::<Vec<u8>>()).unwrap();
            assert!(unit.are_inside([&clean, &library]).unwrap());
        });
    }
}
