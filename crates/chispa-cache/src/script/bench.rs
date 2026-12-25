//! A package, two worktrees that need it, and everything that a script of it could look at.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::thread::sleep;
use std::time::Duration;

use tempfile::TempDir;

use super::log::{Acts, Start};
use super::places::Places;
use super::real::Ran;
use crate::inputs::{Environment, Here};
use crate::linker;
use crate::notes::Notes;
use crate::secret::Secret;
use crate::stamp::Moment;

pub(super) struct Bench {
    dir: TempDir,
    secret: Secret,
}

impl Bench {
    /// The package has some C, and other scripts have left a header in each worktree.
    pub fn new() -> Self {
        // As the system says where a program runs: without links.
        let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let bench = Self { secret: Secret::new(dir.path().join("secret")), dir };
        for (file, text) in [("src/a.c", "#include \"a.h\"\n"), ("include/a.h", "int a;\n"), ("src/lib.rs", "")] {
            bench.write(&format!("{PACKAGE}/{file}"), text);
        }
        for worktree in ["one", "two"] {
            bench.write(&format!("{worktree}/target/debug/build/dep/0123456789abcdef/out/.keep"), "");
            bench.write(&format!("{worktree}/{OTHER}/include/b.h"), "int b;\n");
            fs::remove_file(bench.path(&format!("{worktree}/{OUT}/.keep"))).unwrap();
        }
        linker::testing::tools(&bench.path(TOOLS));
        sleep(Duration::from_millis(20));
        bench
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The same as a text.
    pub fn text(&self, name: &str) -> String {
        self.path(name).display().to_string()
    }

    pub fn write(&self, name: &str, text: &str) {
        fs::create_dir_all(self.path(name).parent().unwrap()).unwrap();
        fs::write(self.path(name), text).unwrap();
    }

    /// Something that can be started.
    pub fn program(&self, name: &str) {
        self.write(name, "");
        fs::set_permissions(self.path(name), Permissions::from_mode(0o755)).unwrap();
    }

    /// What a script in a worktree hears from whoever starts it, with some more. A Mac uses the tools that it has.
    pub fn environment(&self, worktree: &str, more: &[(&str, &str)]) -> Environment {
        let (out, home, tools) = (self.text(&format!("{worktree}/{OUT}")), self.text("cargo"), self.text(TOOLS));
        let usual =
            [("OUT_DIR", &*out), ("CARGO_HOME", &home), ("PATH", "/usr/bin:/bin"), ("RUSTC", "/rust/bin/rustc")];
        let machines = [("HOST", "aarch64-apple-darwin"), ("TARGET", "aarch64-apple-darwin")];
        let tools = [("DEVELOPER_DIR", &*tools)];
        let tools = tools.iter().filter(|_| !cfg!(target_os = "macos"));
        let all = usual.iter().chain(&machines).chain(tools).chain(more);
        all.map(|(name, value)| (name.to_string(), value.to_string())).collect()
    }

    pub fn places(&self, worktree: &str, environment: &Environment) -> Places {
        let program = self.path(&format!("{worktree}/target/debug/build/dep/fedcba9876543210/out/real-build-script"));
        Places::new(&self.path(PACKAGE), &program, environment).unwrap()
    }

    /// Does something where a script runs.
    pub fn at<T>(&self, worktree: &str, more: &[(&str, &str)], then: impl FnOnce(&Places, &Here) -> T) -> T {
        let environment = &self.environment(worktree, more);
        let places = self.places(worktree, environment);
        then(&places, &Here::new(&places.roots, environment, &self.secret, Notes::default()))
    }
}

/// Where the package is.
pub(super) const PACKAGE: &str = "cargo/registry/src/index/dep-1.0.0";
/// Something that looks like the tools of Apple, for the machines that do not have them.
const TOOLS: &str = "apple";
/// Where the script writes, from its worktree.
pub(super) const OUT: &str = "target/debug/build/dep/0123456789abcdef/out";
/// Where another script has written.
pub(super) const OTHER: &str = "target/debug/build/other/0123456789abcdef/out";

/// A script that has just ended well, after doing this.
pub(super) fn ran(acts: Acts) -> Ran {
    let (stdout, stderr) = (Vec::new(), Vec::new());
    let (status, started, took) = (ExitStatus::default(), Moment::now(), Duration::from_millis(100));
    let (included, library) = (String::new(), PathBuf::new());
    Ran { status, cost: 100, took, stdout, stderr, started, acts: Ok(acts), included, tools: None, library }
}

/// A program of the system that a script starts with some words. There is nothing odd in what it compiles.
pub(super) fn start(program: &str, words: &str) -> Start {
    let found = Path::new("/usr/bin").join(program);
    let words: Vec<_> = words.split_whitespace().map(str::to_owned).collect();
    Start {
        program: program.into(),
        found: found.exists().then(|| found.display().to_string()),
        plain: words.iter().filter(|it| it.ends_with(".c")).cloned().collect(),
        words,
        ..Start::default()
    }
}
