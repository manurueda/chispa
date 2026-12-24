//! A person at their desk, with the real command and a real repository.

#![allow(dead_code, reason = "each test program uses a part of it")]

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};

pub use chispa_engine::kit::LEAF;
use chispa_engine::kit::Project;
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
        let program = self.home.path().join("bin").join(name);
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }

    pub fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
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
        Said { code: output.status.code(), out: text(output.stdout), err: text(output.stderr) }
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

    /// From now on one of the tests waits until the gate is open, though only in the copy where stock Rust confirms.
    /// So a confirmation takes as long as we want. If somebody stops the tests, nobody ever opens it, and it ends.
    pub fn close_gate(&self) {
        let (root, gate) = (self.project.root(), self.gate());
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

    /// Everything that is written for the authors of engines.
    pub fn reports(&self) -> String {
        let reports = fs::read_dir(self.home.path().join("chispa/state/reports")).unwrap();
        reports.map(|it| fs::read_to_string(it.unwrap().path()).unwrap()).collect()
    }

    /// Waits until something that happens behind has happened. That has a low priority, so on a busy machine it can take
    /// minutes.
    pub fn until(&self, what: &str, is_it: impl Fn() -> bool) {
        let started = Instant::now();
        while !is_it() {
            assert!(started.elapsed() < Duration::from_secs(600), "never: {what}\n{}", self.chispa(&["explain"]).out);
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Whether stock Rust has built everything behind, and waits at the gate.
    pub fn is_at_the_gate(&self) -> bool {
        self.processes().lines().any(|it| it.contains("/copies/") && it.contains("/out/leaf-"))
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

/// Puts a program somewhere else, so that what it starts behind says where that is and we find it. Linux tells a program
/// where it is without links, so there it has to be the program itself, or a copy if this is another disk.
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
