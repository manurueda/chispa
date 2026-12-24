//! Links a program in two: what changes, and a library with everything else that other programs share.
//!
//! The words of rustc are given to one, to the other or to both. Libraries that are not of Rust go by their paths, so
//! the linker has nothing to look for but the system's.
//!
//! For the program, the linker does not read the shared library. It gets a description with the names that the program
//! uses, and afterwards each of them is changed for a place ([`crate::places`]).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::image::Image;
use crate::imports;
use crate::line::{Line, Word};
use crate::linker::{Linked, Linker};
use crate::members;
use crate::names::{Names, Role};
use crate::natives::{self, Native};
use crate::own;
use crate::part::{Part, Recipe, for_ld};
use crate::signature;
use crate::stable::{is_builtins, is_std};
use crate::stamp::Stamp;
use crate::{Reason, Stable};

/// The two parts of a program, before linking any.
#[derive(Debug, Default)]
struct Cut {
    /// The object files of the program itself.
    objects: Vec<PathBuf>,
    /// The libraries that change, and those that are not of Rust and end up in the program. In order.
    libraries: Vec<PathBuf>,
    /// Its functions are in both parts.
    builtins: Option<PathBuf>,
    /// The words for the program that come before its libraries of Rust, and after them.
    around: [Vec<String>; 2],
    recipe: Recipe,
}

impl Cut {
    fn new(line: &Line, identity: &dyn Fn(&Path) -> Option<String>) -> Result<Self, Reason> {
        let is_library = |it: &Word| matches!(it, Word::Library(_));
        let groups: Vec<_> = line.words.chunk_by(|a, b| is_library(a) == is_library(b)).collect();
        let [before, libraries, after] = groups[..] else {
            return Err("its libraries are not together after its object files".into());
        };
        let folder = |it: &Word| if let Word::Folder(it) = it { Some(it.clone()) } else { None };
        let folders: Vec<_> = line.words.iter().filter_map(folder).collect();
        let mut cut = Self::default();
        before.iter().try_for_each(|word| cut.give(0, word, &folders))?;
        for word in libraries {
            let Word::Library(path) = word else { return Err("its libraries are not after its object files".into()) };
            match identity(path) {
                Some(identity) => cut.recipe.libraries.push((path.clone(), identity)),
                None => cut.libraries.push(path.clone()),
            }
        }
        after.iter().try_for_each(|word| cut.give(1, word, &folders))?;
        let stable = |is_it: fn(&Path) -> bool| cut.recipe.libraries.iter().map(|(path, _)| path).find(|it| is_it(it));
        let std = stable(is_std).ok_or("the standard library is not one of the stable libraries")?;
        // Then two links and one more image to load cost what they save. Most programs that build others are like that.
        if cut.recipe.libraries.iter().all(|(it, _)| it.parent() == std.parent()) {
            return Err("only the standard library is stable, and it is so small that there is nothing to gain".into());
        }
        cut.builtins = stable(is_builtins).cloned();
        Ok(cut)
    }

    /// Gives a word that is not a library of Rust to whoever needs it.
    fn give(&mut self, side: usize, word: &Word, folders: &[PathBuf]) -> Result<(), Reason> {
        let mut args = word.args();
        let is_for_both = match word {
            Word::Object(path) => {
                self.objects.push(path.clone());
                false
            }
            Word::Native(name) => match natives::find(name, folders)? {
                Native::System => true,
                Native::Archive(path) => {
                    args = vec![text(&path)];
                    self.libraries.push(path);
                    false
                }
                Native::Image(path) => {
                    args = vec![text(&path)];
                    let stamp = Stamp::of(&path).map_err(|error| format!("{}: {error}", path.display()))?;
                    self.recipe.images.push((path, stamp));
                    true
                }
            },
            Word::Framework(_) | Word::Same(_) => true,
            Word::RunPath(_) => false,
            // Every library that was in one of them has its path now.
            Word::Folder(_) | Word::Library(_) => return Ok(()),
        };
        if is_for_both {
            self.recipe.around[side].extend(args.iter().cloned());
        }
        self.around[side].extend(args);
        Ok(())
    }
}

/// Makes the shared part that a program needs, unless it is there.
pub(crate) fn prepare(line: &Line, linker: &Linker, stable: Stable) -> Result<(), Reason> {
    // Nobody waits for us, so Cargo can be compiling a library while we copy it.
    let stamp = |it: &Path| Stamp::of(it).ok();
    let library = |it: &Word| if let Word::Library(it) = it { Some((it.clone(), stamp(it))) } else { None };
    let before: HashMap<_, _> = line.words.iter().filter_map(library).collect();
    let is_same = |it: &Path| before.get(it) == Some(&stamp(it));
    let cut = Cut::new(line, stable.identity)?;
    let part = Part::make(stable.shared, &cut.recipe, linker, &is_same)?;
    let own = own::read(&cut.objects, &cut.libraries, &part.names, &part.about.shim)?;
    part.make_library(own.brings).map(drop)
}

/// Links a program with a shared part, and says which library that is. Nothing if nobody has made it. The program will
/// look for it where it is, and then in the folder `beside` it.
pub(crate) fn link(
    line: &Line,
    linker: &Linker,
    stable: Stable,
    beside: &Path,
    output: &Path,
) -> Result<Option<(PathBuf, Linked)>, Reason> {
    let cut = Cut::new(line, stable.identity)?;
    let Some(part) = Part::find(stable.shared, &cut.recipe, linker)? else { return Ok(None) };
    let own = own::read(&cut.objects, &cut.libraries, &part.names, &part.about.shim)?;
    let Some(library) = part.library(own.brings)? else { return Ok(None) };
    let desk = output.parent().unwrap_or(output);
    let write = |path: PathBuf, content: &[u8]| {
        fs::write(&path, content).map_err(|error| format!("we cannot write {}: {error}", path.display()))?;
        Ok::<_, Reason>(path)
    };
    let description = write(desk.join("libstable.tbd"), library.describe(&own.borrows)?.as_bytes())?;

    let [before, after] = &cut.around;
    let mut args = before.clone();
    for (at, path) in own.hiding.iter().enumerate() {
        // The shared part has to find in the program what this object file keeps for itself.
        let mut file = fs::read(path).map_err(|error| error.to_string())?;
        members::show(&mut file, &part.about.shim)?;
        let shown = write(beside.join(format!("shown-{at}.o")), &file)?;
        args.iter_mut().filter(|it| **it == text(path)).for_each(|it| *it = text(&shown));
    }
    let changing = cut.libraries.iter().filter(|it| it.extension().is_some_and(|it| it == "rlib"));
    args.extend(changing.chain([&description]).chain(&cut.builtins).map(|it| text(it)));
    args.extend(after.iter().cloned());
    // The shared part looks for these when the program starts, where the linker does not see that somebody uses them.
    args.extend(part.about.shim.iter().flat_map(|it| for_ld(&["-u", it])));
    let folders = [library.path.parent().unwrap_or(stable.shared), beside];
    args.extend(folders.iter().flat_map(|it| for_ld(&["-rpath", &text(it)])));
    // Only in the newer format a program can ask for what is at a distance from a name.
    args.extend(for_ld(&["-fixup_chains"]));
    args.extend(["-o".into(), text(output)]);

    let linked = linker.link(&args, desk).map_err(|error| format!("the linker does not run: {error}"))?;
    if !linked.output.status.success() {
        return Err(format!("it cannot be linked in two parts: {}", linked.complaint()));
    }
    linked.check(&args, linker)?;
    let mut file = fs::read(output).map_err(|error| error.to_string())?;
    check(&Image::read(&file)?, &library.name(), &part.names, &part.about.shim)?;
    let place = |name: &str| library.places.get(name).map(|it| it.distance);
    let changed = imports::aim(&mut file, &library.name(), &library.anchor, place)?;
    signature::renew(&mut file, changed)?;
    // The system can remember the signature of a file, so this has to be another one.
    let finish = |finished: &PathBuf| {
        fs::set_permissions(finished, fs::metadata(output)?.permissions())?;
        fs::rename(finished, output)
    };
    finish(&write(desk.join("finished"), &file)?).map_err(|error| error.to_string())?;
    Ok(Some((library.path, linked)))
}

/// Whether every name comes from where it would have come in one part, and the shared part finds the allocator.
fn check(program: &Image, shared: &str, names: &Names, shim: &[String]) -> Result<(), Reason> {
    for import in &program.imports {
        let is_offered = matches!(names.role(import.name), Some(Role::Offered(_)));
        if is_offered != (import.from == Some(shared)) {
            return Err(format!("{} comes from {}", import.name, import.from.unwrap_or("anybody")));
        }
    }
    let is_exported = |name: &&String| program.defined.iter().any(|it| it.is_exported && it.name == **name);
    match shim.iter().find(|it| !is_exported(it)) {
        Some(name) => Err(format!("the stable libraries would not find {name} in the program")),
        None => Ok(()),
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;
    use crate::image::{Definition, Import};
    use crate::table::number;

    /// Cuts a command line in which the libraries of `/s` are stable.
    fn cut(words: &str) -> Result<Cut, Reason> {
        let words = format!("{words} -arch arm64 -Wl,-dead_strip -nodefaultlibs -o /t/app");
        let line = Line::parse(&words.split_whitespace().map(OsString::from).collect::<Vec<_>>()).unwrap();
        Cut::new(&line, &|it| it.starts_with("/s").then(|| "known".into()))
    }

    #[test]
    fn every_name_has_to_come_from_where_it_would() {
        let names = [("_low", Role::Offered(0)), ("_own", Role::Wanted)];
        let names: Names = names.into_iter().map(|(name, role)| (number(name), role)).collect();
        let [ours, system] = ["@rpath/libstable-1.dylib", "/usr/lib/libSystem.B.dylib"];
        let ask = |name, from, is_exported| {
            let imports = vec![Import { name, from }];
            let defined = vec![Definition { name: "_alloc", address: 0, is_exported, is_of_thread: false }];
            check(&Image { imports, defined, ..Image::default() }, ours, &names, &["_alloc".into()])
        };
        assert_eq!(ask("_low", Some(ours), true), Ok(()));
        assert_eq!(ask("_puts", Some(system), true), Ok(()));
        assert!(ask("_low", Some(system), true).unwrap_err().contains("_low comes from /usr/lib"));
        assert!(ask("_puts", Some(ours), true).unwrap_err().contains("_puts comes from @rpath"));
        assert!(ask("_low", None, true).unwrap_err().contains("anybody"));
        assert!(ask("_low", Some(ours), false).unwrap_err().contains("_alloc"), "the shared part would not find it");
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
        assert_eq!(cut.libraries, paths(&[&text(&archive), "/t/libmiddle-1.rlib", "/t/libbase-1.rlib"]));
        assert_eq!(cut.builtins, Some("/s/libcompiler_builtins-1.rlib".into()));
        let same = ["-arch", "arm64", "-Wl,-dead_strip", "-nodefaultlibs"];
        let image = text(&image);
        let both = ["-framework", "Security", &image, "-lSystem"];
        assert_eq!(cut.around[0], ["/t/symbols.o", "/t/main.o", &text(&archive)]);
        assert_eq!(cut.around[1], [&both[..], &["-Wl,-rpath,/r"], &same].concat());
        assert_eq!(cut.recipe.around, [vec![], [&both[..], &same].concat().iter().map(|it| it.to_string()).collect()]);
        let stable: Vec<_> = cut.recipe.libraries.iter().map(|(path, _)| path.clone()).collect();
        assert_eq!(stable, paths(&["/s/libstd-1.rlib", "/s/more/libserde-1.rlib", "/s/libcompiler_builtins-1.rlib"]));
        assert_eq!(cut.recipe.images.len(), 1);
    }

    #[test]
    fn what_cannot_be_cut_or_is_not_worth_it_is_refused() {
        for (words, reason) in [
            ("/t/main.o", "together"),
            ("/t/main.o /s/libstd-1.rlib -lone /s/libother-1.rlib", "together"),
            ("/s/libstd-1.rlib /t/main.o /s/libother-1.rlib", "after"),
            ("/t/main.o /t/libstd-1.rlib /s/libother-1.rlib", "is not one of"),
            ("/t/main.o /t/libmine-1.rlib /s/libstd-1.rlib /s/libcore-1.rlib", "only the standard library"),
        ] {
            let refused = cut(words).unwrap_err();
            assert!(refused.contains(reason), "{words}: {refused}");
        }
    }
}
