//! A worktree with the code of somebody else, which is only there to be reviewed.

mod common;

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use common::{Desk, LEAF};
use serde_json::Value;

/// A worktree of the same source that is under review from the beginning.
fn theirs(desk: &Desk) -> PathBuf {
    let theirs = desk.home.path().join("theirs");
    assert!(desk.git(&["worktree", "add", "-q", theirs.to_str().unwrap()]).status.success());
    let said = desk.chispa_in(&theirs, &["review"]);
    assert_eq!(said.code, Some(0), "{}", said.err);
    assert!(said.out.contains("still runs as you") && said.out.contains("virtual machine"), "{}", said.out);
    theirs
}

/// What a command says to programs in a directory.
fn seen(desk: &Desk, dir: &Path, command: &str) -> Value {
    let said = desk.chispa_in(dir, &[command, "--json"]);
    serde_json::from_str(&said.out).unwrap_or_else(|error| panic!("{error}: {}", said.err))
}

/// How many compiles there were in the cache of a directory, and what is known about its source.
fn seen_from(desk: &Desk, dir: &Path) -> (u64, String) {
    let compiles = seen(desk, dir, "cache")["compiles"].take();
    let compiles = compiles.as_object().unwrap().values().map(|it| it.as_u64().unwrap()).sum();
    (compiles, seen(desk, dir, "status")["verdict"].as_str().unwrap().to_owned())
}

#[test]
fn nothing_that_is_made_under_review_is_known_to_the_others() {
    let desk = Desk::new();
    let (theirs, ours) = (theirs(&desk), desk.project.root());
    assert_eq!(desk.chispa_in(&theirs, &["test"]).code, Some(0));
    assert_eq!(desk.chispa_in(&theirs, &["wait"]).code, Some(0));
    let (compiles, verdict) = seen_from(&desk, &theirs);
    assert!(compiles > 0 && verdict == "confirmed_pass", "{compiles} {verdict}");
    assert_eq!(seen_from(&desk, ours), (0, "unanswered".into()), "it is the same source");
    for command in ["status", "cache"] {
        let said = desk.chispa_in(&theirs, &[command]).out;
        assert!(said.contains("under review"), "{command}: {said}");
        let said = desk.chispa(&[command]).out;
        assert!(!said.contains("under review"), "{command}: {said}");
    }

    // Who empties one there leaves alone what the others have, and not the other way round.
    assert_eq!(desk.chispa(&["test"]).code, Some(0));
    assert!(seen_from(&desk, ours).0 > 0);
    assert_eq!(desk.chispa_in(&theirs, &["cache", "clear"]).code, Some(0));
    assert_eq!(seen_from(&desk, &theirs).0, 0);
    assert!(seen_from(&desk, ours).0 > 0);
}

#[test]
fn an_engine_that_is_wrong_there_is_not_wrong_here() {
    let desk = Desk::new();
    let theirs = theirs(&desk);
    fs::write(theirs.join("leaf/src/lib.rs"), LEAF.replace("a + b", "a")).unwrap();
    assert_eq!(desk.chispa_in(&theirs, &["test", "--engine", "liar"]).code, Some(0));
    assert_eq!(desk.chispa_in(&theirs, &["wait"]).code, Some(101));
    let is_out = |dir: &Path| {
        let engines = seen(&desk, dir, "engines")["engines"].take();
        engines.as_array().unwrap().iter().find(|it| it["name"] == "liar").unwrap()["trust"]["is_out"] == true
    };
    assert!(is_out(&theirs) && !is_out(desk.project.root()));

    // How much this machine can do at once is about all of them.
    desk.until("nothing is running", || desk.processes().is_empty());
    for folder in ["state", "cache"].map(|it| desk.home.path().join("chispa").join(it).join("review")) {
        let own = fs::read_dir(folder).unwrap().map(|it| it.unwrap().path()).next().unwrap();
        let names: Vec<_> = fs::read_dir(own).unwrap().map(|it| it.unwrap().file_name()).collect();
        let is_common = |it: &&std::ffi::OsString| ["confirmations", "permits", "peaks"].iter().any(|name| *it == name);
        assert_eq!(names.iter().find(is_common), None);
    }
}

#[test]
fn it_is_over_when_somebody_says_so() {
    let desk = Desk::new();
    let theirs = theirs(&desk);
    let said = desk.chispa_in(&theirs, &["review", "end"]);
    assert!(said.code == Some(0) && said.out.contains("cargo clean"), "{}{}", said.out, said.err);
    assert!(desk.chispa_in(&theirs, &["review", "end"]).out.contains("was not"));
    assert_eq!(desk.chispa_in(&theirs, &["test", "--engine", "stock"]).code, Some(0));
    assert_eq!(seen_from(&desk, desk.project.root()).1, "confirmed_pass");
}

/// With too many files open, nobody can read what is not there either. Whoever took that for a yes would write it down,
/// and the worktree would be apart from then on, without anything that was known about it.
#[test]
fn what_we_cannot_read_now_puts_nothing_under_review() {
    let desk = Desk::new();
    let mark = desk.project.root().join(".git/chispa-review");
    fs::write(&mark, "").unwrap();
    fs::set_permissions(&mark, Permissions::from_mode(0o200)).unwrap();
    if fs::read(&mark).is_ok() {
        // The administrator can read everything, so there is nothing to try.
        return;
    }
    let said = desk.chispa(&["status"]);
    assert!(said.code == Some(2) && said.err.contains("is under review"), "{:?} {}", said.code, said.err);
    assert_eq!(fs::metadata(&mark).unwrap().len(), 0, "somebody has written in it");
    fs::remove_file(&mark).unwrap();
    assert!(!desk.chispa(&["status"]).out.contains("under review"));
}

/// Git moves its folder too. And whoever clones the repository of somebody else has only one worktree.
#[test]
fn it_stays_under_review_wherever_it_goes() {
    let desk = Desk::new();
    let theirs = theirs(&desk);
    let moved = desk.home.path().join("moved");
    let [from, to] = [&theirs, &moved].map(|it| it.to_str().unwrap());
    assert!(desk.git(&["worktree", "move", from, to]).status.success());
    let clone = desk.home.path().join("clone");
    assert!(desk.git(&["clone", "-q", ".", clone.to_str().unwrap()]).status.success());
    assert_eq!(desk.chispa_in(&clone.join("leaf"), &["review"]).code, Some(0));
    for dir in [&moved, &clone] {
        assert!(desk.chispa_in(dir, &["cache"]).out.contains("under review"), "{}", dir.display());
    }
    assert!(!desk.chispa(&["cache"]).out.contains("under review"));
}
