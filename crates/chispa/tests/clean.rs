//! What Cargo leaves behind, with the real Cargo and the real command.

mod common;

use std::fs::{self, File, FileTimes};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use chispa_engine::kit::LEAF;
use common::Desk;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// A person with one more worktree, which has its target directory somewhere else.
struct Person {
    desk: Desk,
    worktree: PathBuf,
    target: PathBuf,
}

impl Person {
    fn new() -> Self {
        let desk = Desk::new();
        let home = desk.home.path().canonicalize().unwrap();
        let [worktree, target] = ["worktree", "targets/one"].map(|it| home.join(it));
        assert!(desk.git(&["worktree", "add", "-q", worktree.to_str().unwrap()]).status.success());
        Self { desk, worktree, target }
    }

    /// Cargo as they always use it, with us between it and rustc.
    fn cargo(&self, words: &str) -> Command {
        let mut cargo = self.desk.command("cargo");
        cargo.arg("--offline").args(words.split(' ')).current_dir(&self.worktree);
        cargo.env("RUSTC_WRAPPER", "chispa").env("CARGO_TARGET_DIR", &self.target);
        cargo
    }

    /// Says whether there was something to do.
    fn build(&self) -> bool {
        let cargo = self.cargo("build").output().unwrap();
        let said = String::from_utf8(cargo.stderr).unwrap();
        assert!(cargo.status.success(), "{said}");
        said.contains("Compiling")
    }

    fn edit(&self) {
        fs::write(self.worktree.join("leaf/src/lib.rs"), format!("{LEAF}\npub fn new() {{}}\n")).unwrap();
    }

    fn removes_the_worktree(&self) {
        let removed = self.desk.git(&["worktree", "remove", "--force", self.worktree.to_str().unwrap()]);
        assert!(removed.status.success());
    }

    /// Goes on holiday. Everything is so much older then.
    fn is_away(&self, days: u32) {
        set_back(&self.worktree, (days + 1) * DAY);
        set_back(&self.target, days * DAY);
    }

    /// In how many folders Cargo has left something, and how many bytes.
    fn left(&self) -> [u64; 2] {
        let left = &self.desk.json(&["cache"])["left"];
        ["folders", "bytes"].map(|it| left[it].as_u64().unwrap())
    }
}

/// Gives a date to something, and to all that is in it.
fn set_back(path: &Path, ago: Duration) {
    for entry in fs::read_dir(path).into_iter().flatten().map(Result::unwrap) {
        if !entry.file_type().unwrap().is_symlink() {
            set_back(&entry.path(), ago);
        }
    }
    let date = SystemTime::now() - ago;
    File::open(path).unwrap().set_times(FileTimes::new().set_accessed(date).set_modified(date)).unwrap();
}

/// Whether this disk says when somebody has read a file. Not all of them do.
fn sees_who_reads(file: &Path) -> bool {
    fs::write(file, "text").unwrap();
    set_back(file, DAY);
    fs::read(file).unwrap();
    fs::metadata(file).unwrap().accessed().unwrap().elapsed().unwrap() < DAY / 2
}

#[test]
fn what_cargo_has_left_is_there_when_nobody_builds_any_more() {
    let person = Person::new();
    assert!(person.build());
    assert_eq!(person.left(), [0, 0]);
    person.is_away(8);
    let [folders, bytes] = person.left();
    assert!(folders == 1 && bytes > 1000, "{folders} {bytes}");

    if sees_who_reads(&person.desk.home.path().join("file")) {
        assert!(!person.build());
        assert_eq!(person.left(), [0, 0], "somebody still uses what is there");
        person.is_away(8);
        assert_eq!(person.left()[0], 1);
    }
    person.edit();
    assert!(person.build());
    assert_eq!(person.left(), [0, 0]);
}

#[test]
fn what_cargo_has_built_for_a_worktree_is_left_when_that_is_gone() {
    let person = Person::new();
    person.build();
    assert_eq!(person.left(), [0, 0]);
    person.removes_the_worktree();
    assert_eq!(person.left()[0], 1);
    let said = person.desk.chispa(&["cache"]).out;
    assert!(
        said.contains(" in one folder where nothing has been compiled for a week, or whose worktree is gone: "),
        "{said}"
    );
}

#[test]
fn a_directory_goes_with_its_worktree() {
    let person = Person::new();
    assert!(person.build());
    person.removes_the_worktree();

    let list = person.desk.chispa(&["clean"]);
    let [target, worktree] = [&person.target, &person.worktree].map(|it| it.display());
    let why = format!("{target}\n        its worktree is gone: {worktree}\n");
    assert!(list.code == Some(0) && list.out.contains(&why) && !list.out.contains("stays"), "{}", list.out);
    assert_eq!(person.desk.json(&["clean"])["folders"][0]["why"], "gone");
    assert_eq!(person.left()[0], 1, "nobody has said yes");

    let gone = person.desk.chispa(&["clean", "--yes"]);
    assert!(gone.code == Some(0) && gone.out.contains(" have come back."), "{}{}", gone.out, gone.err);
    let folder = person.target.parent().unwrap();
    assert_eq!(fs::read_dir(folder).unwrap().count(), 0, "there is nothing of it, and what it was in is not ours");
    assert!(person.desk.chispa(&["clean"]).out.starts_with("There is nothing to clean."));
}

/// Next to one of those Cargo does not write what it is made of, so nobody can say whose it is.
#[test]
fn a_program_that_only_a_test_needs_stays_without_the_worktree_and_the_list_says_so() {
    let person = Person::new();
    assert!(person.cargo("test --no-run").output().unwrap().status.success());
    person.removes_the_worktree();
    let gone = person.desk.chispa(&["clean", "--yes"]);
    assert!(gone.code == Some(0) && gone.out.contains("\n        what stays there: debug/plain\n"), "{}", gone.out);
    assert!(person.target.join("debug/plain").exists() && !person.target.join("debug/deps").exists());
    assert!(person.desk.chispa(&["clean"]).out.starts_with("There is nothing to clean."));
}

#[test]
fn whoever_goes_on_builds_again_what_was_deleted() {
    let person = Person::new();
    person.build();
    let has = |name: &str| person.target.join(name).exists();
    let gone = person.desk.json(&["clean", "--days", "0", "--yes"]);
    assert!(gone["freed"].as_u64().unwrap() > 1000 && gone["freed"] == gone["bytes"], "{gone}");
    assert!(["debug/build", "debug/deps", "debug/.fingerprint"].iter().all(|it| !has(it)));
    assert!(gone["folders"][0]["stays"].as_array().unwrap().iter().any(|it| it == "debug/plain"), "{gone}");
    assert!(has("debug/plain") && has("CACHEDIR.TAG"));
    assert!(person.build(), "there was nothing");
    assert!(!person.build());
}

/// Its build script waits for us.
#[test]
fn where_cargo_is_building_everything_stays() {
    let person = Person::new();
    person.build();
    let [here, gate] = ["here", "gate"].map(|it| person.desk.home.path().join(it));
    let script = format!(
        r#"fn main() {{
            std::fs::write({here:?}, "").unwrap();
            let started = std::time::Instant::now();
            while !std::path::Path::new({gate:?}).exists() && started.elapsed().as_secs() < 600 {{
                std::thread::sleep(std::time::Duration::from_millis(10));
            }}
        }}"#
    );
    fs::write(person.worktree.join("leaf/build.rs"), script).unwrap();
    let mut cargo = person.cargo("build").spawn().unwrap();
    person.desk.until("Cargo is building", || here.exists());
    let said = person.desk.chispa(&["clean", "--days", "0", "--yes"]);
    assert!(said.code == Some(1) && said.out.contains("because somebody is building there now"), "{}", said.out);
    assert!(said.out.ends_with("\nNothing has come back.\n"), "{}", said.out);
    fs::write(gate, "").unwrap();
    assert!(cargo.wait().unwrap().success());
    assert!(!person.build(), "all of it is there");
    assert_eq!(person.desk.chispa(&["clean", "--days", "0", "--yes"]).code, Some(0));
}

/// Whoever asks `chispa test` and has nobody between Cargo and rustc builds with plain Cargo now and then.
#[test]
fn what_cargo_builds_without_us_is_found_too() {
    let person = Person::new();
    let mut cargo = person.desk.command("cargo");
    assert!(cargo.args(["build", "--offline", "-q"]).current_dir(&person.worktree).status().unwrap().success());
    for word in ["test", "wait"] {
        assert_eq!(person.desk.chispa_in(&person.worktree, &[word]).code, Some(0));
    }
    assert_eq!(person.left(), [0, 0]);
    let target = person.worktree.join("target");
    set_back(&target, 8 * DAY);
    // What we build ourselves is there too, and it has nothing to do with this.
    File::open(target.join("chispa/debug")).unwrap().set_modified(SystemTime::now()).unwrap();
    assert_eq!(person.left()[0], 1);
    let gone = person.desk.chispa(&["clean", "--yes"]);
    assert!(gone.code == Some(0) && !gone.out.contains("chispa/debug"), "{}", gone.out);
    assert!(!target.join("debug/build").exists() && target.join("chispa/debug").exists());
}
