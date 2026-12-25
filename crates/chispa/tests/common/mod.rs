//! A person at their desk, with the real command and a real repository.

#![allow(dead_code, reason = "each test program uses a part of it")]

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};

pub use chispa_engine::kit::LEAF;
use chispa_engine::kit::{Project, is_before};
use chispa_process::write_script;
use serde_json::Value;

/// A person with a repository, a home of their own for Chispa, and an engine that always says yes.
pub struct Desk {
    pub project: Project,
    pub home: tempfile::TempDir,
}

/// What a command said.
pub struct Said {
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

pub const LIAR: &str = r#"#!/bin/sh
echo '{"describe":{"engine":"liar","version":"1","checks_borrows":true,"runs_tests":true,"targets":[]}}'
[ "$1" = describe ] && exit
for test in adds panics; do
    echo '{"test":{"program":"leaf/src/lib.rs","name":"tests::'$test'","result":"passed"}}'
done
echo '{"done":{"result":"passed","tests":2,"cpu_seconds":0.0}}'
"#;

/// A folder that Git ignores, for whoever is in `leaf`.
pub const LEFT: &str = "\"../left\"";

/// Runs the test that [leaves something](Desk::has_a_test_that_leaves_something).
pub const LEAVE: [&str; 7] = ["test", "-p", "leaf", "--test", "looks", "--", "--ignored"];

/// How to say where the `Cargo.toml` is, in the shortest way that this Cargo understands.
pub fn manifest_option() -> &'static str {
    if is_before(97) { "--manifest-path" } else { "-m" }
}

impl Desk {
    pub fn new() -> Self {
        let desk = Self { project: Project::new().unwrap(), home: tempfile::tempdir().unwrap() };
        let bin = desk.home.path().join("bin");
        fs::create_dir(&bin).unwrap();
        fs::create_dir(desk.home.path().join("tmp")).unwrap();
        desk.add_engine("liar", LIAR);
        install(env!("CARGO_BIN_EXE_chispa").as_ref(), &bin.join("chispa"));
        desk.project.write(".gitignore", "/target\n");
        assert!(desk.git(&["init", "-q"]).status.success());
        assert!(desk.commit("first").status.success());
        desk
    }

    /// Installs an engine, or replaces it.
    pub fn add_engine(&self, name: &str, script: &str) {
        self.add_program(&format!("chispa-engine-{name}"), script);
    }

    /// Puts a program before all the others in the `PATH`.
    pub fn add_program(&self, name: &str, script: &str) {
        write_script(&self.home.path().join("bin").join(name), script).unwrap();
    }

    pub fn command(&self, program: &str) -> Command {
        // If it is Git that runs these tests, for a hook or in a `git bisect run`, they do not work in its repository.
        let mut command = chispa_process::command(program);
        // Whoever runs these tests may have told their own Chispa something.
        for (name, _) in std::env::vars_os().filter(|it| it.0.as_encoded_bytes().starts_with(b"CHISPA_")) {
            command.env_remove(name);
        }
        let path = std::env::var("PATH").unwrap();
        command.current_dir(self.project.root()).env("CHISPA_HOME", self.home.path().join("chispa"));
        // Whoever counts what was compiled cannot have it done again now and then.
        command.env("CHISPA_CHECKS", "0");
        // So that what the tests leave there goes with the rest.
        command
            .env("TMPDIR", self.home.path().join("tmp"))
            .env("PATH", format!("{}:{path}", self.home.path().join("bin").display()))
            .env_remove("CARGO_TARGET_DIR")
            // From 1.99 on, Cargo has rustc remember nothing on a server that says that it is one.
            .env_remove("CI")
            // `cargo test` sets it for us, and Git would take it away from its hooks.
            .env_remove("DYLD_FALLBACK_LIBRARY_PATH");
        command.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_SYSTEM", "/dev/null");
        command
    }

    pub fn git(&self, args: &[&str]) -> Output {
        self.command("git").args(["-c", "user.name=a", "-c", "user.email=a@example.com"]).args(args).output().unwrap()
    }

    pub fn commit(&self, message: &str) -> Output {
        assert!(self.git(&["add", "-A"]).status.success());
        self.git(&["commit", "-q", "-m", message])
    }

    pub fn chispa(&self, args: &[&str]) -> Said {
        self.chispa_in(self.project.root(), args)
    }

    pub fn chispa_in(&self, dir: &Path, args: &[&str]) -> Said {
        let output = self.command("chispa").args(args).current_dir(dir).output().unwrap();
        let text = |it: Vec<u8>| String::from_utf8(it).unwrap();
        let said = Said { code: output.status.code(), out: text(output.stdout), err: text(output.stderr) };
        // Only whoever reads why a test failed sees this. If we could not work, plain Cargo gave the answer.
        eprintln!("$ chispa {}\n{}{}It ended with {:?}.", args.join(" "), said.out, said.err, said.code);
        said
    }

    pub fn json(&self, args: &[&str]) -> Value {
        let said = self.chispa(&[args, &["--json"]].concat());
        serde_json::from_str(&said.out).unwrap_or_else(|error| panic!("{error}: {}{}", said.out, said.err))
    }

    pub fn breaks(&self) {
        self.project.write("leaf/src/lib.rs", &LEAF.replace("a + b", "a"));
    }

    pub fn is_right(&self) {
        self.project.write("leaf/src/lib.rs", LEAF);
    }

    /// Somebody typed `cargo init` in their home once. That is above all that we keep, and above no worktree of theirs
    /// but those that a test makes there.
    pub fn has_a_project_at_home(&self, library: &str) {
        let home = self.home.path();
        fs::create_dir_all(home.join("src")).unwrap();
        fs::write(home.join("Cargo.toml"), "[package]\nname = \"forgotten\"\nedition = \"2024\"\n").unwrap();
        fs::write(home.join("src/lib.rs"), library).unwrap();
    }

    /// From now on one of the tests looks for a file that Git ignores, and that is too large for the copy.
    pub fn needs_something_huge(&self) {
        self.project.write(".gitignore", "/target\n/huge\n");
        File::create(self.project.root().join("huge")).unwrap().set_len(1 << 40).unwrap();
        let needs_it = "assert!(std::path::Path::new(\"../huge\").exists());";
        self.project.write("leaf/src/lib.rs", &LEAF.replace("assert_eq!(super::add(1, 2), 3);", needs_it));
    }

    /// From now on there is a test with this name that leaves a file in this folder, which is an expression in Rust and
    /// may be [`LEFT`]. It fails if there was none from the test with the other name.
    pub fn has_a_test_that_needs(&self, name: &str, other: &str, folder: &str) {
        self.project.write(".gitignore", "/target\n/left\n");
        let test = format!(
            "#[test]
            fn {name}() {{
                let folder = std::path::Path::new({folder});
                let is_there = folder.join(\"{other}\").exists();
                std::fs::create_dir_all(folder).unwrap();
                std::fs::write(folder.join(\"{name}\"), \"\").unwrap();
                assert!(is_there);
            }}"
        );
        self.project.write(&format!("leaf/tests/{name}.rs"), &test);
    }

    /// From now on there is a test that leaves a file where Git ignores it, and only if somebody [wants it to](LEAVE).
    /// Another one always looks whether that file is there, and one of the two makes it fail.
    pub fn has_a_test_that_leaves_something(&self, is_wanted: bool) {
        self.project.write(".gitignore", "/target\n/made\n");
        let tests = format!(
            "#[test]
            fn looks() {{
                assert_eq!(std::path::Path::new(\"../made\").exists(), {is_wanted});
            }}

            #[test]
            #[ignore]
            fn leaves() {{
                std::fs::write(\"../made\", \"\").unwrap();
            }}"
        );
        self.project.write("leaf/tests/looks.rs", &tests);
        assert!(self.commit("a test that leaves something").status.success());
    }

    /// From now on one of the tests waits until the gate is open, though only in the copy where stock Rust confirms.
    /// So a confirmation takes as long as we want. If somebody stops the tests, nobody ever opens it, and it ends.
    pub fn close_gate(&self) {
        let (root, gate) = (self.project.root(), self.gate());
        // Somebody may have opened it before.
        _ = fs::remove_file(&gate);
        let wait = format!(
            "let started = std::time::Instant::now();
            while !std::env::current_dir().unwrap().starts_with({root:?}) && !std::path::Path::new({gate:?}).exists() {{
                assert!(started.elapsed().as_secs() < 1200, \"nobody opens the gate\");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }}"
        );
        let lib = fs::read_to_string(root.join("leaf/src/lib.rs")).unwrap();
        self.project.write("leaf/src/lib.rs", &lib.replace(r#"println!("test fake::line ... ok");"#, &wait));
    }

    pub fn open_gate(&self) {
        fs::write(self.gate(), "").unwrap();
    }

    fn gate(&self) -> PathBuf {
        self.home.path().join("gate")
    }

    /// As if `quick` had been right here so many times that stock Rust waits for a pause of 50 seconds.
    pub fn has_seen_quick_be_right(&self) {
        self.chispa(&["test"]);
        assert_eq!(self.chispa(&["wait"]).code, Some(0));
        let ledger = fs::read_dir(self.home.path().join("chispa/state/ledger")).unwrap();
        let file = ledger.map(|it| it.unwrap().path()).next().unwrap();
        fs::write(&file, fs::read_to_string(&file).unwrap().repeat(200)).unwrap();
    }

    /// What the diary of this worktree says, a line for each thing that has happened.
    pub fn diary(&self) -> String {
        self.about_worktrees("diary")
    }

    /// What is in a file that Chispa keeps about each worktree.
    pub fn about_worktrees(&self, file: &str) -> String {
        let worktrees = fs::read_dir(self.home.path().join("chispa/state/worktrees")).unwrap();
        worktrees.map(|it| fs::read_to_string(it.unwrap().path().join(file)).unwrap_or_default()).collect()
    }

    /// Where that file is, for the only worktree that has it.
    pub fn of_worktree(&self, file: &str) -> PathBuf {
        let worktrees = fs::read_dir(self.home.path().join("chispa/state/worktrees")).unwrap();
        worktrees.map(|it| it.unwrap().path().join(file)).find(|it| it.exists()).unwrap()
    }

    /// Everything that is written for the authors of engines.
    pub fn reports(&self) -> String {
        let reports = fs::read_dir(self.home.path().join("chispa/state/reports")).unwrap();
        reports.map(|it| fs::read_to_string(it.unwrap().path()).unwrap()).collect()
    }

    /// Waits until something that happens behind has happened. That has a low priority, so on a busy machine it can
    /// take minutes.
    pub fn until(&self, what: &str, is_it: impl Fn() -> bool) {
        let started = Instant::now();
        while !is_it() {
            assert!(started.elapsed() < Duration::from_secs(600), "never: {what}\n{}", self.chispa(&["explain"]).out);
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Whether stock Rust has built everything behind, and waits at the gate.
    pub fn is_at_the_gate(&self) -> bool {
        // Before 1.100 Cargo has all the programs in one folder.
        let is_it = |it: &str| it.contains("/copies/") && (it.contains("/out/leaf-") || it.contains("/deps/leaf-"));
        self.processes().lines().filter_map(|it| it.split(' ').nth(1)).any(is_it)
    }

    /// The processes that have to do with this desk.
    pub fn processes(&self) -> String {
        let paths: [PathBuf; 2] = [self.home.path().into(), self.project.root().into()];
        let pattern = paths.map(|it| it.display().to_string()).join("|");
        // This is how each of them says all their words, and not only what they are called.
        let how = if cfg!(target_os = "macos") { "-fl" } else { "-fa" };
        String::from_utf8(Command::new("pgrep").args([how, &pattern]).output().unwrap().stdout).unwrap()
    }
}

/// Puts a program somewhere else, so that what it starts behind says where that is and we find it. Linux tells a
/// program where it is without links, so there it has to be the program itself, or a copy if this is another disk.
fn install(program: &Path, place: &Path) {
    if cfg!(target_os = "macos") {
        symlink(program, place).unwrap();
    } else if fs::hard_link(program, place).is_err() {
        fs::copy(program, place).unwrap();
    }
}

/// Whatever goes wrong, nothing goes on running.
impl Drop for Desk {
    fn drop(&mut self) {
        let paths: [&Path; 2] = [self.home.path(), self.project.root()];
        for path in paths {
            _ = Command::new("pkill").args(["-9", "-f", &path.display().to_string()]).status();
        }
    }
}
