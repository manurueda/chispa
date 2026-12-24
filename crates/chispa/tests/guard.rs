//! What may be committed and what may not, with the real command as a real hook.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use common::Desk;

#[test]
fn what_is_not_confirmed_is_not_committed() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    desk.breaks();
    let refused = desk.commit("wrong");
    let words = String::from_utf8(refused.stderr).unwrap();
    assert!(!refused.status.success() && words.contains("tests::adds"), "{words}");

    desk.is_right();
    desk.project.write("leaf/notes.txt", "a real change");
    let compiles = desk.json(&["check"]);
    assert_eq!((&compiles["verdict"], &compiles["may_commit"]), (&"confirmed_pass".into(), &false.into()));
    desk.chispa(&["test"]);
    assert!(desk.commit("right").status.success(), "it waits for the confirmation, and then it goes through");

    // What is added is not what is in the files: they work, and the commit would not.
    desk.breaks();
    assert!(desk.git(&["add", "-A"]).status.success());
    desk.is_right();
    desk.chispa(&["test"]);
    let partial = desk.git(&["commit", "-q", "-m", "not what was tested"]);
    let words = String::from_utf8(partial.stderr).unwrap();
    assert!(!partial.status.success() && words.contains("tests::adds"), "{words}");
    assert!(words.contains("leaf/src/lib.rs"), "it says which file is different: {words}");
}

#[test]
fn what_git_ignores_counts_for_a_commit_too() {
    let desk = Desk::new();
    desk.project.write(".gitignore", "/target\n/.env\n");
    desk.project.write(".env", "PORT=1");
    assert!(desk.git(&["add", "-A"]).status.success());
    assert_eq!(desk.chispa(&["test"]).code, Some(0));
    assert_eq!(desk.chispa(&["wait"]).code, Some(0));
    let guard = || {
        let said = desk.chispa(&["guard"]);
        assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
        said.err.contains("Asking stock Rust")
    };
    assert!(!guard(), "it is known");
    desk.project.write(".env", "PORT=2");
    assert!(guard(), "this is not");
    assert!(!guard());
}

/// A server does not stop writing because somebody commits.
#[test]
fn what_never_stays_still_keeps_nobody_from_committing() {
    let desk = Desk::new();
    desk.project.write(".gitignore", "/target\n/log\n");
    assert!(desk.git(&["add", "-A"]).status.success());
    let has_ended = AtomicBool::new(false);
    let said = thread::scope(|scope| {
        scope.spawn(|| {
            for line in 0.. {
                desk.project.write("log", &format!("line {line}"));
                thread::sleep(Duration::from_millis(5));
                if has_ended.load(Ordering::Relaxed) {
                    break;
                }
            }
        });
        let said = desk.chispa(&["guard"]);
        has_ended.store(true, Ordering::Relaxed);
        said
    });
    assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
}

#[test]
fn going_past_the_guard_leaves_a_trace() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    let trace = || desk.json(&["explain"])["unconfirmed_commits"].clone();
    desk.project.write("leaf/notes.txt", "a real change");
    assert!(desk.commit("right").status.success());
    assert!(desk.git(&["commit", "-q", "--amend", "--no-verify", "-m", "in other words"]).status.success());
    assert_eq!(trace(), serde_json::json!([]), "whoever skips it with something that is confirmed does no harm");

    desk.breaks();
    let skipped = desk.git(&["commit", "-q", "--no-verify", "-a", "-m", "wrong"]);
    let words = String::from_utf8(skipped.stderr).unwrap();
    assert!(skipped.status.success() && words.contains("has not confirmed"), "{words}");
    let commit = String::from_utf8(desk.git(&["rev-parse", "HEAD"]).stdout).unwrap();
    assert_eq!((trace().as_array().unwrap().len(), &trace()[0]["commit"]), (1, &commit.trim().into()));
    assert!(desk.chispa(&["explain"]).out.contains(&commit[..10]));

    assert!(desk.git(&["revert", "--no-edit", "HEAD"]).status.success());
    assert_eq!(trace().as_array().unwrap().len(), 1, "Git does not ask the guard about what it does by itself");
}

#[test]
fn tests_chosen_by_name_are_not_all_of_them() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    desk.breaks();
    let some = desk.json(&["test", "panics", "--engine", "stock"]);
    assert_eq!((&some["verdict"], &some["may_commit"]), (&"confirmed_pass".into(), &false.into()), "{some}");
    let refused = desk.commit("wrong");
    let words = String::from_utf8(refused.stderr).unwrap();
    assert!(!refused.status.success() && words.contains("tests::adds"), "{words}");
}

#[test]
fn nothing_goes_through_while_something_waits() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    desk.breaks();
    desk.close_gate();
    assert_eq!(desk.json(&["test", "-p", "plain", "--engine", "stock"])["may_commit"], true);
    desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    let refused = thread::scope(|scope| {
        let commit = scope.spawn(|| desk.commit("wrong"));
        thread::sleep(Duration::from_secs(1));
        desk.open_gate();
        commit.join().unwrap()
    });
    let words = String::from_utf8(refused.stderr).unwrap();
    assert!(!refused.status.success() && words.contains("tests::adds"), "an engine said that it passes: {words}");
}

#[test]
fn a_command_that_makes_no_sense_is_nobodys_problem() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    desk.project.write("leaf/notes.txt", "a real change");
    assert_eq!(desk.chispa(&["test", "-p", "tpyo"]).code, Some(101));
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    assert_eq!(desk.json(&["status"])["command"]["args"], serde_json::json!(["test"]));
    let known = desk.json(&["wait"]);
    assert_eq!(known["verdict"], "confirmed_pass", "{known}");
    assert!(desk.commit("right").status.success());
}
