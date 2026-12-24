//! Leaving: whoever follows the README has nothing of ours, also if somebody was still confirming behind.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::Desk;

/// The steps of the README. Whoever changes them there has to do the same in [`Person::leaves`].
const GUIDE: [&str; 4] = [
    "chispa guard remove ",
    "\nchispa review end ",
    "\ncargo uninstall chispa\n",
    "\nrm -rf ~/Library/Caches/chispa ~/Library/\"Application Support\"/chispa\n",
];

/// Somebody who keeps things where everybody does.
struct Person {
    desk: Desk,
    home: PathBuf,
}

impl Person {
    fn new() -> Self {
        let desk = Desk::new();
        let home = desk.home.path().join("person");
        let person = Self { desk, home };
        let theirs = person.theirs();
        assert!(person.desk.git(&["worktree", "add", "-q", theirs.to_str().unwrap()]).status.success());
        // They have used other programs before.
        person.ours().iter().for_each(|it| fs::create_dir_all(it.parent().unwrap()).unwrap());
        person
    }

    /// Another worktree of the same project, for the code of somebody else.
    fn theirs(&self) -> PathBuf {
        self.desk.home.path().join("theirs")
    }

    /// The two directories that we make.
    fn ours(&self) -> [PathBuf; 2] {
        let places = if cfg!(target_os = "macos") {
            ["Library/Caches/chispa", "Library/Application Support/chispa"]
        } else {
            [".cache/chispa", ".local/state/chispa"]
        };
        places.map(|it| self.home.join(it))
    }

    fn command(&self, program: &str) -> Command {
        let mut command = self.desk.command(program);
        // These are not in the home of this person.
        let of_rust = |variable: &str, place: &str| {
            let usual = || std::env::home_dir().unwrap_or_default().join(place).into();
            std::env::var_os(variable).unwrap_or_else(usual)
        };
        ["CHISPA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"].iter().for_each(|it| _ = command.env_remove(it));
        command.env("RUSTUP_HOME", of_rust("RUSTUP_HOME", ".rustup")).env("HOME", &self.home);
        command.env("CARGO_HOME", self.desk.home.path().join("cargo"));
        command
    }

    fn runs(&self, program: &str, args: &[&str]) {
        let output = self.command(program).args(args).output().unwrap();
        assert!(output.status.success(), "{program} {args:?}: {output:?}");
    }

    fn runs_under_review(&self, args: &[&str]) {
        let output = self.command("chispa").args(args).current_dir(self.theirs()).output().unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    }

    /// What the guide says, except for what is in the project.
    fn leaves(&self) {
        let readme = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md")).unwrap();
        let guide = readme.split_once("## Removing it").unwrap().1;
        GUIDE.iter().for_each(|it| assert!(guide.contains(it), "the README says something else than {it}"));
        self.runs("chispa", &["guard", "remove"]);
        self.runs_under_review(&["review", "end"]);
        fs::remove_file(self.desk.home.path().join("bin/chispa")).unwrap();
        // If somebody behind is writing there right now, `rm` says that something is not empty.
        let is_gone = |it: &PathBuf| fs::remove_dir_all(it).is_ok() || !it.exists();
        self.desk.until("our directories are gone", || self.ours().iter().all(is_gone));
    }
}

/// What every file in a directory says, and nothing for the directories.
fn everything(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap().map(|it| it.unwrap()) {
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            found.extend(everything(&path));
            found.insert(path, None);
        } else {
            found.insert(path.clone(), Some(fs::read(&path).unwrap_or_default()));
        }
    }
    found
}

#[test]
fn whoever_follows_the_guide_has_nothing_of_ours() {
    let person = Person::new();
    let root = person.desk.project.root();
    let places = [root, &person.home, &person.theirs()];
    let before = places.map(everything);
    person.runs("chispa", &["guard", "install"]);
    for command in ["review", "test", "wait"] {
        person.runs_under_review(&[command]);
    }
    // So there is somebody behind who would wait for an hour.
    person.runs("chispa", &["ahead"]);
    person.runs("chispa", &["test"]);
    person.runs("chispa", &["wait"]);
    person.runs("chispa", &["guard"]);
    let cargo = person.command("cargo").env("RUSTC_WRAPPER", "chispa").args(["build", "--offline"]).output().unwrap();
    assert!(cargo.status.success(), "{cargo:?}");
    person.desk.breaks();
    for command in ["test", "wait"] {
        assert_eq!(person.command("chispa").arg(command).output().unwrap().status.code(), Some(101));
    }
    person.desk.is_right();
    let is_waiting = |it: &str| it.contains("_ahead");
    person.desk.until("everything is confirmed", || person.desk.processes().lines().all(is_waiting));

    person.leaves();
    for root in [root, &person.theirs()] {
        assert!(person.command("cargo").arg("clean").current_dir(root).status().unwrap().success());
    }
    person.desk.until("nobody of ours is running", || person.desk.processes().is_empty());
    let after = places.map(everything);
    for (before, after) in before.iter().zip(&after) {
        let all: BTreeSet<_> = before.keys().chain(after.keys()).collect();
        let differ: Vec<_> = all.into_iter().filter(|it| before.get(*it) != after.get(*it)).collect();
        assert!(differ.is_empty(), "{differ:?}");
    }
    // The guide says so too.
    for left in fs::read_dir(person.desk.home.path().join("tmp")).unwrap().map(|it| it.unwrap().file_name()) {
        assert!(left.to_string_lossy().starts_with("chispa-"), "{}", left.display());
    }
}

/// What was behind when they left ends by itself. On a busy machine it may not even have started.
#[test]
fn nobody_who_is_still_behind_brings_it_back() {
    let person = Person::new();
    let root = person.desk.project.root().to_str().unwrap();
    person.desk.close_gate();
    person.runs("chispa", &["ahead"]);
    person.runs("chispa", &["test"]);
    person.desk.until("stock is running the tests", || person.desk.is_at_the_gate());
    person.leaves();
    let name = "a1".repeat(32);
    let wrong = format!(r#"{{"snapshot":"{name}","environment":"{name}","command":{{"dir":"","args":["test"]}}}}"#);
    for late in [&["_confirm", root][..], &["_ahead", "plain", "name", "", "test"], &["_reduce", root, &wrong]] {
        let said = person.command(env!("CARGO_BIN_EXE_chispa")).args(late).output().unwrap();
        assert!(String::from_utf8_lossy(&said.stderr).contains("is gone"), "{said:?}");
    }
    person.desk.until("nobody of ours is running", || person.desk.processes().is_empty());
    for place in person.ours() {
        assert!(!place.exists(), "{:?}", everything(&place).keys());
    }
}
