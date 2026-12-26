//! Something that Cargo makes with one run of rustc: a library, its tests, a program.
//!
//! Cargo gives each of them a directory of its own, its *home*, whose name depends on the package, its features, its
//! profile and all that it uses. So the same crate can have several, and several questions can need the same one. Cargo
//! also leaves a copy of a program where people look for it.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use blake3::Hasher;
use serde::{Deserialize, Serialize};

use super::dep_info::DepInfo;
use super::files::{Stamp, Still, stamp, time};
use crate::cargo::{self, Artifact, Built};

/// Where Cargo keeps what it knows, in a home.
const NOTES: &str = "fingerprint";

/// The file that it leaves there when it starts rustc. Since 1.102 the name says what it makes, as
/// `lib-leaf.timestamp`.
const STARTED: &str = "invoked.timestamp";

/// Something that Cargo makes with one run of rustc.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Part {
    /// Its own directory: `…/build/leaf/7f10ab`.
    pub home: PathBuf,
    /// As Cargo describes it.
    artifact: Artifact,
    /// The files that rustc leaves, in the order of those that Cargo names: the same ones, or what those are copies of.
    files: Vec<PathBuf>,
    /// Which of those before it in its plan it is made with, also through others. Nothing if nobody knows.
    pub below: Option<Vec<usize>>,
}

impl Part {
    /// What Cargo has described, given how all that it named was then. Nothing if we cannot find it.
    pub fn find(artifact: &Artifact, left: &Still) -> Option<Self> {
        let home = home(artifact, left)?;
        let file = |named: &PathBuf| match named.starts_with(&home) {
            true => Some(named.clone()),
            false => original(&home, named, left.get(named)?),
        };
        let files = artifact.filenames.iter().map(file).collect::<Option<Vec<_>>>()?;
        // What is a directory may be another one with the same date.
        let is_simple = files.iter().all(|it| it.is_file());
        is_simple.then(|| Self { home, artifact: artifact.clone(), files, below: None })
    }

    /// As Cargo calls it when it does not compile.
    pub fn name(&self) -> String {
        name(&self.artifact)
    }

    /// Its package, as Cargo calls it when it says what a build script has said: `leaf@0.1.0`.
    pub fn package(&self) -> String {
        label(&self.artifact.package_id)
    }

    /// What Cargo names.
    pub fn names(&self) -> impl Iterator<Item = &Path> {
        self.artifact.filenames.iter().map(PathBuf::as_path)
    }

    /// Whether somebody works on its sources here. Cargo does not look at those of the others.
    pub fn is_local(&self) -> bool {
        cargo::is_local(&self.artifact.package_id)
    }

    /// Whether Cargo found it as it had to be.
    pub fn is_fresh(&self) -> bool {
        self.artifact.fresh
    }

    /// Whether Cargo runs it to know how to build something else.
    pub fn is_script(&self) -> bool {
        self.artifact.target.kind.iter().any(|it| it == "custom-build")
    }

    /// Whether the code of what it is made with is inside, and not only what that shows to others.
    pub fn is_linked(&self) -> bool {
        self.artifact.profile.test || self.artifact.target.kind.iter().any(|it| it != "lib" && it != "rlib")
    }

    /// What there is to say when it is there.
    pub fn built(&self, is_new: bool) -> Built<'_> {
        self.artifact.built(is_new)
    }

    /// How its files are now.
    pub fn outputs(&self) -> Still {
        Still::built(self.files.iter().cloned())
    }

    /// How its files were, given how all that Cargo named was then.
    pub fn outputs_in(&self, left: &Still) -> Still {
        self.pairs().map(|(file, named)| (file.to_owned(), left.get(named))).collect()
    }

    /// A name for what others see of it when they are compiled. rustc reads the metadata of a library, and runs a
    /// macro. Nobody is compiled with a program, and it takes a while to read one, so there it is enough to know
    /// whether it is another one.
    pub fn face(&self) -> io::Result<String> {
        let mut key = Hasher::new();
        if self.is_for_others() {
            let is_metadata = |it: &&PathBuf| it.extension().is_some_and(|it| it == "rmeta");
            let metadata: Vec<_> = self.files.iter().filter(is_metadata).collect();
            let seen = if metadata.is_empty() { self.files.iter().collect() } else { metadata };
            seen.into_iter().try_for_each(|it| key.update_reader(File::open(it)?).map(drop))?;
        } else {
            self.files.iter().try_for_each(|it| fs::metadata(it).map(drop))?;
            self.outputs().add_to(&mut key);
        }
        Ok(key.finalize().to_string())
    }

    /// Whether others can be compiled with it.
    fn is_for_others(&self) -> bool {
        let is_for_others = |kind: &String| ["lib", "rlib", "dylib", "proc-macro"].contains(&kind.as_str());
        !self.artifact.profile.test && self.artifact.target.kind.iter().any(is_for_others)
    }

    /// What rustc read to make it, and the directory where it was.
    pub fn read(&self) -> Option<(PathBuf, DepInfo)> {
        let read = read(&self.home)?;
        let (main, first) = (&self.artifact.target.src_path, read.sources.first()?);
        // Cargo starts it at the top of the workspace, or in a package that is not below it.
        let base = if first.is_absolute() { self.artifact.manifest_path.parent() } else { up(main, first) };
        Some((base?.to_owned(), read))
    }

    /// What Cargo keeps of what rustc said.
    pub fn said(&self) -> Vec<String> {
        let files = fs::read_dir(self.notes()).into_iter().flatten().flatten();
        let mut said = files.filter(|it| it.file_name().as_encoded_bytes().starts_with(b"output-")).map(|it| it.path());
        let text = said.next().and_then(|it| fs::read(it).ok()).unwrap_or_default();
        String::from_utf8_lossy(&text).lines().map(str::to_owned).collect()
    }

    /// When rustc started to make it, by the clock that dates the files.
    pub fn started(&self) -> Option<(i64, i64)> {
        started(&self.home)
    }

    /// Deletes what Cargo knows about it, so that it makes it again.
    pub fn forget(&self) -> io::Result<()> {
        fs::read_dir(self.notes())?.try_for_each(|it| fs::remove_file(it?.path()))
    }

    /// Leaves everything as Cargo does before it starts rustc. Whatever happens to us then, Cargo knows that nobody has
    /// ended this, and does it itself the next time that it runs.
    pub fn clear(&self) -> io::Result<()> {
        self.forget()?;
        for (file, named) in self.pairs() {
            // rustc prefers the code of a library, even if what it shows is newer. And some linkers write into the file
            // that is there, which can be the one that people have.
            let is_code = file.extension().is_some_and(|it| it == "rlib");
            if (is_code || file != named) && file.exists() {
                fs::remove_file(file)?;
            }
        }
        fs::write(self.notes().join(STARTED), "")
    }

    /// Leaves a copy where people look for it, unless it is there. Another part can have left one with the same name.
    pub fn leave_copies(&self) -> io::Result<()> {
        for (file, named) in self.pairs().filter(|(file, named)| file != named) {
            if stamp(file).zip(stamp(named)).is_some_and(|(it, copy)| is_same(it, copy)) {
                continue;
            }
            leave_copy(file, named)?;
        }
        Ok(())
    }

    /// Each file that rustc leaves, and the one that Cargo names.
    fn pairs(&self) -> impl Iterator<Item = (&Path, &Path)> {
        self.files.iter().map(PathBuf::as_path).zip(self.names())
    }

    /// What Cargo knows about it.
    fn notes(&self) -> PathBuf {
        self.home.join(NOTES)
    }
}

/// When rustc started to make what is in a home, by the clock that dates the files.
pub(super) fn started(home: &Path) -> Option<(i64, i64)> {
    let files = fs::read_dir(home.join(NOTES)).ok()?.flatten().map(|it| it.path());
    let files = files.filter(|it| it.extension().is_some_and(|it| it == "timestamp"));
    // There are two if one Cargo has been here after another, and only the last one has made what there is.
    files.filter_map(|it| stamp(&it)).map(time).max()
}

/// Puts a copy of a file in the place of what there is, as Cargo does.
fn leave_copy(file: &Path, named: &Path) -> io::Result<()> {
    _ = fs::remove_file(named);
    // Cargo does not give two names to a program on a Mac, where the system has killed some of those.
    if cfg!(target_os = "macos") || fs::hard_link(file, named).is_err() {
        fs::copy(file, named)?;
    }
    Ok(())
}

/// Puts each part after those that it is made with, and tells it which ones they are. With each one comes where it
/// finds its libraries, if anybody knows.
pub(super) fn in_order(parts: Vec<(Part, Option<Vec<PathBuf>>)>) -> Vec<Part> {
    let mut parts: Vec<_> = depths(&below(&parts)).into_iter().zip(parts).collect();
    parts.sort_by_key(|it| it.0);
    let parts: Vec<_> = parts.into_iter().map(|it| it.1).collect();
    let below = below(&parts);
    parts.into_iter().zip(below).map(|((part, _), below)| Part { below, ..part }).collect()
}

/// Which others each one is made with.
fn below(parts: &[(Part, Option<Vec<PathBuf>>)]) -> Vec<Option<Vec<usize>>> {
    let homes: HashMap<_, _> = parts.iter().enumerate().map(|(at, it)| (it.0.home.join("out"), at)).collect();
    let below = |folders: &Vec<PathBuf>| folders.iter().filter_map(|it| homes.get(it).copied()).collect();
    parts.iter().map(|it| it.1.as_ref().map(below)).collect()
}

/// How far down each one goes.
fn depths(below: &[Option<Vec<usize>>]) -> Vec<usize> {
    let mut depths = vec![0; below.len()];
    // It ends much before, unless somebody has written that one is below itself.
    for _ in below {
        let depth = |below: &Option<Vec<usize>>| below.iter().flatten().map(|at| depths[*at] + 1).max().unwrap_or(0);
        let deeper: Vec<_> = below.iter().map(depth).collect();
        if deeper == depths {
            break;
        }
        depths = deeper;
    }
    depths
}

/// As Cargo calls something when it does not compile: `` `leaf` (lib test) ``.
pub(super) fn name(artifact: &Artifact) -> String {
    let target = &artifact.target;
    let kind = target.kind.first().map_or("", String::as_str);
    let test = if artifact.profile.test && !["test", "bench"].contains(&kind) { " test" } else { "" };
    let what = match kind {
        "bin" | "test" | "example" | "bench" => format!("{kind} \"{}\"", target.name),
        "custom-build" => "build script".into(),
        _ => "lib".into(),
    };
    format!("`{}` ({what}{test})", package(&artifact.package_id))
}

/// The name of the package in what Cargo calls it: `path+file:///work/leaf#0.1.0`, or `…/folder#leaf@0.1.0` if its
/// folder has another name.
pub(super) fn package(id: &str) -> &str {
    let (place, rest) = id.rsplit_once('#').unwrap_or((id, ""));
    rest.split_once('@').map_or_else(|| place.rsplit('/').next().unwrap_or(place), |it| it.0)
}

/// The package with its version: `leaf@0.1.0`.
pub(super) fn label(id: &str) -> String {
    format!("{}@{}", package(id), id.rsplit(['#', '@']).next().unwrap_or_default())
}

/// The variables that the sources of something ask for, given how all that Cargo named was when it had made it.
pub(super) fn variables(artifact: &Artifact, left: &Still) -> Option<Vec<String>> {
    Some(read(&home(artifact, left)?)?.variables)
}

/// What rustc read to make what is in a home.
fn read(home: &Path) -> Option<DepInfo> {
    let mut files = fs::read_dir(home.join("out")).ok()?.flatten().map(|it| it.path());
    let list = files.find(|it| it.extension().is_some_and(|it| it == "d"))?;
    DepInfo::read(&fs::read_to_string(list).ok()?)
}

/// Finds the home of something that Cargo has made.
fn home(artifact: &Artifact, left: &Still) -> Option<PathBuf> {
    let above = |it: &Path| {
        let home = it.parent().filter(|it| it.ends_with("out"))?.parent()?;
        home.parent()?.parent()?.ends_with("build").then(|| home.to_owned())
    };
    let package = package(&artifact.package_id);
    let of_copy = |copy: &Path, copied: Stamp| {
        // An example is one directory deeper.
        let homes = copy.ancestors().skip(1).take(2).map(|it| it.join("build").join(package)).find(|it| it.is_dir())?;
        let mut homes = fs::read_dir(homes).ok()?.flatten().map(|it| it.path());
        homes.find(|it| original(it, copy, copied).is_some())
    };
    let mut copies = left.iter().filter_map(|(path, stamp)| of_copy(path, stamp?));
    artifact.filenames.iter().find_map(|it| above(it)).or_else(|| copies.next())
}

/// The file in a home of which Cargo has left a copy where people find it.
fn original(home: &Path, copy: &Path, copied: Stamp) -> Option<PathBuf> {
    let name = copy.file_name()?.to_str()?;
    let mut files = [name.to_owned(), name.replace('-', "_")].map(|it| home.join("out").join(it)).into_iter();
    files.find(|it| stamp(it).is_some_and(|it| is_same(it, copied)))
}

/// Whether one can be a copy of the other: it has the same size and time.
fn is_same(one: Stamp, other: Stamp) -> bool {
    (one[0], time(one)) == (other[0], time(other))
}

/// The directory in which a path is known by its last part.
fn up<'a>(path: &'a Path, last: &Path) -> Option<&'a Path> {
    path.ancestors().nth(last.components().count()).filter(|it| it.join(last) == path)
}

/// For the tests of whoever has parts.
#[cfg(test)]
pub(super) mod testing {
    use std::thread;
    use std::time::Duration;

    use super::super::dep_info::testing::written;
    use super::*;

    /// Waits until the clock that dates the files has moved. On Linux it stands still for some milliseconds, and nobody
    /// knows whether rustc read something that is as new as its start.
    pub fn tick() {
        thread::sleep(Duration::from_millis(20));
    }

    /// The same one, made with these others.
    pub fn above(below: &[usize], part: Part) -> Part {
        Part { below: Some(below.into()), ..part }
    }

    /// A directory where something like Cargo builds.
    pub struct Place(tempfile::TempDir);

    impl Place {
        pub fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        pub fn path(&self, path: &str) -> PathBuf {
            self.0.path().canonicalize().unwrap().join(path)
        }

        pub fn write(&self, path: &str, text: &str) -> PathBuf {
            let path = self.path(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        /// Puts another file in the place of one. Elsewhere than on a Mac, whoever writes in the one that people find
        /// writes in the one that rustc has left.
        pub fn replace(&self, path: &str, text: &str) {
            fs::remove_file(self.path(path)).unwrap();
            self.write(path, text);
        }

        /// Writes down that rustc starts now, as Cargo does.
        pub fn start(&self, home: &str) {
            tick();
            self.write(&format!("{home}/{NOTES}/{STARTED}"), "");
        }

        /// Something that Cargo describes like this. Its package is `leaf`, in a directory with that name.
        pub fn artifact(&self, kind: &str, name: &str, is_test: bool, files: &[&str]) -> Artifact {
            let text = serde_json::json!({
                "package_id": format!("path+file://{}#0.1.0", self.path("leaf").display()),
                "manifest_path": self.path("leaf/Cargo.toml"),
                "target": { "name": name, "kind": [kind], "src_path": self.path("leaf/src/lib.rs") },
                "profile": { "test": is_test },
                "filenames": files.iter().map(|it| self.path(it)).collect::<Vec<_>>(),
                "executable": null,
                "fresh": false,
            });
            serde_json::from_value(text).unwrap()
        }

        /// A library with this home that Cargo has just made of `leaf/src/lib.rs`.
        pub fn library(&self, home: &str) -> Part {
            let files = ["rlib", "rmeta"].map(|it| format!("{home}/out/libleaf-1.{it}"));
            files.iter().for_each(|it| _ = self.write(it, it));
            self.write("leaf/src/lib.rs", "");
            self.write(&format!("{home}/out/leaf-1.d"), &written(home, &["leaf/src/lib.rs"]));
            self.start(home);
            let files = files.each_ref().map(String::as_str);
            let artifact = self.artifact("lib", "leaf", false, &files);
            Part::find(&artifact, &Still::built(artifact.filenames.clone())).unwrap()
        }

        /// A program with this home of which Cargo has left a copy with this name.
        pub fn program(&self, home: &str, kind: &str, original: &str, copy: &str) -> Part {
            let original = self.write(&format!("{home}/out/{original}"), home);
            self.start(home);
            fs::create_dir_all(self.path(copy).parent().unwrap()).unwrap();
            leave_copy(&original, &self.path(copy)).unwrap();
            let artifact = self.artifact(kind, "my-app", false, &[copy]);
            Part::find(&artifact, &Still::built(artifact.filenames.clone())).unwrap()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::testing::{Place, tick};
    use super::*;

    fn text(path: &Path) -> Option<String> {
        fs::read_to_string(path).ok()
    }

    #[test]
    fn it_is_found_by_the_copy_that_cargo_leaves() {
        let it = Place::new();
        let library = it.library("debug/build/leaf/1");
        assert_eq!(library.home, it.path("debug/build/leaf/1"));
        assert!(library.outputs().iter().eq(library.outputs_in(&library.outputs()).iter()), "nothing is a copy");
        for (home, kind, original, copy) in [
            ("debug/build/leaf/2", "bin", "my_app", "debug/my-app"),
            ("debug/build/leaf/3", "bin", "my-app", "debug/my-app"),
            ("debug/build/leaf/4", "example", "my_app", "debug/examples/my-app"),
        ] {
            let program = it.program(home, kind, original, copy);
            assert_eq!(program.home, it.path(home));
            let files: Vec<_> = program.outputs().iter().map(|it| it.0.to_owned()).collect();
            assert_eq!(files, [it.path(home).join("out").join(original)]);
            let left = Still::built([it.path(copy)]);
            assert_eq!(program.outputs_in(&left), program.outputs());
        }
        // Somebody has written another one, so nobody knows where this one is from.
        it.replace("debug/my-app", "what is this");
        let artifact = it.artifact("bin", "my-app", false, &["debug/my-app"]);
        assert!(Part::find(&artifact, &Still::built(artifact.filenames.clone())).is_none());
    }

    #[test]
    fn it_started_when_the_last_cargo_says() {
        let it = Place::new();
        let home = "debug/build/leaf/1";
        let part = it.library(home);
        let first = part.started();
        tick();
        it.write(&format!("{home}/{NOTES}/lib-leaf.timestamp"), "");
        let second = part.started();
        assert!(first.is_some() && second > first, "since 1.102 it has another name");
        it.start(home);
        assert!(part.started() > second, "and somebody can go back to an older one");
        fs::remove_file(it.path(home).join(NOTES).join(STARTED)).unwrap();
        assert_eq!(part.started(), second, "one is enough");
    }

    #[test]
    fn nobody_has_made_what_is_cleared() {
        let it = Place::new();
        let [library, program] =
            [it.library("debug/build/leaf/1"), it.program("debug/build/leaf/2", "bin", "my_app", "debug/my-app")];
        for part in [&library, &program] {
            it.write(part.notes().join("dep-leaf").strip_prefix(it.path("")).unwrap().to_str().unwrap(), "");
            let started = part.started();
            tick();
            part.clear().unwrap();
            let notes: Vec<_> = fs::read_dir(part.notes()).unwrap().map(|it| it.unwrap().file_name()).collect();
            assert_eq!(notes, [STARTED]);
            assert!(part.started() > started, "it starts now");
        }
        let is_there = |it: &Path| it.exists();
        assert_eq!(library.names().map(is_there).collect::<Vec<_>>(), [false, true], "only what others see");
        assert_eq!(program.pairs().map(|(file, copy)| (file.exists(), copy.exists())).next(), Some((false, true)));
        fs::remove_dir_all(program.notes()).unwrap();
        assert!(program.clear().is_err(), "this is not how Cargo leaves it");
    }

    #[test]
    fn a_copy_is_there_and_is_the_right_one() {
        let it = Place::new();
        let one = it.program("debug/build/leaf/1", "bin", "my_app", "debug/my-app");
        let other = it.program("debug/build/leaf/2", "bin", "my_app", "debug/my-app");
        let copy = it.path("debug/my-app");
        assert_eq!(text(&copy).unwrap(), "debug/build/leaf/2");
        one.leave_copies().unwrap();
        assert_eq!(text(&copy).unwrap(), "debug/build/leaf/1");
        assert_eq!(one.outputs_in(&Still::built([copy.clone()])), one.outputs(), "it has the time of the original");
        let same = stamp(&copy);
        one.leave_copies().unwrap();
        assert_eq!(stamp(&copy), same, "nobody has touched it");
        fs::remove_file(&copy).unwrap();
        other.leave_copies().unwrap();
        assert_eq!(text(&copy).unwrap(), "debug/build/leaf/2");
    }

    #[test]
    fn others_see_the_metadata_and_run_the_macros() {
        let it = Place::new();
        let library = it.library("debug/build/leaf/1");
        let face = library.face().unwrap();
        it.write("debug/build/leaf/1/out/libleaf-1.rlib", "other code");
        assert_eq!(library.face().unwrap(), face);
        it.write("debug/build/leaf/1/out/libleaf-1.rmeta", "something else to see");
        assert_ne!(library.face().unwrap(), face);
        fs::remove_file(it.path("debug/build/leaf/1/out/libleaf-1.rmeta")).unwrap();
        assert!(library.face().is_err());
        let macros = it.program("debug/build/leaf/2", "proc-macro", "my_app", "debug/my-app");
        let face = macros.face().unwrap();
        tick();
        it.replace("debug/build/leaf/2/out/my_app", "debug/build/leaf/2");
        assert_eq!(macros.face().unwrap(), face, "somebody has made the same again");
        it.write("debug/build/leaf/2/out/my_app", "other code");
        assert_ne!(macros.face().unwrap(), face);
        let is_linked = |kind: &str, is_test| {
            let artifact = it.artifact(kind, "leaf", is_test, &["debug/build/leaf/1/out/libleaf-1.rlib"]);
            Part::find(&artifact, &Still::default()).unwrap().is_linked()
        };
        for kind in ["bin", "test", "example", "bench", "proc-macro", "cdylib", "dylib", "staticlib", "custom-build"] {
            assert!(is_linked(kind, false), "{kind}");
        }
        assert!(is_linked("lib", true) && !is_linked("lib", false) && !is_linked("rlib", false));
    }

    #[test]
    fn nobody_reads_a_program_to_know_whether_it_is_another_one() {
        let (it, file) = (Place::new(), "debug/build/leaf/1/out/leaf-1");
        for (kind, is_test) in [("bin", false), ("custom-build", false), ("lib", true), ("proc-macro", true)] {
            it.write(file, "code");
            let program = Part::find(&it.artifact(kind, "leaf", is_test, &[file]), &Still::default()).unwrap();
            fs::set_permissions(it.path(file), fs::Permissions::from_mode(0o000)).unwrap();
            let face = program.face().unwrap();
            assert_eq!(program.face().unwrap(), face, "{kind}");
            it.replace(file, "longer code");
            assert_ne!(program.face().unwrap(), face, "{kind}");
            fs::remove_file(it.path(file)).unwrap();
            assert!(program.face().is_err(), "{kind}");
        }
    }

    #[test]
    fn each_one_comes_after_those_that_it_is_made_with() {
        let it = Place::new();
        let part = |number: usize| it.library(&format!("debug/build/leaf/{number}"));
        let with = |all: &[usize]| {
            let folder = |it: &Place, number: &usize| it.path(&format!("debug/build/leaf/{number}/out"));
            Some(all.iter().map(|number| folder(&it, number)).collect::<Vec<_>>())
        };
        let ordered = in_order(vec![(part(1), with(&[2, 3])), (part(2), with(&[3, 9])), (part(3), with(&[]))]);
        let homes: Vec<_> = ordered.iter().map(|it| it.home.file_name().unwrap().to_str().unwrap()).collect();
        let below: Vec<_> = ordered.iter().map(|it| it.below.clone().unwrap()).collect();
        assert_eq!((homes, below), (vec!["3", "2", "1"], vec![vec![], vec![0], vec![1, 0]]));

        let ordered = in_order(vec![(part(1), with(&[2])), (part(2), None)]);
        assert_eq!(ordered.iter().filter(|it| it.below.is_none()).count(), 1);
        // Nobody can make these, and we do not look for a way for ever.
        assert_eq!(in_order(vec![(part(1), with(&[2])), (part(2), with(&[1]))]).len(), 2);
    }

    #[test]
    fn it_is_called_as_cargo_calls_it() {
        let it = Place::new();
        for (kind, is_test, expected) in [
            ("lib", false, "`leaf` (lib)"),
            ("rlib", true, "`leaf` (lib test)"),
            ("bin", false, "`leaf` (bin \"tool\")"),
            ("bin", true, "`leaf` (bin \"tool\" test)"),
            ("test", true, "`leaf` (test \"tool\")"),
            ("custom-build", false, "`leaf` (build script)"),
        ] {
            assert_eq!(name(&it.artifact(kind, "tool", is_test, &[])), expected);
        }
        assert_eq!(package("path+file:///work/some-folder#leaf@0.1.0"), "leaf");
        assert_eq!(package("registry+https://github.com/rust-lang/crates.io-index#serde@1.0.1"), "serde");
    }
}
