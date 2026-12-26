//! Links a program in two: what changes, and a library with everything else that other programs share.
//!
//! The words of rustc are for one, for the other or for both. Libraries that are not of Rust go by their paths, so
//! whoever links has nothing to look for but the system's.
//!
//! Apple's linker makes the library. In the program there is no name of it but one, and everything else has its place
//! ([`crate::places`]). Only our own linker ([`chispa_ld`]) writes that, so what it does not know is not cut.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use chispa_ld::{First, Input, NEW_NAME, Place, Program, Shared};

use crate::line::{Line, WITHOUT_DEBUG_INFO, Word};
use crate::linker::{Environment, Linked, Linker};
use crate::names::Role;
use crate::natives::{Folders, Native};
use crate::own;
use crate::part::{Library, Part, Recipe};
use crate::stable::{is_builtins, is_std};
use crate::stamp::Stamp;
use crate::{Reason, Stable};

/// For whoever looks for a fault: with anything in it, Apple's linker links every program whole.
const SWITCH: &str = "CHISPA_LINKER";

/// Whether our own linker may link what changes of a program, or why not.
fn can_be_ours(environment: &Environment) -> Result<(), Reason> {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return Err("our own linker is only for Macs with an Apple processor".into());
    }
    match environment.get(SWITCH) {
        Some(it) if !it.is_empty() => Err(format!("{SWITCH} is {it}")),
        _ => Ok(()),
    }
}

/// The two parts of a program, before linking any.
#[derive(Debug, Default)]
struct Cut {
    /// The object files of the program itself.
    objects: Vec<PathBuf>,
    /// The libraries that change, and those that are not of Rust and end up in the program. In order, and the second
    /// ones are what rustc puts at the end.
    libraries: [Vec<PathBuf>; 2],
    /// The functions that the compiler counts on. They are in both parts.
    builtins: Option<PathBuf>,
    /// Where the program looks for libraries.
    run_paths: Vec<String>,
    recipe: Recipe,
}

impl Cut {
    fn new(line: &Line, folders: &Folders, identity: &dyn Fn(&Path) -> Option<String>) -> Result<Self, Reason> {
        let is_library = |it: &Word| matches!(it, Word::Library(_));
        let groups: Vec<_> = line.words.chunk_by(|a, b| is_library(a) == is_library(b)).collect();
        let [before, libraries, after] = groups[..] else {
            return Err("its libraries are not together after its object files".into());
        };
        let mut cut = Self::default();
        before.iter().try_for_each(|word| cut.give(0, word, folders))?;
        for word in libraries {
            let Word::Library(path) = word else { return Err("its libraries are not after its object files".into()) };
            match identity(path) {
                Some(identity) => cut.recipe.libraries.push((path.clone(), identity)),
                None => cut.libraries[0].push(path.clone()),
            }
        }
        after.iter().try_for_each(|word| cut.give(1, word, folders))?;
        let stable = |is_it: fn(&Path) -> bool| cut.recipe.libraries.iter().map(|(path, _)| path).find(|it| is_it(it));
        let std = stable(is_std).ok_or("the standard library is not one of the stable libraries")?;
        // Then two links and one more image to load cost what they save. Most programs that build others are like that.
        if cut.recipe.libraries.iter().all(|(it, _)| it.parent() == std.parent()) {
            return Err("only the standard library is stable, and it is so small that there is nothing to gain".into());
        }
        cut.builtins = stable(is_builtins).cloned();
        Ok(cut)
    }

    /// The libraries that end up in the program, in the order in which the linker reads them.
    fn inputs(&self) -> Vec<&PathBuf> {
        let [before, after] = &self.libraries;
        before.iter().chain(&self.builtins).chain(after).collect()
    }

    /// Gives a word that is not a library of Rust to whoever needs it. `side` is whether it comes after those.
    fn give(&mut self, side: usize, word: &Word, folders: &Folders) -> Result<(), Reason> {
        match word {
            Word::Object(path) => self.objects.push(path.clone()),
            Word::RunPath(path) => self.run_paths.push(path.clone()),
            // Every library that was in one of them has its path now, and the linker finds the others by itself.
            Word::Folder(_) | Word::Library(_) => {}
            Word::Native(name) => match folders.find(name)? {
                Native::Archive(path) => self.libraries[side].push(path),
                Native::Image(path) => {
                    self.give_both(side, vec![text(&path)])?;
                    let stamp = Stamp::of(&path).map_err(|error| format!("{}: {error}", path.display()))?;
                    self.recipe.images.push((path, stamp));
                }
                Native::System => self.give_both(side, word.args())?,
            },
            Word::Framework(_) | Word::Same(_) => self.give_both(side, word.args())?,
        }
        Ok(())
    }

    /// Gives words to both parts. The first library that has a name is the one that counts, and in a program of two
    /// parts that is always the shared one. So nothing can come before the libraries that are in it.
    fn give_both(&mut self, side: usize, words: Vec<String>) -> Result<(), Reason> {
        if side == 0 {
            return Err(format!("{} comes before its libraries", words.join(" ")));
        }
        self.recipe.words.extend(words);
        Ok(())
    }
}

/// Makes the shared part that a program needs, unless it is there. It also learns from the program what it asks of the
/// system.
pub(crate) fn prepare(line: &Line, linker: &Linker, stable: Stable) -> Result<(), Reason> {
    // Nobody waits for us, so Cargo can be compiling a library while we copy it.
    let stamp = |it: &Path| Stamp::of(it).ok();
    let library = |it: &Word| if let Word::Library(it) = it { Some((it.clone(), stamp(it))) } else { None };
    let before: HashMap<_, _> = line.words.iter().filter_map(library).collect();
    let is_same = |it: &Path| before.get(it) == Some(&stamp(it));
    let cut = Cut::new(line, &Folders::new(line, stable.environment, linker.sdk()), stable.identity)?;
    let part = Part::make(&cut.recipe, linker, stable, &is_same)?;
    let brings = own::read(&cut.objects, &cut.libraries.concat(), &part.inside)?;
    part.learn_from(&line.output);
    part.make_library(brings).map(drop)
}

/// Links a program with a shared part, and says which library that is. The program will look for it where it is, and
/// then in the folder `beside` it.
///
/// Nothing if that is only a matter of time: nobody has made the part, or nobody has learned yet who has something that
/// the program asks of the system. [`prepare`] does both.
pub(crate) fn link(
    line: &Line,
    linker: &Linker,
    stable: Stable,
    beside: &Path,
    output: &Path,
) -> Result<Option<(PathBuf, Linked)>, Reason> {
    can_be_ours(stable.environment)?;
    let cut = Cut::new(line, &Folders::new(line, stable.environment, linker.sdk()), stable.identity)?;
    let Some(part) = Part::find(&cut.recipe, linker, stable)? else { return Ok(None) };
    let brings = own::read(&cut.objects, &cut.libraries.concat(), &part.inside)?;
    let (Some(library), Some(system)) = (part.library(brings)?, part.system()?) else { return Ok(None) };
    let folders = [library.path.parent().unwrap_or(stable.shared), beside];
    let rest = Rest { cut: &cut, part: &part, library: &library, system: &system, folders, output };
    // Nobody has to go without a program because of a mistake of ours. The panic has already said what it was.
    let linked = catch_unwind(AssertUnwindSafe(|| rest.link(stable)));
    match linked.unwrap_or_else(|_| Err("our own linker made a mistake".into())) {
        Ok(linked) => Ok(Some((library.path.clone(), linked))),
        Err(reason) if reason.starts_with(NEW_NAME) => match part.knows_no_more() {
            Some(why) => Err(format!("{reason}, and we cannot learn who has it: {why}")),
            None => Ok(None),
        },
        Err(reason) => Err(reason),
    }
}

/// What is left to link of a program when its shared part is there.
struct Rest<'a> {
    cut: &'a Cut,
    part: &'a Part<'a>,
    library: &'a Library,
    system: &'a First,
    /// Where the program looks for the library, in order. The last one is that of the program.
    folders: [&'a Path; 2],
    output: &'a Path,
}

impl Rest<'_> {
    /// Links it with our own linker, which takes some milliseconds. At the first thing that it does not know it says
    /// what it is.
    fn link(&self, stable: Stable) -> Result<Linked, Reason> {
        let read = |path: &PathBuf| {
            let bytes = fs::read(path).map_err(|error| format!("we cannot read {}: {error}", path.display()))?;
            Input::read(text(path), bytes)
        };
        let objects: Vec<_> = self.cut.objects.iter().map(read).collect::<Result<_, _>>()?;
        let libraries = self.cut.inputs().into_iter().map(|it| stable.shelf.inputs.get(it, || read(it)));
        let libraries: Vec<_> = libraries.collect::<Result<_, _>>()?;

        let folders = self.folders.map(text);
        let run_paths = self.cut.run_paths.iter().chain(&folders);
        let program = chispa_ld::write(&Program {
            objects: &objects.iter().collect::<Vec<_>>(),
            libraries: &libraries.iter().map(|it| &**it).collect::<Vec<_>>(),
            shared: Some(Shared {
                name: &self.library.name(),
                anchor: &self.library.anchor,
                place: &|name| self.place(name),
                wants: &self.part.inside.about.shim,
            }),
            first: self.system,
            name: &self.output.file_name().unwrap_or_default().to_string_lossy(),
            run_paths: &run_paths.map(String::as_str).collect::<Vec<_>>(),
            is_for_debuggers: self.cut.recipe.words.iter().all(|it| it != WITHOUT_DEBUG_INFO),
        })?;
        let file = File::options().write(true).create_new(true).mode(0o777).open(self.output);
        let written = file.and_then(|mut it| it.write_all(&program));
        written.map_err(|error| format!("we cannot write {}: {error}", self.output.display()))?;
        let images = self.cut.recipe.images.iter().map(|(path, _)| path);
        Ok(Linked::by_ours(self.cut.libraries.iter().flatten().chain(images).cloned().collect()))
    }

    /// Where a name of the shared part is.
    fn place(&self, name: &str) -> Result<Option<Place>, Reason> {
        match self.library.places.get(name) {
            None if self.is_offered(name) => Err(format!("nobody can say where {name} is in the shared part")),
            place => Ok(place),
        }
    }

    /// Whether a name would come from the stable libraries if the program were in one part.
    fn is_offered(&self, name: &str) -> bool {
        matches!(self.part.inside.names.role(name), Some(Role::Offered(_)))
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    /// Cuts a command line in which the libraries of `/s` are stable.
    fn cut(words: &str) -> Result<Cut, Reason> {
        let words = format!("{words} -arch arm64 -Wl,-dead_strip -nodefaultlibs -o /t/app");
        let line = Line::parse(&words.split_whitespace().map(OsString::from).collect::<Vec<_>>()).unwrap();
        let folders = Folders::new(&line, &Environment::new(), Path::new("/nowhere"));
        Cut::new(&line, &folders, &|it| it.starts_with("/s").then(|| "known".into()))
    }

    #[test]
    fn whoever_looks_for_a_fault_can_do_without_our_linker() {
        let ask = |value: &str| can_be_ours(&Environment::from([(SWITCH.into(), value.into())]));
        assert_eq!(ask("").is_ok(), cfg!(all(target_os = "macos", target_arch = "aarch64")));
        assert_eq!(can_be_ours(&Environment::new()), ask(""));
        assert!(ask("apple").is_err() && ask("off").is_err());
    }

    #[test]
    fn every_word_goes_to_whoever_needs_it() {
        let dir = tempfile::tempdir().unwrap();
        let [archive, image] = ["libarchive.a", "libimage.dylib"].map(|it| dir.path().join(it));
        [&archive, &image].iter().for_each(|it| fs::write(it, "").unwrap());
        let cut = cut(&format!(
            "/t/symbols.o /t/main.o -larchive /t/libmiddle-1.rlib /s/libstd-1.rlib /t/libbase-1.rlib \
             /s/more/libserde-1.rlib /s/libcompiler_builtins-1.rlib -framework Security -limage -lSystem \
             -Wl,-rpath,/r -L {}",
            dir.path().display()
        ));
        let cut = cut.unwrap();
        let paths = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(cut.objects, paths(&["/t/symbols.o", "/t/main.o"]));
        assert_eq!(cut.libraries[0], paths(&[&text(&archive), "/t/libmiddle-1.rlib", "/t/libbase-1.rlib"]));
        assert_eq!(cut.builtins, Some("/s/libcompiler_builtins-1.rlib".into()));
        assert!(cut.libraries[1].is_empty() && cut.run_paths == ["/r"]);
        let image = text(&image);
        let shared =
            ["-framework", "Security", &image, "-lSystem", "-arch", "arm64", "-Wl,-dead_strip", "-nodefaultlibs"];
        assert_eq!(cut.recipe.words, shared);
        let stable: Vec<_> = cut.recipe.libraries.iter().map(|(path, _)| path.clone()).collect();
        assert_eq!(stable, paths(&["/s/libstd-1.rlib", "/s/more/libserde-1.rlib", "/s/libcompiler_builtins-1.rlib"]));
        assert_eq!(cut.recipe.images.len(), 1);
    }

    #[test]
    fn the_functions_of_the_compiler_come_after_the_libraries_of_rust() {
        let dir = tempfile::tempdir().unwrap();
        let [one, two] = ["libone.a", "libtwo.a"].map(|it| dir.path().join(it));
        [&one, &two].iter().for_each(|it| fs::write(it, "").unwrap());
        let [mine, builtins] = ["/t/libmine-1.rlib", "/s/libcompiler_builtins-1.rlib"].map(PathBuf::from);
        let stable = "/s/libstd-1.rlib /s/more/libserde-1.rlib /s/libcompiler_builtins-1.rlib";
        let cut = |mine: &str| cut(&format!("/t/a.o -lone {mine} {stable} -ltwo -L {}", dir.path().display())).unwrap();
        assert_eq!(cut("/t/libmine-1.rlib").inputs(), [&one, &mine, &builtins, &two]);
        assert_eq!(cut("").inputs(), [&one, &builtins, &two]);
    }

    #[test]
    fn what_cannot_be_cut_or_is_not_worth_it_is_refused() {
        for (words, reason) in [
            ("/t/main.o", "together"),
            ("/t/main.o /s/libstd-1.rlib -lone /s/libother-1.rlib", "together"),
            ("/s/libstd-1.rlib /t/main.o /s/libother-1.rlib", "after"),
            ("/t/main.o /t/libstd-1.rlib /s/libother-1.rlib", "is not one of"),
            ("/t/main.o /t/libmine-1.rlib /s/libstd-1.rlib /s/libcore-1.rlib", "only the standard library"),
            ("/t/main.o -framework Security /s/libstd-1.rlib /t/s/libother-1.rlib", "-framework Security comes before"),
        ] {
            let refused = cut(words).unwrap_err();
            assert!(refused.contains(reason), "{words}: {refused}");
        }
    }
}
