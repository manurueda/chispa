//! What a script looked at, and how that is now in this worktree.
//!
//! Most of it is what a compile looks at too (`inputs`). But a script also looks for programs, has C compilers search
//! whole folders for it, and the crate `cc` takes a copy of all the variables.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use super::log::{Acts, Start};
use super::places::{Place, Places};
use super::real::Ran;
use super::said::Said;
use super::{last, programs, variables};
use crate::arguments::Reason;
use crate::inputs::{Environment, Here, Inputs};
use crate::key::Key;
use crate::stamp::{Moment, Stamp};
use crate::watched::Watched;
use crate::watcher::Seen;
use crate::{linker, search};

/// More folders than anybody has where a C compiler looks. We do not read a whole disk for a script.
const MANY: usize = 2000;

/// All that a script looked at, by names that are the same in every worktree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Looked {
    inputs: Inputs,
    more: More,
}

/// What a compile does not look at.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct More {
    /// The names of programs for which it looked in `PATH`. What counts is what there is with that name, and not the
    /// folders, which are not the same in every terminal.
    programs: BTreeSet<String>,
    /// Folders with all that is below, because a C compiler finds what is new there.
    trees: BTreeSet<String>,
    /// Whether it used the tools of Apple.
    tools: bool,
    /// Whether all the variables count, because we do not know which ones somebody looked at.
    variables: bool,
    /// Whether that is only so for those that somebody there [could ask for](super::unasked).
    #[serde(default)]
    only_asked: bool,
    /// Whether it looked at something near the worktree, and then it counts where that is.
    near: bool,
}

/// The same while we find it out.
pub(super) struct Looks<'a> {
    pub places: &'a Places,
    pub environment: &'a Environment,
    watched: Watched,
    more: More,
}

impl Looked {
    /// Finds out what a script looked at and says how it was. It is an error if we cannot follow it, or if some of that
    /// has changed since it started.
    pub fn take(ran: &Ran, acts: &Acts, places: &Places, here: &Here) -> Result<(Self, Digest), Reason> {
        let (environment, more) = (here.environment, More { variables: acts.has_copied, ..More::default() });
        let mut looks = Looks { places, environment, watched: Watched::default(), more };
        looks.see(&acts.seen)?;
        let mut libraries = acts.loaded.iter().filter(|it| !it.ends_with(super::stand_in::SCRIPT)).peekable();
        // The copy could be for something in one of them, where nobody looks for the names.
        looks.more.only_asked = libraries.peek().is_none();
        for library in libraries {
            looks.reads(library, &places.package)?;
        }
        for place in &acts.written {
            looks.writes(place, &places.package)?;
        }
        for (link, to) in &acts.links {
            looks.links(link, to)?;
        }
        programs::follow(&acts.starts, acts.open, &mut looks)?;
        programs::included(&ran.included, &acts.starts, &mut looks)?;
        looks.hear(&Said::read(&String::from_utf8_lossy(&ran.stdout)))?;

        let Looks { watched, more, .. } = looks;
        if more.tools && linker::tools(environment).ok() != ran.tools {
            return Err("somebody installed other tools in the meantime".into());
        }
        let how = more.state(places, here, Some(ran.started))?;
        let (inputs, state) = Inputs::take(watched, here, ran.started)?;
        Ok((Self { inputs, more }, whole(state, how)))
    }

    /// Says how all of it is here now.
    pub fn state(&self, places: &Places, here: &Here) -> Digest {
        // Nobody has taken anything for which there is no answer, so nothing is found.
        let how = self.more.state(places, here, None).unwrap_or(Digest::of(b"a mystery"));
        whole(self.inputs.state(here), how)
    }

    /// Whether all the variables count, but for those that nobody could ask for.
    pub fn has_all_variables(&self) -> bool {
        self.more.variables
    }

    /// The same list, if we had to read a file that the next ones do not have to.
    pub fn renewed(&self, here: &Here) -> Option<Self> {
        self.inputs.renewed(&here.notes).map(|inputs| Self { inputs, more: self.more.clone() })
    }
}

fn whole(inputs: Digest, more: Digest) -> Digest {
    let mut key = Key::new("state of a script");
    key.add("inputs", &inputs.to_string());
    key.add("more", &more.to_string());
    key.digest()
}

impl More {
    /// How it is. If `since` is given, it is an error if some of it is newer.
    fn state(&self, places: &Places, here: &Here, since: Option<Moment>) -> Result<Digest, Reason> {
        let mut key = Key::new("more");
        // For the journal, which says what is another one the next time.
        let note = |what: &str, how: &str| here.notes.add(what, Digest::of(how.as_bytes()));
        for program in &self.programs {
            let found = search::all(Path::new(program), here.environment);
            let found: Vec<_> = found.map(|it| here.roots.neutral(&it.to_string_lossy())).collect();
            found.iter().for_each(|it| key.add(program, it));
            note(&format!("the program {program}"), &format!("{found:?}"));
        }
        for tree in &self.trees {
            let names = names_below(&here.roots.path(tree), since)?;
            key.add(tree, &names.to_string());
            note(&format!("the list of files in {tree}"), &names.to_string());
        }
        let tools = self.tools.then(|| linker::tools(here.environment)).transpose()?;
        if let Some(tools) = tools {
            key.add("tools", &tools.to_string());
            note("the tools of Xcode", &tools.to_string());
        }
        let is_unasked =
            |name: &str| self.only_asked && places.unasked.get().is_some_and(|unasked| unasked.has(name, tools));
        let counts = |name: &str| self.variables && counts_for_c(name) && !is_unasked(name);
        for (name, value) in here.environment.iter().filter(|(name, _)| counts(name)) {
            let value = here.roots.neutral(value);
            key.add(name, &value);
            // Without the secret, the journal only says less.
            let _ = here.secret.digest(&value).map(|it| here.notes.add(&last::any_variable(name), it));
        }
        if self.near {
            key.add("way up", &places.way_up());
            note("the folder of the worktree", &places.way_up());
        }
        Ok(key.digest())
    }
}

/// Whether a variable can mean something to the crate `cc` or to a C compiler. They read many, and there are more in
/// every version, so it is any that we do not know. The path is in the names of the programs, and what is of Cargo is
/// in the name of the script.
pub(super) fn counts_for_c(name: &str) -> bool {
    name != "PATH"
        && !variables::is_of_cargo(name)
        && !variables::is_about_the_work(name)
        && !variables::is_of_a_session(name)
}

/// The digest of all the names below a folder, as they are from there.
fn names_below(folder: &Path, since: Option<Moment>) -> Result<Digest, Reason> {
    let unknown = |error| format!("{} cannot be read: {error}", folder.display());
    let mut folders = vec![folder.to_owned()];
    let mut key = Key::new("tree");
    let mut count = 0;
    while let Some(next) = folders.pop() {
        count += 1;
        if count > MANY {
            return Err(format!("there is too much in {}", folder.display()));
        }
        if since.is_some_and(|since| !Stamp::of(&next).is_ok_and(|it| it.is_older_than(since))) {
            return Err(format!("{} changed in the meantime", next.display()));
        }
        let entries: Result<Vec<_>, _> = fs::read_dir(&next).map_err(unknown)?.collect();
        let mut entries = entries.map_err(unknown)?;
        entries.sort_unstable_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let (path, kind) = (entry.path(), entry.file_type().map_err(unknown)?);
            let from_here = path.strip_prefix(folder).unwrap_or(&path);
            key.add("name", &String::from_utf8_lossy(from_here.as_os_str().as_bytes()));
            // A link to a folder is one too, for a compiler. To ask about the others would take longer than to list
            // them.
            if kind.is_dir() || (kind.is_symlink() && path.is_dir()) {
                folders.push(path);
            }
        }
    }
    Ok(key.digest())
}

impl Looks<'_> {
    /// Adds what the script itself looked at.
    fn see(&mut self, seen: &Seen) -> Result<(), Reason> {
        let package = &*self.places.package;
        for file in seen.files.iter().chain(&seen.folders) {
            self.reads(file, package)?;
        }
        for place in seen.present.iter().chain(&seen.absent) {
            let was_there = seen.present.contains(place);
            let program = self.program_at(place);
            let found = match &program {
                // It is there because of `PATH`, and not because of where the worktree is. If a worktree has a folder
                // with programs of its own, what the others have in theirs counts by its name.
                Some(_) => self.places.find(place, package).unwrap_or(Place::Nowhere),
                None => self.find(place, package)?,
            };
            if program.is_some() && was_there != Path::new(place).exists() {
                return Err(format!("{place} came or went in the meantime"));
            }
            // Maybe it looks everywhere, and maybe only there.
            self.more.programs.extend(program);
            if let Place::Other(name) = found {
                if was_there { &mut self.watched.present } else { &mut self.watched.absent }.insert(name);
            }
        }
        for link in &seen.links {
            if let Place::Other(name) = self.find(link, package)? {
                self.watched.links.insert(name);
            }
        }
        seen.variables.iter().for_each(|it| self.asks_for(it));
        Ok(())
    }

    /// What a path leads to, for somebody who looks there. They may have gone up from the worktree to get to it.
    fn find(&mut self, path: &str, folder: &Path) -> Result<Place, Reason> {
        let place = self.places.find(path, folder)?;
        self.more.near |= matches!(&place, Place::Other(name) if self.places.is_near(name));
        Ok(place)
    }

    /// The name of a program, if a path is where the system looks for programs.
    fn program_at(&self, path: &str) -> Option<String> {
        let (folder, name) = (Path::new(path).parent()?, Path::new(path).file_name()?);
        search::folders(self.environment).any(|it| it == folder).then(|| name.to_string_lossy().into_owned())
    }

    /// Somebody who works in a folder has read a file, or the names in another folder.
    pub fn reads(&mut self, path: &str, folder: &Path) -> Result<(), Reason> {
        match self.looks_for(path, folder)? {
            true => Ok(()),
            false => Err(format!("{path} went away in the meantime")),
        }
    }

    /// The same if there may be nothing. Says whether there is something. What a script has in its own directory only
    /// depends on all the rest.
    pub fn looks_for(&mut self, path: &str, folder: &Path) -> Result<bool, Reason> {
        let name = match self.find(path, folder)? {
            Place::Own | Place::Nowhere => return Ok(true),
            Place::Above => return Err(format!("it looks at all that is in {path}")),
            Place::Other(name) => name,
        };
        let whole = self.places.roots.path(&name);
        // Then it looks for any program, and not for some that we could name.
        if search::folders(self.environment).any(|it| it == whole) {
            self.watched.variables.insert("PATH".into());
        }
        let found = fs::metadata(&whole);
        let list = match &found {
            Err(_) => &mut self.watched.absent,
            Ok(it) if it.is_dir() => &mut self.watched.folders,
            Ok(it) if it.is_file() => &mut self.watched.files,
            // Some never end, and none says the same twice.
            Ok(_) => return Err(format!("it reads {path}, which is not a file")),
        };
        list.insert(name);
        Ok(found.is_ok())
    }

    /// A compiler looks for files in a folder. It says which ones it finds, so this is for those that it could find
    /// later.
    pub fn searches(&mut self, path: &str, folder: &Path) -> Result<(), Reason> {
        match self.find(path, folder)? {
            Place::Other(name) if self.places.roots.path(&name).is_dir() => {
                let is_known = self.more.trees.iter().any(|it| Path::new(&name).starts_with(it));
                // Nobody changes what Cargo downloads.
                if !is_known && !self.places.is_in_package(&name) {
                    self.more.trees.insert(name);
                }
                Ok(())
            }
            _ => self.looks_for(path, folder).map(|_| ()),
        }
    }

    /// Somebody writes in a place, which has to belong to the script.
    pub fn writes(&self, path: &str, folder: &Path) -> Result<(), Reason> {
        match self.places.find(path, folder)? {
            Place::Own | Place::Nowhere => Ok(()),
            Place::Above | Place::Other(_) => Err(format!("it writes in {path}")),
        }
    }

    /// The script made a link. Through one that leads out of its directory, it could see things that we do not know of.
    fn links(&self, link: &str, to: &str) -> Result<(), Reason> {
        let folder = self.places.package.join(link);
        match self.places.find(to, folder.parent().unwrap_or(&folder))? {
            Place::Own => Ok(()),
            Place::Other(name) if self.places.is_in_package(&name) && Path::new(to).is_absolute() => Ok(()),
            _ => Err(format!("it makes a link to {to}")),
        }
    }

    /// Somebody asks for a variable. To look for a program, the system reads `PATH` by itself. Whoever asks for that
    /// one can do anything with it, and then its value counts.
    pub fn asks_for(&mut self, name: &str) {
        // The rest is in the name of the script, or does not change anything.
        if !variables::is_of_cargo(name) && !variables::is_about_the_work(name) {
            self.watched.variables.insert(name.into());
        }
    }

    /// Which program a script started. Nothing if there was none, and that counts too.
    pub fn program(&mut self, start: &Start) -> Result<Option<PathBuf>, Reason> {
        let program = &start.program;
        if !program.contains('/') {
            self.more.programs.insert(program.into());
        } else if let Place::Other(name) = self.find(program, &self.places.package)? {
            if start.found.is_some() { &mut self.watched.present } else { &mut self.watched.absent }.insert(name);
        }
        // Others will look for it as it is now. The script can also have looked somewhere else, with another `PATH`.
        let found = search::find(Path::new(program), self.environment);
        if found.as_deref() != start.found.as_deref().map(Path::new) {
            return Err(format!("{program} was not the same program when it started"));
        }
        Ok(found)
    }

    /// Something of what the script does depends on Apple's tools, which look at the variables without saying so.
    pub fn uses_tools(&mut self) {
        (self.more.tools, self.more.variables) = (true, true);
    }

    /// There must be nothing in a place, now or later. It is an error if there is. Whoever looks there goes up from the
    /// package, which is in one place for all.
    pub fn misses(&mut self, place: &Path) -> Result<(), Reason> {
        let place = place.to_string_lossy();
        match self.places.find(&place, &self.places.package)? {
            _ if Path::new(&*place).exists() => return Err(format!("there is {place}")),
            Place::Other(name) => _ = self.watched.absent.insert(name),
            _ => {}
        }
        Ok(())
    }

    /// Hears when Cargo has to run it again. That is what the script says of itself, so it counts even if we saw
    /// nothing.
    fn hear(&mut self, said: &Said) -> Result<(), Reason> {
        if said.is_wrong {
            return Err("it says that something is wrong".into());
        }
        said.variables.iter().for_each(|it| self.asks_for(it));
        for file in &said.files {
            match self.places.find(file, &self.places.package)? {
                // Cargo does not look at it either.
                Place::Other(name) if self.places.is_in_package(&name) => {}
                Place::Other(name) if self.places.roots.path(&name).is_dir() => {
                    return Err(format!("it depends on all that is in {file}"));
                }
                _ => _ = self.looks_for(file, &self.places.package)?,
            }
        }
        Ok(())
    }

    /// Whether a program gets a variable, from the script or from whoever started it.
    pub fn is_given(&self, start: &Start, name: &str) -> bool {
        start.gives(name) || self.environment.contains_key(name)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::thread::sleep;
    use std::time::Duration;

    use super::super::bench::{Bench, OTHER, OUT, PACKAGE, ran, start};
    use super::*;

    /// A script that does a bit of everything in the first worktree.
    fn acts(bench: &Bench) -> Acts {
        let texts = |list: &[&str]| list.iter().map(|it| it.to_string()).collect();
        let (own, other) = (bench.text(&format!("one/{OUT}")), bench.text(&format!("one/{OTHER}/include")));
        let mut acts = Acts::default();
        acts.seen.files = texts(&["src/lib.rs", &bench.text("shared"), &format!("{other}/b.h"), &format!("{own}/a.c")]);
        acts.seen.folders = texts(&["src", &other]);
        acts.seen.present = texts(&["include", &bench.text("folder"), &bench.text("present")]);
        acts.seen.absent = texts(&[&bench.text("absent"), &bench.text("tools/helper")]);
        acts.seen.links = texts(&[&bench.text("link")]);
        acts.seen.variables = texts(&["CC", "OUT_DIR", "NUM_JOBS", "PAGER"]);
        acts.loaded = ["another.dylib", "library.dylib", "one/real-build-script"].map(|it| bench.text(it)).into();
        acts.written = texts(&[&own, &format!("{own}/a.o")]);
        acts.links =
            vec![(format!("{own}/a"), "a.o".into()), (format!("{own}/b"), bench.text(&format!("{PACKAGE}/src")))];
        acts.starts = vec![
            start("cc", &format!("-c src/a.c -I {other} -o {own}/a.o")),
            start("ar", &format!("cq {own}/a.a")),
            // This one is not there.
            Start { program: bench.text("special-cc"), ..Start::default() },
        ];
        acts
    }

    /// What a script finds on the machine.
    fn bench() -> Bench {
        let bench = Bench::new();
        let libraries = ["another.dylib", "library.dylib"];
        for file in ["shared", "folder/a", "present", "one/real-build-script", "tools/other"].iter().chain(&libraries) {
            bench.write(file, "1");
        }
        symlink("folder", bench.path("link")).unwrap();
        sleep(Duration::from_millis(20));
        bench
    }

    fn path(bench: &Bench) -> String {
        format!("{}:/usr/bin:/bin", bench.text("tools"))
    }

    fn take(bench: &Bench, acts: &Acts, then: impl FnOnce(&mut Ran)) -> Result<(Looked, Digest), Reason> {
        bench.at("one", &[("PATH", &path(bench)), ("CC", "cc")], |places, here| {
            let mut ran = ran(Acts::default());
            ran.tools = linker::tools(here.environment).ok();
            then(&mut ran);
            Looked::take(&ran, acts, places, here)
        })
    }

    #[test]
    fn it_is_the_same_in_another_worktree() {
        let bench = bench();
        let (looked, state) = take(&bench, &acts(&bench), |_| {}).unwrap();
        for (worktree, more) in [("one", ("CC", "cc")), ("two", ("CC", "cc")), ("two", ("NUM_JOBS", "1"))] {
            let variables = [("PATH", &*path(&bench)), ("CC", "cc"), more];
            assert_eq!(bench.at(worktree, &variables, |places, here| looked.state(places, here)), state, "{more:?}");
        }
    }

    #[test]
    fn everything_that_can_change_what_it_does_counts() {
        type Change = (&'static str, fn(&Bench), &'static [(&'static str, &'static str)]);
        let nothing = |_: &Bench| {};
        let changes: [Change; 20] = [
            ("a file of the package", |it| it.write(&format!("{PACKAGE}/src/lib.rs"), "2"), &[]),
            ("a source in C", |it| it.write(&format!("{PACKAGE}/src/a.c"), "2"), &[]),
            ("a file of the machine", |it| it.write("shared", "2"), &[]),
            ("a file of another script", |it| it.write(&format!("two/{OTHER}/include/b.h"), "2"), &[]),
            ("a new header there", |it| it.write(&format!("two/{OTHER}/include/deep/c.h"), ""), &[]),
            ("a new file in a folder that it lists", |it| it.write(&format!("{PACKAGE}/src/new.rs"), ""), &[]),
            ("something that has gone", |it| fs::remove_dir_all(it.path("folder")).unwrap(), &[]),
            ("another thing that has gone", |it| fs::remove_file(it.path("present")).unwrap(), &[]),
            ("something that has come", |it| it.write("absent", ""), &[]),
            ("a link", |it| fs::remove_file(it.path("link")).unwrap(), &[]),
            ("a library that it loads", |it| it.write("library.dylib", "2"), &[]),
            ("the other library", |it| it.write("another.dylib", "2"), &[]),
            ("a program for which it looks", |it| it.program("tools/helper"), &[]),
            ("another program with the same name", |it| it.program("tools/ar"), &[]),
            ("another compiler", |it| it.program("tools/cc"), &[]),
            ("a program that was not where it is", |it| it.program("special-cc"), &[]),
            ("a variable that it asks for", nothing, &[("CC", "clang")]),
            ("one of the terminal, which it also asks for", nothing, &[("PAGER", "less")]),
            ("a variable that the compiler reads", nothing, &[("MACOSX_DEPLOYMENT_TARGET", "12.0")]),
            ("other tools", nothing, &[("DEVELOPER_DIR", "/nowhere")]),
        ];
        for (what, change, variables) in changes {
            let bench = bench();
            let (looked, state) = take(&bench, &acts(&bench), |_| {}).unwrap();
            change(&bench);
            let path = path(&bench);
            let variables = [&[("PATH", &*path), ("CC", "cc")], variables].concat();
            assert_ne!(bench.at("two", &variables, |places, here| looked.state(places, here)), state, "{what}");
        }
    }

    #[test]
    fn a_program_can_also_be_a_place() {
        // Some look for it wherever `PATH` says and some only there, and we see the same.
        let bench = bench();
        let (looked, before) = take(&bench, &acts(&bench), |_| {}).unwrap();
        let state =
            |path: &str| bench.at("two", &[("PATH", path), ("CC", "cc")], |places, here| looked.state(places, here));
        assert_eq!(state("/usr/bin:/bin"), before);
        bench.program("elsewhere/helper");
        assert_eq!(state("/usr/bin:/bin"), before);
        assert_ne!(state(&format!("/usr/bin:/bin:{}", bench.text("elsewhere"))), before);
        bench.program("tools/helper");
        assert_ne!(state("/usr/bin:/bin"), before);
        // Each worktree can have a folder for programs.
        let looks = |acts: &mut Acts| acts.seen.absent = [bench.text("one/bin/helper")].into();
        let look = |worktree: &str| format!("{}:/usr/bin", bench.text(&format!("{worktree}/bin")));
        let mut acts = Acts::default();
        looks(&mut acts);
        let take = || {
            bench.at("one", &[("PATH", &look("one"))], |places, here| {
                Looked::take(&ran(Acts::default()), &acts, places, here)
            })
        };
        let (looked, before) = take().unwrap();
        assert_eq!(bench.at("two", &[("PATH", &look("two"))], |places, here| looked.state(places, here)), before);
        bench.program("one/bin/helper");
        assert!(take().unwrap_err().contains("in the meantime"));
    }

    #[test]
    fn whatever_a_compiler_would_find_below_a_folder_counts() {
        let bench = Bench::new();
        let names_since = |since| names_below(&bench.path("tree"), since);
        let names = || names_since(None);
        ["tree/a/b.h", "elsewhere/c.h"].iter().for_each(|it| bench.write(it, ""));
        symlink("../elsewhere", bench.path("tree/link")).unwrap();
        let before = names().unwrap();
        sleep(Duration::from_millis(20));
        let started = Moment::now();
        assert_eq!(names_since(Some(started)).unwrap(), before);
        // Those that it reads count by themselves.
        bench.write("tree/a/b.h", "2");
        assert_eq!(names().unwrap(), before);
        bench.write("elsewhere/d.h", "");
        assert_ne!(names().unwrap(), before);
        assert!(names_since(Some(started)).unwrap_err().contains("changed in the meantime"));
        // Going round has no end. Linux can say so first: it goes through 40 links for a path, and if it has to look
        // twice it counts them twice.
        ["round", "again"].iter().for_each(|it| symlink(".", bench.path(&format!("tree/{it}"))).unwrap());
        let why = names().unwrap_err();
        assert!(why.contains("too much") || why.contains("Too many levels of symbolic links"), "{why}");
    }

    #[test]
    fn what_changes_while_it_runs_is_not_for_others() {
        type Change = fn(&Bench);
        let changes: [(&str, Change); 10] = [
            ("shared", |it| it.write("shared", "2")),
            ("shared", |it| fs::remove_file(it.path("shared")).unwrap()),
            ("a.c", |it| fs::remove_file(it.path(PACKAGE).join("src/a.c")).unwrap()),
            ("library.dylib", |it| fs::remove_file(it.path("library.dylib")).unwrap()),
            ("b.h", |it| it.write(&format!("one/{OTHER}/include/b.h"), "2")),
            ("include", |it| it.write(&format!("one/{OTHER}/include/deep/c.h"), "")),
            ("absent", |it| it.write("absent", "")),
            ("helper", |it| it.program("tools/helper")),
            ("cc", |it| it.program("tools/cc")),
            ("ar was not the same program", |it| it.program("tools/ar")),
        ];
        for (what, change) in changes {
            let bench = bench();
            let why = take(&bench, &acts(&bench), |_| change(&bench)).unwrap_err();
            assert!(why.contains(what), "{what}: {why}");
        }
        let bench = bench();
        let why = take(&bench, &acts(&bench), |ran| ran.tools = None).unwrap_err();
        assert!(why.contains("other tools"), "{why}");
    }

    #[test]
    fn what_we_cannot_answer_for_is_not_for_others() {
        let bench = bench();
        let mine = |name: &str| bench.text(&format!("one/{name}"));
        type Act = Box<dyn Fn(&mut Acts)>;
        let list: Vec<(&str, Act)> = vec![
            ("it writes in", Box::new(|it| _ = it.written.insert("src/new.rs".into()))),
            ("it writes in", Box::new(|it| _ = it.written.insert("/usr/local/lib/x".into()))),
            // Before the ones that are its own.
            ("it writes in", Box::new(|it| _ = it.written.insert("/Library/x".into()))),
            (
                "it looks at",
                Box::new({
                    let file = mine("Cargo.toml");
                    move |it| _ = it.seen.files.insert(file.clone())
                }),
            ),
            (
                "it looks at",
                Box::new({
                    let file = mine("x");
                    move |it| _ = it.seen.absent.insert(file.clone())
                }),
            ),
            (
                "it looks at",
                Box::new({
                    let file = mine("x");
                    move |it| _ = it.seen.links.insert(file.clone())
                }),
            ),
            (
                "it looks at all",
                Box::new({
                    let folder = mine("target");
                    move |it| _ = it.seen.folders.insert(folder.clone())
                }),
            ),
            (
                "it makes a link",
                Box::new({
                    let own = mine(OUT);
                    move |it| it.links.insert(0, (format!("{own}/x"), "/usr".into()))
                }),
            ),
            (
                "it makes a link",
                Box::new({
                    let own = mine(OUT);
                    move |it| it.links.push((format!("{own}/x"), "../..".into()))
                }),
            ),
            ("it runs make", Box::new(|it| it.starts.push(start("make", "all")))),
            // Whoever reads this one never ends.
            ("not a file", Box::new(|it| _ = it.seen.files.insert("/dev/urandom".into()))),
            ("nobody knows", Box::new(|it| it.starts.push(start("cc", "-c -x c /dev/stdin -o /dev/null")))),
        ];
        for (reason, act) in list {
            let mut acts = acts(&bench);
            act(&mut acts);
            let why = take(&bench, &acts, |_| {}).unwrap_err();
            assert!(why.contains(reason), "{why}");
        }
    }

    #[test]
    fn a_variable_counts_for_whoever_asks_for_no_other() {
        let bench = bench();
        let mut asks = Acts::default();
        asks.seen.variables.insert("MODE".into());
        let (looked, before) = take(&bench, &asks, |_| {}).unwrap();
        let state = |variables: &[(&str, &str)]| bench.at("two", variables, |places, here| looked.state(places, here));
        assert_eq!(state(&[("OTHER", "1")]), before);
        assert_ne!(state(&[("MODE", "1")]), before);
    }

    #[test]
    fn what_it_says_to_cargo_counts_too() {
        let bench = bench();
        let hear = |line: &str| take(&bench, &Acts::default(), |ran| ran.stdout = line.as_bytes().to_vec());
        let state = |looked: &Looked, variables: &[(&str, &str)]| {
            bench.at("two", variables, |places, here| looked.state(places, here))
        };

        let (looked, _) = hear("cargo::rerun-if-env-changed=MODE\n").unwrap();
        assert_ne!(state(&looked, &[]), state(&looked, &[("MODE", "1")]));
        let (looked, before) = hear(&format!("cargo:rerun-if-changed={}\n", bench.text("shared"))).unwrap();
        bench.write("shared", "2");
        assert_ne!(state(&looked, &[]), before);
        // Nobody changes the package, and Cargo does not look at it either.
        assert_eq!(hear("cargo::rerun-if-changed=src\n").unwrap().0, hear("").unwrap().0);
        assert!(
            hear(&format!("cargo::rerun-if-changed={}\n", bench.text("folder")))
                .unwrap_err()
                .contains("all that is in")
        );
        assert!(hear("cargo::error=no\n").unwrap_err().contains("wrong"));
    }

    #[test]
    fn where_the_worktree_is_counts_for_whoever_looks_near_it() {
        let bench = bench();
        fs::create_dir_all(bench.path(&format!("group/three/{OUT}"))).unwrap();
        let is_the_same_elsewhere = |place: &str, change: fn(&mut Acts, String)| {
            let mut acts = Acts::default();
            change(&mut acts, bench.text(place));
            let (looked, state) = take(&bench, &acts, |_| {}).unwrap();
            let state_in = |worktree: &str| {
                let variables = [("PATH", &*path(&bench)), ("CC", "cc")];
                bench.at(worktree, &variables, |places, here| looked.state(places, here))
            };
            assert_eq!(state_in("two"), state);
            state_in("group/three") == state
        };
        type Look = fn(&mut Acts, String);
        let reads: Look = |acts, it| _ = acts.seen.files.insert(it);
        let looks: [Look; 6] = [
            reads,
            |acts, it| _ = acts.seen.absent.insert(it + ".old"),
            |acts, it| _ = acts.seen.links.insert(it),
            |acts, it| acts.starts.push(Start { program: it + "-tool", ..Start::default() }),
            |acts, it| acts.starts.push(start("cc", &format!("-I {it}.d -c src/a.c -o /dev/null"))),
            |acts, it| {
                let folder = Path::new(&it).with_file_name("folder");
                acts.starts.push(start("cc", &format!("-I {} -c src/a.c -o /dev/null", folder.display())));
            },
        ];
        for (at, look) in looks.into_iter().enumerate() {
            assert!(!is_the_same_elsewhere("shared", look), "{at}");
        }
        // These are not found from the worktree upwards.
        assert!(is_the_same_elsewhere(&format!("{PACKAGE}/src/lib.rs"), reads));
        assert!(is_the_same_elsewhere("tools/helper", |acts, it| _ = acts.seen.absent.insert(it)));
        assert!(is_the_same_elsewhere("shared", |acts, _| acts.starts.push(start("git", "log"))));
    }

    #[test]
    fn the_path_counts_for_whoever_asks_for_it() {
        // They can do more with it than look for programs, and then what they find there does not say enough.
        let bench = bench();
        let state = |looked: &Looked, more: &str| {
            let path = format!("{}{more}", path(&bench));
            bench.at("two", &[("PATH", &path), ("CC", "cc")], |places, here| looked.state(places, here))
        };
        let (looked, before) = take(&bench, &acts(&bench), |_| {}).unwrap();
        assert_eq!(state(&looked, ":/nowhere"), before);
        let (mut asks, mut lists) = (acts(&bench), acts(&bench));
        asks.seen.variables.insert("PATH".into());
        lists.seen.folders.insert(bench.text("tools"));
        let says = |ran: &mut Ran| ran.stdout = b"cargo::rerun-if-env-changed=PATH\n".to_vec();
        for it in [take(&bench, &asks, |_| {}), take(&bench, &lists, |_| {}), take(&bench, &acts(&bench), says)] {
            let (looked, before) = it.unwrap();
            assert_eq!(state(&looked, ""), before);
            assert_ne!(state(&looked, ":/nowhere"), before);
        }
    }

    #[test]
    fn the_crate_cc_has_every_variable_that_could_mean_something() {
        let bench = bench();
        let copied = Acts { has_copied: true, ..Acts::default() };
        let (looked, _) = take(&bench, &copied, |_| {}).unwrap();
        let state = |variables: &[(&str, &str)]| bench.at("two", variables, |places, here| looked.state(places, here));
        let usual = state(&[]);
        for name in ["CFLAGS", "TARGET_CC", "SDKROOT", "HOME", "SOMETHING_NEW"] {
            assert_ne!(state(&[(name, "1")]), usual, "{name}");
        }
        for name in ["SHLVL", "TERM_SESSION_ID", "TMPDIR", "DIRENV_DIR", "NUM_JOBS", "RUSTC_WRAPPER"] {
            assert_eq!(state(&[(name, "1")]), usual, "{name}");
        }
        // Whoever asks for one by its name does something with it.
        let mut asks = Acts { has_copied: true, ..Acts::default() };
        asks.seen.variables.insert("DIRENV_DIR".into());
        let (looked, before) = take(&bench, &asks, |_| {}).unwrap();
        let path = path(&bench);
        let with = |more: (&str, &str)| {
            let variables = [("PATH", &*path), ("CC", "cc"), more];
            bench.at("two", &variables, |places, here| looked.state(places, here))
        };
        assert_eq!(with(("DIRENV_FILE", "1")), before);
        assert_ne!(with(("DIRENV_DIR", "1")), before);
    }

    #[test]
    fn how_it_looks_at_each_thing_is_left_for_the_journal() {
        let bench = bench();
        let mut acts = acts(&bench);
        acts.has_copied = true;
        let notes = |more: (&str, &str)| {
            let variables = [("PATH", &*path(&bench)), ("CC", "cc"), more];
            bench.at("two", &variables, |places, here| {
                take(&bench, &acts, |_| {}).unwrap().0.state(places, here);
                here.notes.all()
            })
        };
        let (one, two) = (notes(("CFLAGS", "-O1")), notes(("CFLAGS", "-O2")));
        let name = last::any_variable("CFLAGS");
        assert_eq!(one.keys().collect::<Vec<_>>(), two.keys().collect::<Vec<_>>());
        for (what, how) in &one {
            assert_eq!(two[what] != *how, *what == name, "{what}");
        }
        assert!(one.contains_key("the program ar") && one.contains_key("the tools of Xcode"), "{one:?}");
        // Whoever reads the record cannot try values until one fits.
        assert_ne!(one[&name], Digest::of(b"-O1"));
    }
}
