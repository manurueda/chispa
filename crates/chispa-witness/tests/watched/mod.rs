//! Programs that do one thing, to see what the witness says about them. Each test starts itself again, and there it
//! does what we want to look at.

#![allow(dead_code)]

use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::ffi::CString;
use std::fs::{self, File};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus, Stdio};
use std::{env, thread};

use chispa_witness::{Blind, Seen, Witness, read};
use tempfile::TempDir;

/// What a program does. It gets a folder for itself, with a few files in it.
pub type Step = fn(&Path);

/// Says to a program that it is one of those that we look at: which step of the test it has to do, and in which
/// folder.
const STEP: &str = "CHISPA_STEP";
const FOLDER: &str = "CHISPA_FOLDER";
/// The step of a program that does nothing.
const IDLE: usize = usize::MAX;

/// A program with all that it needs, before and after it runs.
pub struct Trial {
    place: TempDir,
    pub program: Command,
    witness: Witness,
}

impl Trial {
    /// The first step is the program. The others are for the programs that it starts, see [`step`].
    pub fn new(steps: &[Step]) -> Self {
        do_the_step_of_this_program(steps);
        are_the_first(steps);
        Self::with(step(0))
    }

    /// A program of a test that does no step at all.
    pub fn idle() -> Self {
        do_the_step_of_this_program(&[]);
        Self::with(step(IDLE))
    }

    fn with(mut program: Command) -> Self {
        let place = tempfile::tempdir().expect("there is room for a temporary directory");
        let folder = place.path().join("folder");
        fill(&folder);
        program.env(FOLDER, folder);
        Self { place, program, witness: witness(Path::new(env!("CARGO_TARGET_TMPDIR"))) }
    }

    /// Has a library of its own, which nobody else needs.
    pub fn use_library_in(&mut self, folder: &Path) {
        fs::create_dir(folder).expect("there is room for a folder");
        self.witness = witness(folder);
    }

    /// The folder of the programs.
    pub fn folder(&self) -> PathBuf {
        self.place.path().canonicalize().expect("it is there until we go").join("folder")
    }

    pub fn log(&self) -> PathBuf {
        self.place.path().join("log")
    }

    pub fn enter(&mut self) {
        let log = self.log();
        self.witness.enter(&mut self.program, &log).expect("there is room for a log");
    }

    /// Watches the program until it ends.
    pub fn run(&mut self) -> ExitStatus {
        self.enter();
        self.run_without_us()
    }

    /// What the program says goes to a file, because a pipe could end up open in a program of another test, and then
    /// we would wait for that one too.
    pub fn run_without_us(&mut self) -> ExitStatus {
        let said = File::create(self.place.path().join("said")).expect("there is room for what it says");
        let too = said.try_clone().expect("we can open a few files");
        self.program.stdin(Stdio::null()).stdout(said).stderr(too).status().expect("a program can start itself")
    }

    /// What the program said the last time.
    pub fn said(&self) -> String {
        fs::read_to_string(self.place.path().join("said")).unwrap_or_default()
    }

    /// The same as `run`, for programs that do what they should.
    pub fn run_well(&mut self) -> &mut Self {
        let status = self.run();
        assert!(status.success(), "{status}: {}", self.said());
        self
    }

    /// Leaves only what is inside the folder of the programs, with paths that start there.
    pub fn relative(&self, seen: Seen) -> Seen {
        let folder = self.folder();
        let below = |paths: BTreeSet<PathBuf>| {
            paths.iter().filter_map(|it| it.strip_prefix(&folder).ok()).map(Path::to_path_buf).collect()
        };
        Seen {
            files: below(seen.files),
            folders: below(seen.folders),
            dated: below(seen.dated),
            present: below(seen.present),
            links: below(seen.links),
            absent: below(seen.absent),
            written: below(seen.written),
            ..Seen::default()
        }
    }

    pub fn read(&self) -> Result<Seen, Blind> {
        read(&self.log(), &[], &|_| None)
    }
}

fn witness(library: &Path) -> Witness {
    Witness::new(library).expect("we can look into programs here")
}

/// Another program for one of the steps of this test.
pub fn step(number: usize) -> Command {
    let name = if env::var_os(STEP).is_some() { env::args().nth(1) } else { thread::current().name().map(Into::into) };
    let name = name.expect("each test has a thread with its name, and starts itself with it");
    let mut program = Command::new(env::current_exe().expect("this program is somewhere"));
    program.args([&name, "--exact", "--nocapture"]).env(STEP, number.to_string());
    program
}

fn do_the_step_of_this_program(steps: &[Step]) {
    if let (Some(step), Some(folder)) = (env::var_os(STEP), env::var_os(FOLDER)) {
        let step: usize = step.to_str().and_then(|it| it.parse().ok()).expect("we wrote a number");
        if step != IDLE {
            steps[step](Path::new(&folder));
        }
        process::exit(0);
    }
}

/// Programs do the first list of steps that they find in their test, so a test with two would try the first one twice.
fn are_the_first(steps: &[Step]) {
    thread_local! {
        static FIRST: OnceCell<Vec<usize>> = const { OnceCell::new() };
    }
    let steps: Vec<_> = steps.iter().map(|it| *it as usize).collect();
    let is_the_same = FIRST.with(|first| *first.get_or_init(|| steps.clone()) == steps);
    assert!(is_the_same, "a test can only have one list of steps");
}

/// What there is in the folder of every program.
pub fn fill(folder: &Path) {
    let make = || {
        fs::create_dir_all(folder.join("many"))?;
        fs::create_dir(folder.join("empty"))?;
        for file in ["file", "other", "many/one", "many/two"] {
            fs::write(folder.join(file), file)?;
        }
        symlink("file", folder.join("link"))
    };
    make().expect("there is room for a few files");
    make_pipe(&folder.join("pipe"));
}

/// Makes a pipe that has a name.
pub fn make_pipe(path: &Path) {
    let path = CString::new(path.as_os_str().as_bytes()).expect("paths have no zeros");
    // SAFETY: it is a text of C.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
}

/// Compiles a program or a library in C.
pub fn compile(source: &str, result: &Path, words: &[&str]) {
    let file = result.with_extension("c");
    fs::write(&file, source).expect("there is room for a few lines");
    does_well(Command::new("/usr/bin/cc").args(words).arg("-o").arg(result).arg(file));
}

/// Signs a program again, so that it does not take the libraries of others. The option says in which way.
pub fn protect(program: &Path, option: &str) {
    does_well(Command::new("/usr/bin/codesign").args(["--sign", "-", "--force", "--options", option]).arg(program));
}

fn does_well(tool: &mut Command) {
    let output = tool.output().expect("whoever compiles Rust on a Mac has its tools");
    assert!(output.status.success(), "{tool:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// All that some programs looked at.
pub fn seen(steps: &[Step]) -> Seen {
    Trial::new(steps).run_well().read().expect("there is nothing here that we cannot see")
}

/// What some programs looked at inside their folder, with paths that start there. Nothing else is in the answer.
pub fn inside(steps: &[Step]) -> Seen {
    let mut trial = Trial::new(steps);
    let seen = trial.run_well().read().expect("there is nothing here that we cannot see");
    trial.relative(seen)
}

/// Why nobody can know what some programs looked at.
pub fn blind(steps: &[Step]) -> Blind {
    Trial::new(steps).run_well().read().expect_err("somebody did something that we cannot follow")
}

/// For the lists of [`Seen`].
pub fn set<T: From<&'static str> + Ord>(names: impl IntoIterator<Item = &'static str>) -> BTreeSet<T> {
    names.into_iter().map(T::from).collect()
}
