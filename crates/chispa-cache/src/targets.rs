//! Where Cargo builds, and for whom.
//!
//! A target directory is by far the largest thing that a worktree has, and often it is not even inside. Cargo does not
//! know which ones there are and never takes one away, also when the worktree is long gone. We see all of them go by.
//! So there is a note about each one next to the verdicts, and `chispa clean` goes by those. A note only says where to
//! look. Since when nobody builds there, the directory itself says.
//!
//! Nobody may wait for this. Only what is compiled in the workspace itself says for whom a build is, also what nobody
//! can share. There it looks at the date of one file, which is written again when it is an hour old.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, DirBuilder};
use std::io::{self, ErrorKind};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chispa_permits::Priority;
use chispa_process::files::{disk, if_there, write_whole};
use serde::{Deserialize, Serialize};

use crate::inputs::Environment;
use crate::leftovers::{self, HOUR, is_recent, sweep_unfinished};
use crate::place;
use crate::queue::value;
use crate::roots::{profile, repository};
use crate::shared::Shared;

/// The folder next to the verdicts where the notes are.
const NOTES: &str = "targets";

/// A target directory, and a worktree that builds there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// Where Cargo has all the profiles.
    pub directory: Place,
    /// The worktree, or the workspace if it is in none. Nothing if Cargo has only said that this is the place: then
    /// nobody knows who builds there.
    pub worktree: Option<Place>,
}

/// Where something is, without links on the way, and the top of the disk where that is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// Where it is.
    pub path: PathBuf,
    disk: PathBuf,
}

/// What somebody wrote down about a target directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Which one, and for whom.
    pub target: Target,
    /// When that was. If we have seen others build there for the same worktree since then, it was in the next hour.
    pub at: SystemTime,
    file: PathBuf,
}

impl Place {
    fn of(path: &Path) -> io::Result<Self> {
        let path = path.canonicalize()?;
        Ok(Self { disk: disk(&path).into(), path })
    }

    /// Whether nothing is there any more. If its disk is away, nobody knows.
    pub fn is_gone(&self) -> bool {
        let is_missing = matches!(fs::symlink_metadata(&self.path), Err(error) if error.kind() == ErrorKind::NotFound);
        is_missing && self.disk.is_dir() && disk(&self.disk) == self.disk
    }
}

impl Note {
    fn read(file: PathBuf) -> Option<Self> {
        let target = understand(&fs::read(&file).ok()?)?;
        let at = fs::metadata(&file).ok()?.modified().ok()?;
        Some(Self { target, at, file })
    }

    /// Takes it away. If somebody builds there again, there will be another one.
    pub fn forget(&self) -> io::Result<()> {
        if_there(fs::remove_file(&self.file)).map(drop)
    }
}

/// Writes down where a compile leaves things, and for whom, unless somebody has just done it. It is also the moment to
/// see whether [somebody has to clean up](leftovers::send_for).
pub(crate) fn see(args: &[String], here: &Path, environment: &Environment, priority: Priority) -> io::Result<()> {
    let state = place::state(|name| environment.get(name).map(OsString::from));
    let Some((directory, state)) = directory(args).zip(state) else { return Ok(()) };
    if is_recent(&file(&state, directory, Some(here)), HOUR) {
        return Ok(());
    }
    // A build script compiles something too, to see what the compiler can do. The folder of its package never goes, and
    // then neither would what somebody has built for a worktree. The same if it does that where it writes.
    if Shared::new(environment).has_package(here) || here.starts_with(directory) {
        return Ok(());
    }
    leftovers::send_for(&state, priority)?;
    remember(&state, directory, Some(here))
}

/// The target directory of what is compiled in the workspace itself. Everything else is compiled in the folder of its
/// package, and that is the same whoever builds.
fn directory(args: &[String]) -> Option<&Path> {
    let is_member = args.iter().any(|it| it.ends_with(".rs") && Path::new(it).is_relative());
    let profile = profile(Path::new(value(args, "--out-dir")?)).filter(|_| is_member)?;
    // What is for another machine is in a folder with its name.
    profile.ancestors().nth(if value(args, "--target").is_some() { 2 } else { 1 })
}

/// Writes down that Cargo builds in a directory, and that somebody has seen it do that for whoever is `here`.
pub fn remember(state: &Path, directory: &Path, here: Option<&Path>) -> io::Result<()> {
    let worktree = here.map(|it| Place::of(repository(it).unwrap_or(it))).transpose()?;
    let target = Target { directory: Place::of(directory)?, worktree };
    // If somebody has taken away all that is ours, this does not bring it back.
    match DirBuilder::new().mode(0o700).create(state.join(NOTES)) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    write_whole(&file(state, directory, here), text(&target)?.as_bytes())
}

/// All that somebody has written down. Whatever we do not understand is damaged, or a newer version wrote it.
pub fn notes(state: &Path) -> io::Result<Vec<Note>> {
    let entries = if_there(fs::read_dir(state.join(NOTES)))?.into_iter().flatten().flatten();
    Ok(entries.filter_map(|it| Note::read(it.path())).collect())
}

/// Forgets the directories that are gone. If many worktrees share one, the last that has built there is enough to know
/// until when that was, so those that are gone do not pile up.
pub fn clean_up(state: &Path) -> io::Result<()> {
    let mut notes = notes(state)?;
    notes.sort_by_key(|it| Reverse(it.at));
    let mut found = BTreeSet::new();
    let over = notes.iter().filter(|it| {
        let Target { directory, worktree } = &it.target;
        let is_over = |it: &Place| !found.insert(&directory.path) && it.is_gone();
        directory.is_gone() || worktree.as_ref().is_some_and(is_over)
    });
    let forgotten: Vec<_> = over.map(Note::forget).collect();
    forgotten.into_iter().collect::<io::Result<()>>()?;
    sweep_unfinished(&state.join(NOTES))
}

/// The note for whoever is `here`. It has to be found without looking at anything.
fn file(state: &Path, directory: &Path, here: Option<&Path>) -> PathBuf {
    let about = format!("{:?}", (directory, here));
    state.join(NOTES).join(&blake3::hash(about.as_bytes()).to_hex()[..32])
}

/// What a note says, after a digest of that. With a letter less, a worktree would seem to be gone.
fn text(target: &Target) -> io::Result<String> {
    let text = serde_json::to_string(target)?;
    Ok(format!("{} {text}", blake3::hash(text.as_bytes())))
}

fn understand(note: &[u8]) -> Option<Target> {
    let (digest, text) = std::str::from_utf8(note).ok()?.split_once(' ')?;
    let is_whole = digest == blake3::hash(text.as_bytes()).to_string();
    serde_json::from_str(text).ok().filter(|_| is_whole)
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::os::unix::fs::{MetadataExt, symlink};
    use std::time::Duration;

    use chispa_vandal::read_damaged;
    use tempfile::TempDir;

    use super::*;

    /// Two worktrees, a target directory that Cargo has made, and where we write things down.
    struct Desk {
        dir: TempDir,
        environment: Environment,
    }

    impl Desk {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let place = |it: &str| dir.path().join(it).to_str().unwrap().to_owned();
            let homes = [("CHISPA_HOME", "home"), ("CARGO_HOME", "cargo")];
            let desk = Self { environment: homes.map(|(name, it)| (name.to_owned(), place(it))).into(), dir };
            for folder in ["one/.git", "one/inner", "two/.git", "target/debug/deps", "cargo/registry/src/leaf"] {
                fs::create_dir_all(desk.path(folder)).unwrap();
            }
            desk
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().canonicalize().unwrap().join(name)
        }

        fn state(&self) -> PathBuf {
            self.path("home/state")
        }

        /// As if rustc ran `here` with these words, and Cargo wanted the result in this directory.
        fn compile(&self, here: &str, words: &str, out_dir: &str) {
            let mut args: Vec<_> = words.split_whitespace().map(str::to_owned).collect();
            args.extend(["--out-dir".into(), self.path(out_dir).display().to_string()]);
            see(&args, &self.path(here), &self.environment, Priority::Answer).unwrap();
        }

        fn notes(&self) -> Vec<Note> {
            notes(&self.state()).unwrap()
        }

        /// The target directories and the worktrees, by their names here and in order.
        fn found(&self) -> Vec<String> {
            let name = |it: &Place| it.path.strip_prefix(self.path("")).unwrap().display().to_string();
            let worktree = |it: &Target| it.worktree.as_ref().map_or("somebody".into(), name);
            let found = |it: &Note| format!("{} for {}", name(&it.target.directory), worktree(&it.target));
            let mut found: Vec<_> = self.notes().iter().map(found).collect();
            found.sort_unstable();
            found
        }
    }

    fn set_back(file: &Path, ago: Duration) {
        File::open(file).unwrap().set_modified(SystemTime::now() - ago).unwrap();
    }

    #[test]
    fn a_compile_in_the_workspace_says_where_it_builds_and_for_whom() {
        let desk = Desk::new();
        desk.compile("one/inner", "src/lib.rs", "target/debug/deps");
        desk.compile(
            "two",
            "--crate-name leaf leaf/src/lib.rs --target thumbv7em-none-eabi",
            "target/thumbv7em-none-eabi/release/build/leaf/2bc67de9803cd479/out",
        );
        assert_eq!(desk.found(), ["target for one", "target for two"]);
        let note = desk.notes().remove(0).file;
        for (path, mode) in [(desk.state(), 0o700), (desk.state().join(NOTES), 0o700), (note, 0o600)] {
            assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, mode, "{}", path.display());
        }
    }

    #[test]
    fn what_is_compiled_in_the_folder_of_a_package_says_nothing() {
        let desk = Desk::new();
        desk.compile("cargo/registry/src/leaf", "/registry/leaf/src/lib.rs", "target/debug/deps");
        // To find out what the compiler can do.
        let out = "target/debug/build/leaf-6e94a2ccab7367b4/out";
        fs::create_dir_all(desk.path(out)).unwrap();
        ["cargo/registry/src/leaf", out].iter().for_each(|it| desk.compile(it, "probe.rs", out));
        desk.compile("one", "leaf/src/lib.rs", "elsewhere");
        desk.compile("one", "-", "target/debug/deps");
        // A package that is somewhere else, and not of the workspace.
        desk.compile("two", "/elsewhere/leaf/src/lib.rs", "target/debug/deps");
        assert!(!desk.state().exists());
    }

    #[test]
    fn it_is_written_again_once_an_hour() {
        let desk = Desk::new();
        let compile = || desk.compile("one", "src/lib.rs", "target/debug/deps");
        let number = || fs::metadata(&desk.notes()[0].file).unwrap().ino();
        compile();
        let first = File::open(&desk.notes()[0].file).unwrap();
        compile();
        assert_eq!(number(), first.metadata().unwrap().ino());
        set_back(&desk.notes()[0].file, HOUR);
        compile();
        assert_ne!(number(), first.metadata().unwrap().ino());
        assert!(desk.notes()[0].at.elapsed().unwrap() < HOUR / 2);
        assert_eq!(desk.found().len(), 1);
    }

    #[test]
    fn it_says_where_a_link_leads() {
        let desk = Desk::new();
        symlink(desk.path("target"), desk.path("one/target")).unwrap();
        desk.compile("one", "src/lib.rs", "one/target/debug/deps");
        assert_eq!(desk.found(), ["target for one"]);
    }

    #[test]
    fn nothing_comes_back_after_somebody_took_it_away() {
        let desk = Desk::new();
        assert!(remember(&desk.state(), &desk.path("target"), Some(&desk.path("one"))).is_err());
        assert!(!desk.path("home").exists());
    }

    #[test]
    fn where_cargo_would_build_is_apart_from_who_has_built_there() {
        let desk = Desk::new();
        desk.compile("one", "src/lib.rs", "target/debug/deps");
        for _ in 0..2 {
            remember(&desk.state(), &desk.path("target"), None).unwrap();
        }
        assert_eq!(desk.found(), ["target for one", "target for somebody"]);
        // It is newer, and it does not say until when somebody has built there.
        desk.notes().iter().filter(|it| it.target.worktree.is_some()).for_each(|it| set_back(&it.file, HOUR));
        fs::remove_dir_all(desk.path("one")).unwrap();
        clean_up(&desk.state()).unwrap();
        assert_eq!(desk.found(), ["target for one", "target for somebody"]);
    }

    #[test]
    fn what_is_on_a_disk_that_is_away_is_not_gone() {
        let desk = Desk::new();
        let place = Place::of(&desk.path("one")).unwrap();
        assert!(!place.is_gone());
        fs::remove_dir_all(desk.path("one")).unwrap();
        assert!(place.is_gone());
        // Where another disk was, there is an empty folder now, or none.
        let was_on = |disk: &str| Place { disk: desk.path(disk), ..place.clone() };
        assert!(!was_on("two").is_gone() && !was_on("none").is_gone());
    }

    #[test]
    fn a_note_goes_with_its_directory() {
        let desk = Desk::new();
        fs::create_dir_all(desk.path("two/target/debug/deps")).unwrap();
        desk.compile("one", "src/lib.rs", "target/debug/deps");
        desk.compile("two", "src/lib.rs", "two/target/debug/deps");
        clean_up(&desk.state()).unwrap();
        assert_eq!(desk.notes().len(), 2);
        fs::remove_dir_all(desk.path("two/target")).unwrap();
        clean_up(&desk.state()).unwrap();
        assert_eq!(desk.found(), ["target for one"]);
        clean_up(&desk.path("none")).unwrap();
    }

    /// Whoever has one directory for everything may have a new worktree every hour.
    #[test]
    fn those_of_worktrees_that_are_gone_do_not_pile_up() {
        let desk = Desk::new();
        for (name, hours) in [("four", 4), ("one", 1), ("three", 3), ("two", 2)] {
            fs::create_dir_all(desk.path(name).join(".git")).unwrap();
            desk.compile(name, "src/lib.rs", "target/debug/deps");
            let note = file(&desk.state(), &desk.path("target"), Some(&desk.path(name)));
            set_back(&note, HOUR * hours);
        }
        let left = || {
            clean_up(&desk.state()).unwrap();
            desk.found()
        };
        ["one", "three"].iter().for_each(|it| fs::remove_dir_all(desk.path(it)).unwrap());
        assert_eq!(left(), ["target for four", "target for one", "target for two"]);
        ["two", "four"].iter().for_each(|it| fs::remove_dir_all(desk.path(it)).unwrap());
        assert_eq!(left(), ["target for one"], "without any, nobody would know where it is");
    }

    #[test]
    fn a_damaged_note_says_nothing() {
        let place = |path: &str| Place { path: path.into(), disk: "/".into() };
        let target = Target { directory: place("/targets/one"), worktree: Some(place("/work/one")) };
        let sample = text(&target).unwrap();
        assert_eq!(understand(sample.as_bytes()), Some(target.clone()));
        read_damaged(&[sample], move |it| assert!(understand(it).is_none_or(|it| it == target)));
    }
}
