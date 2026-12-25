//! Compiles small programs with tests, as Cargo does, and says which of their tests an edit changes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_reach::{Group, Part, content, groups};
use tempfile::TempDir;

/// A folder where the same program is compiled again and again.
pub struct Desk {
    folder: TempDir,
    /// What rustc gets besides.
    flags: Vec<String>,
}

impl Desk {
    pub fn new(flags: &[&str]) -> Self {
        let flags = flags.iter().map(|it| (*it).to_owned()).collect();
        Self { folder: tempfile::tempdir().unwrap(), flags }
    }

    /// One that compiles as Cargo does for whoever works on a program.
    pub fn incremental() -> Self {
        let mut desk = Self::new(&["-Cdebuginfo=2"]);
        desk.flags.push(format!("-Cincremental={}", desk.folder.path().join("incremental").display()));
        desk
    }

    /// The groups of the tests of a program.
    pub fn groups(&self, source: &str) -> Result<Vec<Group>, String> {
        self.groups_by(source, content)
    }

    /// The same, for whoever gets what is in the files in this way.
    pub fn groups_by(&self, source: &str, read: fn(&Path) -> io::Result<Vec<u8>>) -> Result<Vec<Group>, String> {
        let objects = self.compile(source);
        let paths: Vec<_> = objects.into_iter().chain(library()).chain(self.counter()).collect();
        let files: Vec<_> = paths.iter().map(|it| read(it).unwrap()).collect();
        let parts: Vec<_> = paths.iter().zip(&files).map(|(path, bytes)| Part { path, bytes }).collect();
        groups(&parts)
    }

    /// The library that rustc only links if somebody measures which code runs.
    fn counter(&self) -> Option<PathBuf> {
        let is_measured = self.flags.iter().any(|it| it == "-Cinstrument-coverage");
        all_of_library().into_iter().find(|it| is_measured && is_counter(it))
    }

    /// Its object files. The linker does nothing, and rustc leaves them there.
    fn compile(&self, source: &str) -> Vec<PathBuf> {
        let out = self.folder.path().join("out");
        _ = fs::remove_dir_all(&out);
        fs::create_dir_all(&out).unwrap();
        fs::write(self.folder.path().join("it.rs"), source).unwrap();
        let mut rustc = rustc();
        rustc.current_dir(self.folder.path()).args([
            "--test",
            "--edition=2021",
            "-Awarnings",
            "it.rs",
            "--out-dir=out",
        ]);
        let said = rustc.args(["-Clinker=true", "-Csave-temps"]).args(&self.flags).output().unwrap();
        assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stderr));
        let mut objects = files(&out, ".o");
        objects.sort();
        objects
    }

    /// The tests of a program that have to run, although all those of the one before had passed.
    pub fn changed(&self, before: &[Group], source: &str) -> String {
        let passed: BTreeSet<_> = before.iter().map(|it| it.key).collect();
        let changed = self.groups(source).unwrap().into_iter().filter(|it| !passed.contains(&it.key));
        let mut names: Vec<_> = changed.flat_map(|it| it.tests).collect();
        names.sort();
        names.join(" ")
    }
}

/// Only the first test of a program that panics says this, whichever it is.
const HINT: &str = "note: run with `RUST_BACKTRACE=1`";

/// What each test of a program says on this machine. Nothing if it does not compile, or if it does not get to the end.
pub fn said(source: &str) -> Option<BTreeMap<String, String>> {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("it.rs"), source).unwrap();
    let mut rustc = Command::new("rustc");
    rustc.current_dir(folder.path()).args(["--test", "--edition=2021", "-Awarnings", "it.rs", "-o", "it"]);
    rustc.output().unwrap().status.success().then_some(())?;
    let program = Command::new(folder.path().join("it")).args(["--test-threads=1", "--show-output"]).output().unwrap();
    program.status.code()?;
    let text = String::from_utf8_lossy(&program.stdout);
    let results = text.lines().filter_map(|it| it.strip_prefix("test ")?.split_once(" ... "));
    let mut said: BTreeMap<_, _> =
        results.map(|(name, it)| (name.trim_end_matches(" - should panic").to_owned(), format!("{it}\n"))).collect();
    let mut name = None;
    for line in text.lines().filter(|it| !it.starts_with(HINT)) {
        if let Some(it) = line.strip_prefix("---- ") {
            name = it.strip_suffix(" stdout ----");
        } else if ["successes:", "failures:"].contains(&line) || line.starts_with("test result") {
            name = None;
        } else if let Some(it) = name.and_then(|it| said.get_mut(it)) {
            // `thread 'a' (4711) panicked at it.rs:7:9:`, and that number is another one each time.
            let number = line.find("' (").zip(line.find(") panicked at "));
            it.push_str(&number.map_or(line.into(), |(from, to)| [&line[..=from], &line[to + 1..]].concat()));
            it.push('\n');
        }
    }
    // After the last one there is one more line with nothing in it.
    said.values_mut().for_each(|it| it.truncate(it.trim_end().len()));
    Some(said)
}

/// The machine to compile for, if it is not this one. Nothing is linked here and nothing runs, so Linux can say what
/// becomes of the files of a Mac.
fn target() -> Option<String> {
    std::env::var("CHISPA_REACH_TARGET").ok()
}

pub fn is_for_mac() -> bool {
    target().map_or(cfg!(target_os = "macos"), |it| it.contains("apple"))
}

fn rustc() -> Command {
    let mut rustc = Command::new("rustc");
    rustc.args(target().iter().flat_map(|it| ["--target", it]));
    if is_for_mac() {
        // As Cargo does. If not, rustc looks for a tool that only a Mac has.
        rustc.arg("-Csplit-debuginfo=unpacked");
    }
    rustc
}

/// The files of the standard library that a program with tests is linked with.
pub fn library() -> Vec<PathBuf> {
    all_of_library().into_iter().filter(|it| !is_counter(it)).collect()
}

fn is_counter(library: &Path) -> bool {
    library.file_name().is_some_and(|it| it.to_string_lossy().starts_with("libprofiler_builtins-"))
}

fn all_of_library() -> Vec<PathBuf> {
    let said = rustc().args(["--print", "target-libdir"]).output().unwrap();
    let mut files = files(Path::new(String::from_utf8(said.stdout).unwrap().trim()), ".rlib");
    files.sort();
    files
}

fn files(folder: &Path, end: &str) -> Vec<PathBuf> {
    let all = fs::read_dir(folder).unwrap().map(|it| it.unwrap().path());
    all.filter(|it| it.to_string_lossy().ends_with(end)).collect()
}
