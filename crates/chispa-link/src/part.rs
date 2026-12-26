//! The part that all the programs with the same stable libraries share: one library of the system's loader with
//! everything that a program can use of them.
//!
//! It is made once, and nobody who links waits for it: that is for somebody who has time. It never changes, and it has
//! its name only when it is complete, so whoever finds it can use it without asking.
//!
//! Next to it is what our own linker has to know of the system, because Apple's is the only one that reads the SDK. It
//! comes from what that one has linked: the library, and whole programs ([`Part::learn_from`]).
//!
//! ```text
//! <key>/libraries/lib….rlib      copies of the stable libraries, which the rest is made from
//! <key>/about                    what every name that they mention is for them. Its date is that of the last use
//! <key>/libstable-….dylib        the library. There is another one for programs in which less starts by itself
//! <key>/places-…                 where everything is in one of those libraries
//! <key>/system                   what the linker has said of the system for them and for programs. It is what grows
//! <key>/refused-…                why one of the others cannot be made or grow. An hour later somebody tries again
//! <key>/making-…                 what is not complete
//! lock                           who is making something, for all the parts
//! ```

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use chispa_ld::First;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use crate::image::Image;
use crate::key::Key;
use crate::linker::{Linker, for_ld};
use crate::names::Names;
use crate::own::Pieces;
use crate::places::Places;
use crate::shelf::Files;
use crate::stable;
use crate::stamp::Stamp;
use crate::table::{self, Table};
use crate::{Reason, Stable, make_folder};

/// Raise it when what is in a folder means something else, or when a library would come out in another way.
const FORMAT: &str = "4";

/// How long nobody tries again what did not work. It can have been something that passes, like a full disk.
const PATIENCE: Duration = Duration::from_secs(60 * 60);

/// How exact the date of the last use is. Whoever links many programs would change the file for each of them, and
/// nobody deletes a part that somebody used so short ago.
const NOW: Duration = Duration::from_secs(60);

/// How the names of what is not complete start.
pub(crate) const MAKING: &str = "making-";

/// How the names of the libraries start.
const LIBRARY: &str = "libstable-";

const ABOUT: &str = "about";
const LIBRARIES: &str = "libraries";
const SYSTEM: &str = "system";

/// What a shared part is made of.
#[derive(Debug, Default)]
pub(crate) struct Recipe {
    /// The stable libraries in the order of the command line, each with what tells its content from any other.
    pub libraries: Vec<(PathBuf, String)>,
    /// The words that come after the libraries.
    pub words: Vec<String>,
    /// Libraries that are not of Rust nor of the system. They are among the words.
    pub images: Vec<(PathBuf, Stamp)>,
}

impl Recipe {
    /// A name for what comes out: another one if anything is different.
    fn key(&self, linker: &Linker) -> String {
        let mut key = Key::default();
        key.add("format", FORMAT);
        key.add("names", &table::method());
        key.add("linker", &format!("{linker:?}"));
        for (path, identity) in &self.libraries {
            key.add("library", &leaf(path));
            key.add("identity", identity);
        }
        self.words.iter().for_each(|it| key.add("word", it));
        self.images.iter().for_each(|it| key.add("image", &format!("{it:?}")));
        key.hex()
    }

    /// Where the libraries are in a folder of copies.
    fn copies(&self, folder: &Path) -> Vec<PathBuf> {
        self.libraries.iter().map(|(path, _)| folder.join(leaf(path))).collect()
    }

    /// Copies the libraries to a new folder. Debuggers look for the lines of the code in the libraries that something
    /// was linked from, and those of a worktree go away with it. On a disk that can do it, the copies take no room.
    fn copy(&self, folder: &Path, is_same: &dyn Fn(&Path) -> bool) -> Result<Vec<PathBuf>, Reason> {
        let copies = self.copies(folder);
        if copies.iter().collect::<HashSet<_>>().len() < copies.len() {
            return Err("two of the stable libraries have the same name".into());
        }
        fs::create_dir(folder).map_err(|error| format!("we cannot create {}: {error}", folder.display()))?;
        for ((path, _), copy) in self.libraries.iter().zip(&copies) {
            fs::copy(path, copy).map_err(|error| format!("we cannot copy {}: {error}", path.display()))?;
            if !is_same(path) {
                return Err(format!("{} is not as it was when we started", path.display()));
            }
        }
        Ok(copies)
    }
}

/// The shared part of a set of stable libraries.
pub(crate) struct Part<'a> {
    folder: PathBuf,
    recipe: &'a Recipe,
    linker: &'a Linker,
    stable: Stable<'a>,
    pub inside: Arc<Inside>,
}

/// What every program asks of its stable libraries.
#[derive(Debug)]
pub(crate) struct Inside {
    /// What each name is for them.
    pub names: Names,
    pub about: About,
    /// The libraries that change, as they are seen from these.
    pub seen: Files<Pieces>,
}

/// The same, besides the names.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct About {
    /// The names of the allocator, which the program has to define.
    pub shim: Vec<String>,
    /// How many functions start by themselves with each file that has some.
    starts: Vec<usize>,
}

impl<'a> Part<'a> {
    /// Finds the part for a recipe. Nothing if nobody has made it.
    pub fn find(recipe: &'a Recipe, linker: &'a Linker, stable: Stable<'a>) -> Result<Option<Self>, Reason> {
        let folder = stable.shared.join(recipe.key(linker));
        // Before reading, because afterwards it would be another file for the next program.
        use_now(&folder.join(ABOUT));
        let inside = known(&folder, ABOUT, |file| stable.shelf.parts.get(file, || Inside::read(file)).ok())?;
        Ok(inside.map(|inside| Self { folder, recipe, linker, stable, inside }))
    }

    /// Finds the part for a recipe, or makes it: it reads the libraries, and has no library for programs yet. Another
    /// can have changed one of them after somebody said its identity, and `is_same` tells.
    pub fn make(
        recipe: &'a Recipe,
        linker: &'a Linker,
        stable: Stable<'a>,
        is_same: &dyn Fn(&Path) -> bool,
    ) -> Result<Self, Reason> {
        let folder = stable.shared.join(recipe.key(linker));
        // Nobody else makes the one with all the parts.
        let created = create(stable.shared).and_then(|()| create(&folder));
        created.map_err(|error| format!("we cannot create {}: {error}", folder.display()))?;
        let make = |about: &Path| {
            let copies = about.with_file_name(LIBRARIES);
            // The name of a library says enough, and this folder is not going to be there.
            let short = |reason: Reason| reason.replace(&format!("{}/", copies.display()), "");
            let inside = Inside::from(stable::Stable::read(&recipe.copy(&copies, is_same)?).map_err(short)?);
            let bytes = inside.names.0.write(&inside.about).map_err(|error| error.to_string())?;
            // Whoever finds `about` has to find the copies. Those of somebody who died in between are of no use.
            let libraries = folder.join(LIBRARIES);
            let finish = || {
                remove(&libraries)?;
                fs::rename(&copies, &libraries)?;
                fs::write(about, bytes)
            };
            finish().map_err(|error| format!("we cannot write in {}: {error}", folder.display()))
        };
        once(&folder, ABOUT, || Self::find(recipe, linker, stable), make)
    }

    /// The library for the programs in which only this starts by itself. Nothing if nobody has made it.
    pub fn library(&self, brings: u64) -> Result<Option<Arc<Library>>, Reason> {
        known(&self.folder, &places(brings), |file| {
            let library = self.stable.shelf.libraries.get(file, || Library::read(file)).ok()?;
            fs::metadata(&library.path).is_ok_and(|it| it.len() == library.size).then_some(library)
        })
    }

    /// The same, but it is made if nobody has.
    pub fn make_library(&self, brings: u64) -> Result<Arc<Library>, Reason> {
        once(&self.folder, &places(brings), || self.library(brings), |file| self.link(brings, file))
    }

    /// What the linker has said of the system until now. Nothing if it has said nothing yet.
    pub fn system(&self) -> Result<Option<Arc<First>>, Reason> {
        let read = |file: &Path| {
            let bytes = fs::read(file).map_err(|error| error.to_string())?;
            serde_json::from_slice(&bytes).map_err(|error| error.to_string())
        };
        known(&self.folder, SYSTEM, |file| self.stable.shelf.systems.get(file, || read(file)).ok())
    }

    /// Adds what the linker says of the system in a program that it has linked whole. The other programs of the part
    /// ask for the same things, or nearly. If it does not work, [`knows_no_more`](Self::knows_no_more) says why.
    pub fn learn_from(&self, program: &Path) {
        // Cargo deletes it before the next one is linked.
        let Ok(program) = fs::read(program) else { return };
        if let Err(reason) = self.learn(&program) {
            let _ = fs::write(refused(&self.folder, SYSTEM), reason);
        }
    }

    /// Why nobody learns more of the system for a while.
    pub fn knows_no_more(&self) -> Option<Reason> {
        refusal(&refused(&self.folder, SYSTEM))
    }

    /// The same with anything that it has linked. If several do it at once, the last one counts, and what the others
    /// knew is learned again when somebody asks for it.
    fn learn(&self, linked: &[u8]) -> Result<(), Reason> {
        // Somebody may have linked the program again in two parts.
        let newer = First::read(linked, &format!("@rpath/{LIBRARY}"))?;
        let before = self.system().ok().flatten();
        let mut now = before.as_deref().cloned().unwrap_or_default();
        now.add(newer);
        if before.is_some_and(|it| *it == now) {
            return Ok(());
        }
        let write = || {
            let desk = TempDir::with_prefix_in(MAKING, &self.folder)?;
            let unfinished = desk.path().join(SYSTEM);
            fs::write(&unfinished, serde_json::to_vec(&now)?)?;
            fs::rename(unfinished, self.folder.join(SYSTEM))
        };
        write().map_err(|error| format!("we cannot write in {}: {error}", self.folder.display()))
    }

    /// Links a library, and then writes in a file what it is called and where everything is in it.
    fn link(&self, brings: u64, file: &Path) -> Result<(), Reason> {
        let desk = file.parent().unwrap_or(file);
        let write = |name: &str, content: &[u8]| {
            let path = desk.join(name);
            fs::write(&path, content).map_err(|error| format!("we cannot write {}: {error}", path.display()))?;
            Ok::<_, Reason>(path.to_string_lossy().into_owned())
        };
        // Everything that it offers is there, and whatever those names use. Nothing else that starts by itself is.
        let copies = self.recipe.copies(&self.folder.join(LIBRARIES));
        let mut offered = stable::Stable::read(&copies)?.offered;
        offered.retain(|it| it.starts & !brings == 0 && is_plain(&it.name));
        let anchor = offered.iter().filter(|it| it.is_anchor()).map(|it| &it.name).min();
        let anchor = anchor.ok_or("the stable libraries have nothing for others")?;
        let public = offered.iter().filter(|it| it.is_public() || it.name == *anchor);
        let public: String = public.flat_map(|it| [&it.name, "\n"]).collect();
        let wanted: String = offered.iter().flat_map(|it| ["-u ", &it.name, "\n"]).collect();
        let [public, wanted] = [write("public", public.as_bytes())?, write("wanted", wanted.as_bytes())?];

        let library = desk.join("library");
        let copies = copies.iter().map(|it| it.to_string_lossy().into_owned());
        let to = ["-o".into(), library.to_string_lossy().into_owned()];
        let mut args: Vec<_> = copies.chain(self.recipe.words.iter().cloned()).chain(to).collect();
        args.push("-dynamiclib".into());
        // Without a name of its own it would have that of this folder, which is another one each time.
        args.extend(for_ld(&["-install_name", "@rpath/libstable.dylib"]));
        // This one goes to the linker as it is. Its compiler would read it word by word.
        args.push(format!("-Wl,@{wanted}"));
        // With the newer format, a name that nobody has is an error when the program starts, not a jump to zero.
        args.extend(for_ld(&["-fixup_chains", "-exported_symbols_list", &public]));
        args.extend(self.inside.about.shim.iter().flat_map(|it| for_ld(&["-U", it])));
        let linked = self.linker.link(self.stable, &args, desk);
        let linked = linked.map_err(|error| format!("the linker does not run: {error}"))?;
        if !linked.output.status.success() {
            return Err(format!("the stable libraries cannot be linked by themselves: {}", linked.complaint()));
        }
        linked.check(&args, self.linker)?;

        let bytes = fs::read(&library).map_err(|error| error.to_string())?;
        let image = Image::read(&bytes)?;
        self.check(&image, brings)?;
        // Programs take nearly the same from the system. If it does not work, a program can still say all of it.
        let _ = self.learn(&bytes);
        let defined: HashMap<_, _> = image.defined.iter().map(|it| (it.name, it)).collect();
        let offered: Vec<_> = offered.iter().filter_map(|it| defined.get(it.name.as_str()).copied()).collect();
        let places = Places::new(&offered, anchor)?;
        // With another content it has another name, so a program never finds one with other places.
        let leaf = format!("{LIBRARY}{}.dylib", &blake3::hash(&bytes).to_hex()[..16]);
        let bytes = places.0.write(&(&leaf, bytes.len(), anchor)).map_err(|error| error.to_string())?;
        let finish = || {
            // Nobody reads it whole again, so it has to be on the disk before somebody believes in it.
            File::open(&library)?.sync_all()?;
            fs::rename(&library, self.folder.join(&leaf))?;
            fs::write(file, bytes)
        };
        finish().map_err(|error| format!("we cannot write in {}: {error}", self.folder.display()))
    }

    /// Whether what the linker made is what we wanted.
    fn check(&self, library: &Image, brings: u64) -> Result<(), Reason> {
        let expected = self.inside.about.starts.iter().enumerate().filter(|(bit, _)| brings & 1 << bit != 0);
        let expected: usize = expected.map(|(_, starts)| starts).sum();
        if library.starts != expected {
            return Err(format!("{} functions start by themselves, and we expected {expected}", library.starts));
        }
        // Only these are the same place for the library as for the program.
        let is_known = |it: &&&str| ["/", "@rpath/", "@executable_path/"].iter().any(|start| it.starts_with(start));
        if let Some(other) = library.libraries.iter().find(|it| !is_known(it)) {
            return Err(format!("the program looks for {other} from the place where it is"));
        }
        let from_anybody = library.imports.iter().filter(|it| it.from.is_none());
        match from_anybody.map(|it| it.name).find(|name| !self.inside.about.shim.iter().any(|it| it == name)) {
            Some(name) => Err(format!("the stable libraries want {name}, and we do not know from whom")),
            None => Ok(()),
        }
    }
}

impl Inside {
    /// What somebody wrote in a file about them.
    fn read(file: &Path) -> Result<Self, Reason> {
        let (about, names) = table(file)?;
        Ok(Self { names: Names(names), about, seen: Files::default() })
    }
}

impl From<stable::Stable> for Inside {
    fn from(stable: stable::Stable) -> Self {
        let about = About { shim: stable.shim, starts: stable.starts };
        Self { names: stable.names, about, seen: Files::default() }
    }
}

/// The library of a part, and what a program has to know to use it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Library {
    pub path: PathBuf,
    pub size: u64,
    /// The name that every other is found from.
    pub anchor: String,
    pub places: Places,
}

impl Library {
    /// The one that a file next to it is about.
    fn read(file: &Path) -> Result<Self, Reason> {
        let ((leaf, size, anchor), places) = table::<(String, _, _)>(file)?;
        Ok(Self { path: file.with_file_name(leaf), size, anchor, places: Places(places) })
    }

    /// How a program calls it. The program says where to look for it.
    pub fn name(&self) -> String {
        format!("@rpath/{}", leaf(&self.path))
    }
}

/// Deletes the shared parts that no link has used for so long.
pub(crate) fn clean(shared: &Path, unused_for: Duration) -> io::Result<()> {
    for entry in fs::read_dir(shared)? {
        let folder = entry?.path();
        if !folder.is_dir() || !is_ours(&folder) {
            continue;
        }
        // Without the first, somebody is making it now, or died doing it.
        let used = [folder.join(ABOUT), folder.clone()].iter().find_map(|it| fs::metadata(it).ok()?.modified().ok());
        if used.is_some_and(|it| it.elapsed().unwrap_or_default() >= unused_for) {
            // It goes away in one step, because a program must not find half of it.
            let gone = TempDir::with_prefix_in(MAKING, shared)?;
            match fs::rename(&folder, gone.path().join("part")).and_then(|()| gone.close()) {
                // Somebody else has cleaned it, or was writing in it until now. What is left is for the next time.
                Err(error) if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty) => {
                    return Err(error);
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Whether a folder is called like a part, or like what is not complete. Whoever has the cache in a folder of their own
/// can have had another one there with the name of ours, and what is in it is theirs.
fn is_ours(folder: &Path) -> bool {
    let name = leaf(folder);
    let is_key = name.len() == 64 && name.bytes().all(|it| it.is_ascii_hexdigit());
    is_key || name.starts_with(MAKING)
}

/// Deletes a folder with everything in it, if it is there.
fn remove(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// What somebody wrote about each of many names, if it is whole.
fn table<T: DeserializeOwned>(file: &Path) -> Result<(T, Table), Reason> {
    let bytes = fs::read(file).map_err(|error| format!("we cannot read {}: {error}", file.display()))?;
    Table::read(&bytes).ok_or_else(|| format!("{} is damaged", file.display()))
}

/// Tells whoever cleans that somebody uses this now. If it does not work, it is only made again some day.
fn use_now(file: &Path) {
    let used = fs::metadata(file).and_then(|it| it.modified());
    if used.is_ok_and(|it| it.elapsed().unwrap_or_default() > NOW) {
        let _ = File::open(file).and_then(|it| it.set_modified(SystemTime::now()));
    }
}

/// Whether a list of names for the linker can have this one. In those, other letters say more than themselves.
fn is_plain(name: &str) -> bool {
    name.bytes().all(|it| it.is_ascii_alphanumeric() || matches!(it, b'_' | b'.' | b'$'))
}

/// The name of the file about the library for the programs in which only this starts by itself.
fn places(brings: u64) -> String {
    format!("places-{brings:x}")
}

fn leaf(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// What is in a file of a folder, or the reason if somebody has found lately that it cannot be made. Nothing if it is
/// not there, or if it is not whole.
fn known<T>(folder: &Path, name: &str, read: impl Fn(&Path) -> Option<T>) -> Result<Option<T>, Reason> {
    match read(&folder.join(name)) {
        Some(it) => Ok(Some(it)),
        None => refusal(&refused(folder, name)).map_or(Ok(None), Err),
    }
}

/// Makes a file in the folder of a part, unless it is known. Whoever makes it gets a path in a folder that goes away
/// afterwards. The others wait, also those of other parts, because the linker of each can take gigabytes.
fn once<T>(
    folder: &Path,
    name: &str,
    known: impl Fn() -> Result<Option<T>, Reason>,
    make: impl FnOnce(&Path) -> Result<(), Reason>,
) -> Result<T, Reason> {
    let wrong = |error: io::Error| format!("we cannot work in {}: {error}", folder.display());
    if let Some(known) = known()? {
        return Ok(known);
    }
    let lock = File::create(folder.with_file_name("lock")).map_err(wrong)?;
    lock.lock().map_err(wrong)?;
    // Somebody may have done it while we were waiting.
    if let Some(known) = known()? {
        return Ok(known);
    }
    // It is only room on the disk. The linker of somebody who died can still be writing there.
    let _ = sweep(folder, Duration::ZERO);
    let desk = TempDir::with_prefix_in(MAKING, folder).map_err(wrong)?;
    let unfinished = desk.path().join(name);
    if let Err(reason) = make(&unfinished) {
        let _ = fs::write(refused(folder, name), &reason);
        return Err(reason);
    }
    fs::rename(unfinished, folder.join(name)).map_err(wrong)?;
    known()?.ok_or_else(|| format!("{name} of {} is not as we wrote it", folder.display()))
}

/// Where it says why a file of a folder cannot be made.
fn refused(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("refused-{name}"))
}

/// Why something could not be made, if that is still worth believing.
fn refusal(file: &Path) -> Option<Reason> {
    let age = fs::metadata(file).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    if age > PATIENCE { None } else { fs::read_to_string(file).ok() }
}

/// Deletes what those who died left half made, if it is so old that nobody can be making it now.
pub(crate) fn sweep(folder: &Path, age: Duration) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let is_old = || Ok::<_, io::Error>(entry.metadata()?.modified()?.elapsed().unwrap_or_default() >= age);
        if entry.file_name().to_string_lossy().starts_with(MAKING) && is_old()? {
            remove(&entry.path())?;
        }
    }
    Ok(())
}

/// Copies the library of a part to the folder of a program, by way of a desk there. On a disk that can do it, the copy
/// takes no room.
pub(crate) fn keep(library: &Path, desk: &Path, folder: &Path) -> io::Result<()> {
    let [unfinished, copy] = [desk, folder].map(|it| it.join(leaf(library)));
    if !copy.exists() {
        fs::copy(library, &unfinished)?;
        fs::rename(unfinished, copy)?;
    }
    Ok(())
}

/// Deletes the libraries of parts in the folder of a program that are not this one.
pub(crate) fn keep_only(library: Option<&Path>, folder: &Path) -> io::Result<()> {
    let name = library.map(leaf);
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let other = entry.file_name().to_string_lossy().into_owned();
        if other.starts_with(LIBRARY) && Some(other) != name {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Creates a folder that only its owner can enter, unless it is there: what is inside is run.
fn create(folder: &Path) -> io::Result<()> {
    make_folder(folder, 0o700)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::*;
    use crate::image::Import;
    use crate::linker::CC;
    use crate::testing::{library, linker, linker_with, object, run, stable};

    /// Somewhere for the libraries, and a place there for shared parts.
    struct Place(TempDir, PathBuf);

    impl Place {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let shared = dir.path().join("shared");
            Self(dir, shared)
        }

        fn shared(&self) -> &Path {
            &self.1
        }

        fn stable(&self) -> Stable<'_> {
            Stable { shared: self.shared(), ..stable() }
        }

        /// The part for a recipe whose libraries do not change.
        fn part<'a>(&'a self, recipe: &'a Recipe, linker: &'a Linker) -> Result<Part<'a>, Reason> {
            Part::make(recipe, linker, self.stable(), &|_| true)
        }

        /// The recipe for some libraries of C, each with these files.
        fn recipe(&self, libraries: &[(&str, &[&str])]) -> Recipe {
            let library = |(name, members): &(&str, &[&str])| (library(self.0.path(), name, members), name.to_string());
            let words =
                ["-arch", "arm64", "-mmacosx-version-min=11.0.0", "-Wl,-dead_strip", "-lSystem", "-nodefaultlibs"];
            let words = words.map(str::to_owned).to_vec();
            Recipe { libraries: libraries.iter().map(library).collect(), words, images: Vec::new() }
        }
    }

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    fn older(file: &Path, by: Duration) {
        File::open(file).unwrap().set_modified(SystemTime::now() - by).unwrap();
    }

    /// The names that other images can find in a library, as the system's own tool sees them.
    fn exports(library: &Library) -> Vec<String> {
        let mut tool = std::process::Command::new("/usr/bin/dyld_info");
        let output = tool.arg("-exports").arg(&library.path).output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let names = text.lines().filter(|it| it.trim_start().starts_with("0x"));
        let mut names: Vec<_> = names.filter_map(|it| it.split_whitespace().nth(1).map(str::to_owned)).collect();
        names.sort();
        names
    }

    /// Those of these names that a program can use.
    fn found<'a>(library: &Library, names: &[&'a str]) -> Vec<&'a str> {
        names.iter().copied().filter(|it| library.places.get(it).is_some()).collect()
    }

    const ONE: &str = "int two(void); int one(void) { return two() - 1; }";
    const TWO: &str =
        "__attribute__((visibility(\"hidden\"))) int hidden(void) { return 2; } int two(void) { return hidden(); }";
    const ALLOC: &str = "_RNvCs6dWlJzLIJ2Z_7___rustc12___rust_alloc";
    const STARTS: &str = "int calls = 0; __attribute__((constructor)) static void start(void) { calls++; }";

    #[test]
    fn it_has_everything_and_is_made_once() {
        let place = Place::new();
        let (recipe, linker) = (place.recipe(&[("a-1", &[ONE]), ("b-1", &[TWO])]), linker());
        let part = place.part(&recipe, &linker).unwrap();
        let library = part.make_library(0).unwrap();
        assert_eq!(found(&library, &["_one", "_two", "_hidden", "_three"]), ["_one", "_two", "_hidden"]);
        let content = blake3::hash(&fs::read(&library.path).unwrap()).to_hex();
        assert_eq!(leaf(&library.path), format!("libstable-{}.dylib", &content[..16]), "another content, another name");
        let before = [ABOUT, LIBRARIES].map(|it| Stamp::of(&part.folder.join(it)).unwrap().inode());
        // The libraries of the first program that wanted it can go away.
        recipe.libraries.iter().for_each(|(it, _)| fs::remove_file(it).unwrap());
        let again = place.part(&recipe, &linker).unwrap();
        let [one, other] = [&part, &again].map(|it| (&it.inside.names, &it.inside.about));
        assert_eq!((again.make_library(0).unwrap(), other), (library, one));
        assert_eq!([ABOUT, LIBRARIES].map(|it| Stamp::of(&part.folder.join(it)).unwrap().inode()), before);
        let mode = fs::metadata(&part.folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "nobody else can put something in it");
    }

    #[test]
    fn nobody_who_links_makes_it_or_waits_for_it() {
        let place = Place::new();
        let (recipe, linker) = (place.recipe(&[("a-1", &[ONE, TWO, STARTS])]), linker());
        let find = || Part::find(&recipe, &linker, place.stable()).unwrap();
        assert!(find().is_none());
        assert!(!place.shared().exists());
        let folder = place.part(&recipe, &linker).unwrap().folder;
        // Somebody is making something now.
        let lock = File::open(place.shared().join("lock")).unwrap();
        lock.lock().unwrap();
        let part = find().unwrap();
        assert_eq!([0, 1].map(|it| part.library(it)), [Ok(None), Ok(None)]);
        fs::rename(folder.join(ABOUT), folder.join("making-about")).unwrap();
        assert!(find().is_none());
        fs::rename(folder.join("making-about"), folder.join(ABOUT)).unwrap();
        lock.unlock().unwrap();
        let made = part.make_library(1).unwrap();
        lock.lock().unwrap();
        assert_eq!([0, 1].map(|it| part.library(it).unwrap()), [None, Some(made)]);
        // And whoever wants to make what is there has nothing to do.
        assert!(part.make_library(1).is_ok() && place.part(&recipe, &linker).is_ok());
    }

    /// Somebody leaves while we are still behind, and make what the next program could have used.
    #[test]
    fn a_part_does_not_bring_back_a_cache_that_somebody_has_deleted() {
        let place = Place::new();
        let (recipe, linker) = (place.recipe(&[("a-1", &[ONE, TWO])]), linker());
        let cache = place.0.path().join("cache");
        let shared = &cache.join("parts");
        let is_made = || Part::make(&recipe, &linker, Stable { shared, ..stable() }, &|_| true).is_ok();
        assert!(!is_made() && !cache.exists());
        fs::create_dir(&cache).unwrap();
        assert!(is_made());
    }

    #[test]
    fn a_library_that_changes_while_we_copy_it_is_refused() {
        let place = Place::new();
        let (recipe, linker) = (place.recipe(&[("a-1", &[ONE, TWO])]), linker());
        let made = Part::make(&recipe, &linker, place.stable(), &|_| false);
        assert!(made.is_err_and(|it| it.contains("liba-1.rlib is not as it was")));
    }

    #[test]
    fn others_only_see_what_a_plugin_can_look_for() {
        let place = Place::new();
        let code = "int _RNvCs1234_3low4mine(void) { return 1; } int _RNvCs1234_3low5yours(void) { return 1; }";
        let (recipe, linker) = (place.recipe(&[("a-1", &[ONE, TWO, code])]), linker());
        let library = place.part(&recipe, &linker).unwrap().make_library(0).unwrap();
        assert_eq!(library.anchor, "__RNvCs1234_3low4mine");
        assert_eq!(exports(&library), ["__RNvCs1234_3low4mine", "_one", "_two"]);
        assert_eq!(found(&library, &["_hidden", "__RNvCs1234_3low5yours"]).len(), 2);
    }

    #[test]
    fn the_anchor_is_a_name_that_others_see() {
        let place = Place::new();
        let code = "__attribute__((visibility(\"hidden\"))) int a(void) { return 1; } \
             __attribute__((weak)) int b(void) { return 2; } int c(void) { return 3; }";
        // The linker writes these in another way, and then the name is nowhere.
        let starts = "static void start(void) {} \
             __attribute__((used, section(\"__DATA,__mod_init_func,mod_init_funcs\"))) void (*_a)(void) = start;";
        let (recipe, linker) = (place.recipe(&[("a-1", &[code, starts])]), linker());
        let library = place.part(&recipe, &linker).unwrap().make_library(1).unwrap();
        assert_eq!(library.anchor, "_c");
        assert_eq!(exports(&library), ["_b", "_c"]);
    }

    #[test]
    fn a_place_is_where_the_name_is() {
        let place = Place::new();
        let code = "_Thread_local int each = 1; const int table[4096] = { 1 }; int state = 2;";
        let (recipe, linker) = (place.recipe(&[("a-1", &[ONE, TWO, code])]), linker());
        let library = place.part(&recipe, &linker).unwrap().make_library(0).unwrap();
        // Another program of the system says where each name is.
        let output = std::process::Command::new("/usr/bin/nm").arg(&library.path).output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let address = |name: &str| {
            let line = text.lines().find(|it| it.split_whitespace().nth(2) == Some(name)).unwrap();
            i64::from_str_radix(&line[..16], 16).unwrap()
        };
        for name in ["_one", "_two", "_hidden", "_each", "_table", "_state"] {
            let place = library.places.get(name).unwrap();
            assert_eq!(i64::from(place.distance), address(name) - address(&library.anchor), "{name}");
            assert_eq!(place.is_of_thread, name == "_each", "{name}");
        }
    }

    #[test]
    fn what_the_linker_says_of_the_system_is_kept_for_ours() {
        let place = Place::new();
        let code = "int puts(const char *); int one(void) { return puts(\"\"); }";
        let (recipe, linker) = (place.recipe(&[("a-1", &[code])]), linker());
        let part = place.part(&recipe, &linker).unwrap();
        assert_eq!(part.system(), Ok(None), "nobody has linked anything");
        part.make_library(0).unwrap();
        let of_library = part.system().unwrap().unwrap();

        let folder = place.0.path();
        object(folder, "main", "int rand(void); int main(void) { return rand() < 0; }");
        run(folder, CC, &["main.o", "-arch", "arm64", "-mmacosx-version-min=11.0.0", "-o", "app"]);
        let app = folder.join("app");
        part.learn_from(&app);
        assert_ne!(part.system().unwrap().unwrap(), of_library, "nobody else asks for a random number");
        let file = part.folder.join(SYSTEM);
        let before = Stamp::of(&file).unwrap();
        part.learn_from(&app);
        part.learn_from(&folder.join("nowhere"));
        assert_eq!(Stamp::of(&file).unwrap(), before, "whoever has read it does not have to do it again");
        assert_eq!(part.knows_no_more(), None, "Cargo has deleted that one");

        part.learn_from(&folder.join("main.c"));
        assert_eq!(part.knows_no_more().unwrap(), "it is not a program");
        assert!(part.system().unwrap().is_some(), "what it knew is still true");
        fs::write(&file, "{").unwrap();
        assert_eq!(part.system(), Err("it is not a program".into()), "whoever links says why");
        part.learn_from(&app);
        assert!(part.system().unwrap().is_some());
    }

    #[test]
    fn a_program_in_which_less_starts_by_itself_gets_another_library() {
        let place = Place::new();
        let user = "extern int calls; int count(void) { return calls; }";
        let (recipe, linker) = (place.recipe(&[("a-1", &["int one(void) { return 1; }", user, STARTS])]), linker());
        let part = place.part(&recipe, &linker).unwrap();
        let names = ["_one", "_calls", "_count"];
        assert_eq!(found(&part.make_library(0).unwrap(), &names), ["_one"]);
        assert_eq!(found(&part.make_library(1).unwrap(), &names), names);
    }

    #[test]
    fn a_library_that_is_not_what_we_wanted_is_refused() {
        let place = Place::new();
        let code = format!("int {ALLOC}(void); int three(void) {{ return {ALLOC}(); }}");
        let (recipe, linker) = (place.recipe(&[("a-1", &[ONE, TWO, STARTS, &code])]), linker());
        let part = place.part(&recipe, &linker).unwrap();
        let ask = |starts: usize, brings: u64| part.check(&Image { starts, ..Image::default() }, brings);
        assert_eq!((ask(0, 0), ask(1, 1)), (Ok(()), Ok(())));
        assert!(ask(1, 0).unwrap_err().contains("we expected 0"));
        assert!(ask(0, 1).unwrap_err().contains("we expected 1"));

        let ask = |name: &str| {
            let imports = vec![Import { name, from: None }];
            part.check(&Image { imports, ..Image::default() }, 0)
        };
        assert_eq!(ask(&format!("_{ALLOC}")), Ok(()));
        assert!(ask("_one").unwrap_err().contains("_one"));
    }

    #[test]
    fn a_library_that_the_linker_finds_by_itself_is_refused() {
        let place = Place::new();
        let mut recipe = place.recipe(&[("a-1", &["int far(void); int one(void) { return far(); }"])]);
        let far = library(place.0.path(), "far", &["int far(void) { return 1; }"]);
        fs::rename(&far, far.with_extension("a")).unwrap();
        recipe.words.extend(["-L".into(), place.0.path().display().to_string(), "-lfar".into()]);
        let linker = linker();
        let reason = place.part(&recipe, &linker).unwrap().make_library(0).unwrap_err();
        assert!(reason.contains("libfar.a by itself"), "{reason}");
    }

    #[test]
    fn a_program_without_the_allocator_stops_at_the_start() {
        let place = Place::new();
        let code = format!("int {ALLOC}(void); int one(void) {{ return 0; }} int two(void) {{ return {ALLOC}(); }}");
        let (recipe, linker) = (place.recipe(&[("a-1", &[&code])]), linker());
        let library = place.part(&recipe, &linker).unwrap().make_library(0).unwrap();
        let folder = place.0.path();
        fs::copy(&library.path, folder.join("libstable.dylib")).unwrap();
        let says = |name: &str, more: &str| {
            object(folder, name, &format!("int one(void); int main(void) {{ return one(); }} {more}"));
            let object = format!("{name}.o");
            run(folder, CC, &[&object, "libstable.dylib", "-Wl,-rpath,@executable_path", "-o", name]);
            let output = std::process::Command::new(folder.join(name)).output().unwrap();
            (output.status.success(), String::from_utf8(output.stderr).unwrap())
        };
        assert_eq!(says("with", &format!("int {ALLOC}(void) {{ return 1; }}")), (true, String::new()));
        let (is_fine, complaint) = says("without", "");
        assert!(!is_fine && complaint.contains(ALLOC), "it does not wait for somebody to call it: {complaint}");
    }

    #[test]
    fn anything_that_changes_the_library_changes_its_key() {
        let (one, other) = (PathBuf::from("/t/libone-1.rlib"), PathBuf::from("/t/libother-1.rlib"));
        let linker = linker();
        let recipe = |libraries: &[(&PathBuf, &str)], words: &[&str]| Recipe {
            libraries: libraries.iter().map(|(path, identity)| (path.to_path_buf(), identity.to_string())).collect(),
            words: words.iter().map(|it| it.to_string()).collect(),
            images: Vec::new(),
        };
        let plain = recipe(&[(&one, "1"), (&other, "2")], &["-la", "-lb"]).key(&linker);
        for changed in [
            recipe(&[(&one, "1"), (&other, "3")], &["-la", "-lb"]),
            recipe(&[(&other, "2"), (&one, "1")], &["-la", "-lb"]),
            recipe(&[(&one, "1"), (&one.with_file_name("libthird-1.rlib"), "2")], &["-la", "-lb"]),
            recipe(&[(&one, "1")], &["-la", "-lb"]),
            recipe(&[(&one, "1"), (&other, "2")], &["-lb", "-la"]),
            Recipe {
                images: vec![(one.clone(), Stamp::of(Path::new("/")).unwrap())],
                ..recipe(&[(&one, "1"), (&other, "2")], &["-la", "-lb"])
            },
        ] {
            assert_ne!(changed.key(&linker), plain, "{changed:?}");
        }
        let elsewhere = PathBuf::from("/another/worktree/libone-1.rlib");
        let same = recipe(&[(&elsewhere, "1"), (&other, "2")], &["-la", "-lb"]);
        assert_eq!(same.key(&linker), plain);
        assert_ne!(same.key(&linker_with(&[("MACOSX_DEPLOYMENT_TARGET", "12.0")])), plain);
    }

    #[test]
    fn what_cannot_be_linked_by_itself_is_refused_with_what_the_linker_says() {
        let place = Place::new();
        let recipe = place.recipe(&[("a-1", &["int nobody(void); int one(void) { return nobody(); }"])]);
        let linker = linker();
        let part = place.part(&recipe, &linker).unwrap();
        let reason = part.make_library(0).unwrap_err();
        assert!(reason.contains("by themselves") && reason.contains("_nobody"), "{reason}");
        let left: Vec<_> = fs::read_dir(&part.folder).unwrap().map(|it| it.unwrap().file_name()).collect();
        assert!(left.iter().all(|it| !it.to_string_lossy().starts_with(MAKING)), "{left:?}");
    }

    #[test]
    fn what_somebody_looks_for_next_to_the_program_is_refused() {
        for (called, is_fine) in [("@rpath", true), ("@executable_path", true), ("@loader_path", false), (".", false)] {
            let place = Place::new();
            let mut recipe = place.recipe(&[("a-1", &["int far(void); int one(void) { return far(); }"])]);
            object(place.0.path(), "far", "int far(void) { return 1; }");
            let name = format!("{called}/libfar.dylib");
            run(place.0.path(), CC, &["-dynamiclib", "far.o", "-o", "libfar.dylib", "-install_name", &name]);
            recipe.words.push(place.0.path().join("libfar.dylib").display().to_string());
            let linker = linker();
            let library = place.part(&recipe, &linker).unwrap().make_library(0);
            assert_eq!(library.is_ok(), is_fine, "{name}: {library:?}");
            assert!(is_fine || library.unwrap_err().contains(&name));
        }
    }

    #[test]
    fn two_libraries_with_one_name_are_refused() {
        let place = Place::new();
        let mut recipe = place.recipe(&[("a-1", &[ONE])]);
        recipe.libraries.push(recipe.libraries[0].clone());
        assert!(place.part(&recipe, &linker()).is_err_and(|it| it.contains("same name")));
    }

    #[test]
    fn a_name_with_odd_letters_is_not_taken_for_a_pattern() {
        let place = Place::new();
        let odd = "int odd(void) __asm(\"_o*\"); int odd(void) { return 1; } int other(void) { return 2; }";
        let (recipe, linker) = (place.recipe(&[("a-1", &[odd])]), linker());
        let library = place.part(&recipe, &linker).unwrap().make_library(0).unwrap();
        assert_eq!(found(&library, &["_o*", "_other"]), ["_other"]);
    }

    /// What is known of a file.
    fn thing(folder: &Path) -> Result<Option<String>, Reason> {
        known(folder, "thing", |file| fs::read_to_string(file).ok())
    }

    #[test]
    fn a_refusal_is_believed_for_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let folder = &dir.path().join("key");
        fs::create_dir(folder).unwrap();
        let ask = |answer: Result<(), &str>| {
            let make = |file: &Path| {
                fs::write(file, "done").unwrap();
                answer.map_err(str::to_owned)
            };
            once(folder, "thing", || thing(folder), make)
        };
        assert_eq!(ask(Err("no room")), Err("no room".into()));
        assert_eq!(ask(Ok(())), Err("no room".into()));
        older(&folder.join("refused-thing"), PATIENCE + Duration::from_secs(1));
        assert_eq!(ask(Ok(())), Ok("done".into()));
        assert_eq!(ask(Err("another")), Ok("done".into()));
    }

    #[test]
    fn what_is_damaged_or_gone_is_made_again() {
        let place = Place::new();
        let (recipe, linker) = (place.recipe(&[("a-1", &[ONE, TWO])]), linker());
        let library = || place.part(&recipe, &linker).unwrap().make_library(0).unwrap();
        let before = library();
        let folder = before.path.parent().unwrap();
        for file in [folder.join(ABOUT), folder.join("places-0"), before.path.clone()] {
            let whole = fs::read(&file).unwrap();
            fs::write(&file, &whole[..whole.len() / 2]).unwrap();
            assert_eq!(library(), before);
            assert!(fs::read(&file).unwrap() == whole, "{}", file.display());
            fs::remove_file(&file).unwrap();
            assert_eq!(library(), before);
            assert!(fs::read(&file).unwrap() == whole, "{}", file.display());
        }
    }

    #[test]
    fn many_at_once_make_it_once_and_sweep_what_others_left() {
        let dir = tempfile::tempdir().unwrap();
        let folders = ["one", "other"].map(|it| dir.path().join(it));
        folders.iter().for_each(|it| fs::create_dir_all(it.join("making-dead")).unwrap());
        // Those who want something else wait too.
        let (times, busy) = (AtomicUsize::new(0), AtomicUsize::new(0));
        thread::scope(|scope| {
            for folder in folders.iter().cycle().take(8) {
                scope.spawn(|| {
                    let make = |file: &Path| {
                        times.fetch_add(1, Ordering::Relaxed);
                        assert_eq!(busy.fetch_add(1, Ordering::Relaxed), 0, "one at a time");
                        thread::sleep(Duration::from_millis(50));
                        busy.fetch_sub(1, Ordering::Relaxed);
                        fs::write(file, "whole").map_err(|error| error.to_string())
                    };
                    assert_eq!(once(folder, "thing", || thing(folder), make), Ok("whole".into()));
                });
            }
        });
        assert_eq!(times.into_inner(), folders.len());
        for folder in folders {
            let left: Vec<_> = fs::read_dir(folder).unwrap().map(|it| it.unwrap().file_name()).collect();
            assert_eq!(left, ["thing"]);
        }
    }

    #[test]
    fn a_program_keeps_one_library_and_nothing_that_is_being_made() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("app.link");
        for file in ["libstable-1.dylib", "libstable-2.dylib", "app.link/record", "app.link/making-1/app"] {
            let file = dir.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        let names = || {
            let mut names: Vec<_> = fs::read_dir(&folder).unwrap().map(|it| it.unwrap().file_name()).collect();
            names.sort();
            names
        };
        for library in ["libstable-1.dylib", "libstable-2.dylib", "libstable-2.dylib"] {
            let library = dir.path().join(library);
            keep(&library, &folder.join("making-1"), &folder).unwrap();
            keep_only(Some(&library), &folder).unwrap();
            assert_eq!(names(), [&*leaf(&library), "making-1", "record"]);
        }
        keep_only(None, &folder).unwrap();
        sweep(&folder, DAY).unwrap();
        assert_eq!(names(), ["making-1", "record"], "somebody may be making it now");
        older(&folder.join("making-1"), DAY);
        sweep(&folder, DAY).unwrap();
        assert_eq!(names(), ["record"]);
    }

    #[test]
    fn what_is_not_called_like_ours_stays_however_old_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let folders = [&*Key::default().hex(), "making-dead", "engine", "0123"].map(|it| dir.path().join(it));
        for folder in &folders {
            fs::create_dir(folder).unwrap();
            older(folder, 2 * DAY);
        }
        clean(dir.path(), DAY).unwrap();
        assert_eq!(folders.map(|it| it.exists()), [false, false, true, true]);
    }

    #[test]
    fn what_nobody_uses_is_deleted_and_can_be_made_again() {
        let (place, linker) = (Place::new(), linker());
        let recipes = [("a-1", ONE), ("b-1", TWO)].map(|(name, code)| place.recipe(&[(name, &[code])]));
        let open = |at: usize| place.part(&recipes[at], &linker).unwrap().folder;
        let folders = [open(0), open(1)];
        let dead = place.shared().join("making-dead");
        fs::create_dir(&dead).unwrap();
        older(&dead, 2 * DAY);
        folders.iter().for_each(|it| older(&it.join(ABOUT), 2 * DAY));
        open(1);
        let lock = place.shared().join("lock");
        older(&lock, 2 * DAY);
        clean(place.shared(), DAY).unwrap();
        assert_eq!([&folders[0], &folders[1], &dead, &lock].map(|it| it.exists()), [false, true, false, true]);
        assert_eq!(open(0), folders[0]);
    }
}
