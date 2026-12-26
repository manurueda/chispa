//! The `chispa` command as a person or an agent would use it, on a real project.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::process::CommandExt;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use std::{fs, iter, thread};

use chispa_engine::kit::{LEAF, Project, RULES, is_before};
use chispa_permits::{Priority, Request, Turn};
use common::{Desk, LEAVE, LIAR, Said, manifest_option};
use serde_json::{Value, json};

#[test]
fn it_ends_as_cargo_and_says_how_sure_it_is() {
    let desk = Desk::new();
    let Said { code, out, err } = desk.chispa(&["test", "--workspace"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("PROVISIONAL") && out.contains("quick"), "{out}");
    assert!(err.contains("test tests::adds ... ok"), "the words of the tests are for people: {err}");

    let Said { code, out, err } = desk.chispa(&["test", "--workspace", "-q"]);
    assert!(code == Some(0) && err.is_empty(), "{out}{err}");
    desk.project.write("plain/notes.txt", "leaf cannot see this");
    let Said { code: _, out, err } = desk.chispa(&["test", "--workspace"]);
    assert!(out.contains(" from before)") && err.contains("Reused"), "{out}{err}");
    assert_eq!(err.matches("`chispa explain` says which").count(), 1, "{err}");
    let which = desk.chispa(&["explain"]).out;
    assert!(which.contains("did not run again") && which.contains("leaf/src/lib.rs (3)"), "{which}");

    desk.project.write("leaf/src/lib.rs", &LEAF.replace("a + b", "a"));
    let Said { code, out, err } = desk.chispa(&["test", "--workspace", "-q"]);
    assert_eq!(code, Some(101));
    assert!(out.contains("failed") && out.contains("tests::adds"), "{out}");
    assert!(err.contains("left: 1"), "{err}");
}

/// Several things can be asked about the same source, and what was asked last may not be what this is about.
#[test]
fn what_is_known_comes_with_its_command() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["check", "-p", "leaf"]).code, Some(0));
    for command in ["status", "wait"] {
        let out = desk.chispa(&[command]).out;
        assert!(out.contains("CONFIRMED") && out.contains("`check -p leaf`"), "{out}");
        assert!(out.contains("every test has to pass too"), "{out}");
    }
}

/// Whoever looks for something in what a test prints may look for something else a moment later.
#[test]
fn what_tests_print_can_be_read_twice() {
    let desk = Desk::new();
    desk.project.write("leaf/tests/outside.rs", "#[test]\nfn talks() {\n    println!(\"hello there\");\n}\n");
    for (option, words) in [("--nocapture", "hello there"), ("--show-output", "hello there"), ("--list", "talks: test")]
    {
        for _ in 0..2 {
            let Said { code, out, err } = desk.chispa(&["test", "-p", "leaf", "--", option]);
            assert!(code == Some(0) && err.contains(words), "{option}: {out}{err}");
            assert_eq!(out.contains(" tests, says"), option != "--list", "{option}: {out}");
        }
    }
}

#[test]
fn nobody_is_told_to_wait_for_what_will_not_come() {
    let desk = Desk::new();
    let next = |args: &[&str]| desk.json(args)["next"].as_str().unwrap().to_owned();
    assert!(next(&["status"]).contains("--engine stock"), "nobody has asked anything");
    assert!(next(&["test", "-p", "leaf", "--features", "nothing"]).contains("Look at the command"));
}

/// Many projects say who starts their tests for the web, and that is not in the way here.
#[test]
fn whoever_asks_hears_why_an_engine_cannot_tell() {
    let desk = Desk::new();
    let ask = |target: &str| {
        desk.project.write(".cargo/config.toml", &format!("[target.{target}]\nrunner = \"nice\"\n"));
        desk.chispa(&["test", "-p", "leaf"])
    };
    let Said { code: _, out, err } = ask("wasm32-unknown-unknown");
    assert!(out.contains("says quick"), "{out}{err}");
    let Said { code, out, err } = ask("'cfg(unix)'");
    assert!(code == Some(0) && out.contains("says stock"), "{out}{err}");
    assert!(err.contains("quick cannot tell") && err.contains("config.toml"), "{err}");
}

/// A test of `leaf` with this in it, and a folder that Git ignores.
fn with_data(code: &str) -> Desk {
    let desk = Desk::new();
    desk.project.write(".gitignore", "/target\n/data\n");
    desk.project.write("leaf/tests/outside.rs", &format!("#[test]\nfn uses_data() {{\n    {code}\n}}\n"));
    assert!(desk.commit("with data").status.success());
    desk.project.write("data/words", "hello");
    desk
}

/// A `.env`, what somebody has downloaded, what a script has made: the name of the source says nothing of all that.
#[test]
fn what_git_ignores_makes_another_question() {
    let desk = with_data("assert_eq!(std::fs::read_to_string(\"../data/words\").unwrap(), \"hello\");");
    let root = desk.project.root();
    let asked = |dir: &Path| {
        let Said { code, out, err } = desk.chispa_in(dir, &["test", "-p", "leaf"]);
        (code, err.contains("Reused the answer"), format!("{out}{err}"))
    };
    let is = |dir: &Path, code: i32, is_reused: bool| {
        let (ended, reused, said) = asked(dir);
        assert_eq!((ended, reused), (Some(code), is_reused), "{said}");
    };
    is(root, 0, false);
    assert_eq!(desk.chispa(&["wait"]).code, Some(0));
    is(root, 0, true);
    // Somebody makes a new worktree, and nobody has downloaded anything there.
    let other = desk.home.path().join("other");
    assert!(desk.git(&["worktree", "add", "-q", other.to_str().unwrap()]).status.success());
    is(&other, 101, false);
    std::fs::create_dir(other.join("data")).unwrap();
    std::fs::write(other.join("data/words"), "hello").unwrap();
    is(&other, 0, true);
    desk.project.write("data/words", "bye");
    is(root, 101, false);
    assert_eq!(desk.chispa(&["wait"]).code, Some(101));
    desk.project.write("data/words", "hello");
    is(root, 0, true);
}

/// The test wants that nobody else can read a key, as `ssh` does. The source has the same name before and after that,
/// because Git does not know who can.
#[test]
fn whoever_closes_a_file_to_the_others_can_ask_again() {
    let desk = with_data(
        "use std::os::unix::fs::PermissionsExt;\n    \
         assert_eq!(std::fs::metadata(\"../key\").unwrap().permissions().mode() & 0o077, 0);",
    );
    desk.project.write("key", "secret");
    let is = |mode: u32, expected: i32, is_reused: bool| {
        fs::set_permissions(desk.project.root().join("key"), fs::Permissions::from_mode(mode)).unwrap();
        let Said { code, out, err } = desk.chispa(&["test", "-p", "leaf"]);
        assert_eq!((code, err.contains("Reused the answer")), (Some(expected), is_reused), "{out}{err}");
        assert!(!err.contains("Starting again"), "{out}{err}");
    };
    is(0o644, 101, false);
    is(0o600, 0, false);
    is(0o600, 0, true);
    let waited = desk.chispa(&["wait"]);
    assert!(waited.code == Some(0) && waited.out.contains("CONFIRMED"), "{}{}", waited.out, waited.err);
}

/// The tests make it if it is not there, as many do with a configuration or with what they expect. Somebody can also
/// have put it there while they ran. From then on it is of whoever edits it.
#[test]
fn what_the_tests_leave_behind_counts_when_somebody_changes_it() {
    let desk = with_data(
        "let made = std::path::Path::new(\"../data/made\");\n    \
         if !made.exists() {\n        std::fs::write(made, \"hello\").unwrap();\n    }\n    \
         assert_eq!(std::fs::read_to_string(made).unwrap(), \"hello\");",
    );
    let is = |code: i32, is_reused: bool| {
        let Said { code: ended, out, err } = desk.chispa(&["test", "-p", "leaf"]);
        assert_eq!((ended, err.contains("Reused the answer")), (Some(code), is_reused), "{out}{err}");
        assert!(!err.contains("Starting again"), "{out}{err}");
    };
    is(0, false);
    is(0, true);
    let waited = desk.chispa(&["wait"]);
    assert!(waited.code == Some(0) && waited.out.contains("CONFIRMED"), "{}{}", waited.out, waited.err);
    is(0, true);
    desk.project.write("data/made", "bye");
    is(101, false);
    desk.project.write("data/made", "hello");
    is(0, false);
}

/// Somebody has cloned there what the tests need, and Git says nothing of what is in it.
#[test]
fn what_changes_in_a_repository_inside_of_the_worktree_makes_another_question() {
    let desk = with_data("assert_eq!(std::fs::read_to_string(\"../data/theirs/words\").unwrap(), \"hello\");");
    desk.project.write("data/theirs/words", "hello");
    let theirs = desk.project.root().join("data/theirs");
    assert!(desk.command("git").args(["init", "-q"]).current_dir(theirs).status().unwrap().success());
    let is = |code: i32, is_reused: bool| {
        let said = desk.chispa(&["test", "-p", "leaf"]);
        let (ended, reused) = (said.code, said.err.contains("Reused the answer"));
        assert_eq!((ended, reused), (Some(code), is_reused), "{}{}", said.out, said.err);
    };
    is(0, false);
    is(0, true);
    desk.project.write("data/theirs/words", "later");
    is(101, false);
    desk.project.write("data/theirs/words", "hello");
    is(0, true);
    // It is in the copy too.
    let waited = desk.chispa(&["wait"]);
    assert!(waited.code == Some(0) && waited.out.contains("CONFIRMED"), "{}{}", waited.out, waited.err);
}

/// Agents have their worktrees inside of the first one. What Git ignores there is not in the new one, and whoever goes
/// up finds it: the tests that ask `dotenvy` for their variables, and Clippy.
#[test]
fn what_is_found_above_a_worktree_makes_another_question() {
    let desk = Desk::new();
    let goes_up = "#[test]\nfn goes_up() {\n    let here = std::env::current_dir().unwrap();\n    \
                   let found = here.ancestors().map(|it| it.join(\".env\")).find(|it| it.is_file()).unwrap();\n    \
                   assert_eq!(std::fs::read_to_string(found).unwrap(), \"LEVEL=1\");\n}\n";
    desk.project.write("leaf/tests/outside.rs", goes_up);
    desk.project.write(".gitignore", "/target\n/trees\n/.env\n/clippy.toml\n");
    assert!(desk.commit("a test that goes up").status.success());
    assert!(desk.git(&["worktree", "add", "-q", "--detach", "trees/new"]).status.success());
    let tree = desk.project.root().join("trees/new");
    let is = |args: &[&str], code: i32, is_reused: bool| {
        let Said { code: ended, out, err } = desk.chispa_in(&tree, args);
        assert_eq!((ended, err.contains("Reused the answer")), (Some(code), is_reused), "{args:?}: {out}{err}");
    };

    let test = ["test", "-p", "leaf"];
    desk.project.write(".env", "LEVEL=1");
    is(&test, 0, false);
    // It is above the copy too.
    let waited = desk.chispa_in(&tree, &["wait"]);
    assert!(waited.code == Some(0) && waited.out.contains("CONFIRMED"), "{}{}", waited.out, waited.err);
    is(&test, 0, true);
    desk.project.write(".env", "LEVEL=2");
    is(&test, 101, false);

    let clippy = ["clippy", "--workspace", "--", "-D", "warnings"];
    is(&clippy, 0, false);
    // Nobody has told Cargo that Clippy looked for it, and there was none.
    desk.project.write("clippy.toml", "too-many-arguments-threshold = 1\n");
    is(&clippy, 101, false);
    desk.project.write("clippy.toml", "too-many-arguments-threshold = 2\n");
    is(&clippy, 0, false);
    is(&clippy, 0, true);
}

/// As after an update of it, or when another version comes first in `PATH`. No file says that the test starts it.
#[test]
fn another_program_with_the_same_name_makes_another_question() {
    let desk = with_data("assert!(std::process::Command::new(\"node\").status().unwrap().success());");
    let is = |code: i32, is_reused: bool| {
        let Said { code: ended, out, err } = desk.chispa(&["test", "-p", "leaf"]);
        assert_eq!((ended, err.contains("Reused the answer")), (Some(code), is_reused), "{out}{err}");
    };
    desk.add_program("node", "#!/bin/sh\ntrue\n");
    is(0, false);
    assert_eq!(desk.chispa(&["wait"]).code, Some(0));
    is(0, true);
    desk.add_program("node", "#!/bin/sh\nfalse\n");
    is(101, false);
}

/// The test reads something in the repository of somebody else, and nobody looks at all that is there. Returns the file
/// that it reads.
fn with_data_of_others() -> (Desk, PathBuf) {
    let desk = with_data("assert_eq!(std::fs::read_to_string(\"../data/theirs/words\").unwrap(), \"hello\");");
    let theirs = desk.home.path().join("theirs");
    std::fs::create_dir(&theirs).unwrap();
    assert!(desk.command("git").args(["init", "-q"]).current_dir(&theirs).status().unwrap().success());
    std::fs::write(theirs.join("words"), "hello").unwrap();
    std::os::unix::fs::symlink(&theirs, desk.project.root().join("data/theirs")).unwrap();
    (desk, theirs.join("words"))
}

#[test]
fn an_answer_is_not_repeated_if_nobody_can_tell_whether_all_is_as_it_was() {
    let (desk, words) = with_data_of_others();
    let is = |code: i32| {
        let said = desk.chispa(&["test", "-p", "leaf"]);
        // On a Mac we see what each test program looks at, so the results of one can come back by themselves.
        assert!(said.code == Some(code) && !said.err.contains("Reused the answer"), "{}{}", said.out, said.err);
    };
    is(0);
    is(0);
    std::fs::write(words, "later").unwrap();
    is(101);
}

/// Not even what stock Rust said, and not to whoever only looks either.
#[test]
fn nobody_goes_on_saying_that_it_is_confirmed_if_they_cannot_tell_whether_all_is_as_it_was() {
    let (desk, words) = with_data_of_others();
    let test = || desk.json(&["test", "-p", "leaf"]);
    let wait = || desk.json(&["wait"]);
    assert_eq!(test()["verdict"], "provisional_pass");
    let confirmed = wait();
    assert_eq!((&confirmed["verdict"], &confirmed["may_commit"]), (&"confirmed_pass".into(), &true.into()));
    let status = desk.json(&["status"]);
    assert_eq!((&status["verdict"], &status["may_commit"]), (&"unanswered".into(), &false.into()), "{status}");
    assert!(status["why"].as_str().unwrap().contains("stock Rust answered"), "{status}");
    assert_eq!(test()["verdict"], "provisional_pass", "stock Rust has not said this, but an engine");
    assert_eq!(wait()["verdict"], "confirmed_pass");

    // Those files are not in the commit, so what stock Rust said about the ones that are in it is enough.
    let guard = desk.chispa(&["guard"]);
    assert!(guard.code == Some(0) && !guard.err.contains("Asking stock Rust"), "{}{}", guard.out, guard.err);

    std::fs::write(words, "later").unwrap();
    let changed = desk.chispa(&["wait"]);
    assert!(changed.code == Some(101) && changed.out.contains("uses_data"), "{}{}", changed.out, changed.err);
}

/// Stock Rust answers after a change that nobody sees. It is where somebody works too, but there it had passed, so this
/// looks like the fault of the copy. Then somebody takes the change back.
#[test]
fn what_failed_only_in_the_copy_does_not_stay_if_nobody_can_tell_whether_all_is_as_it_was() {
    let (desk, words) = with_data_of_others();
    // Whoever confirms behind has not read it yet.
    desk.close_gate();
    let test = || desk.json(&["test", "-p", "leaf"]);
    assert_eq!(test()["verdict"], "provisional_pass");
    fs::write(&words, "later").unwrap();
    desk.open_gate();
    let there = desk.json(&["wait"]);
    let only_there = &there["tests"]["failed_only_in_copy"][0]["name"];
    assert_eq!((&there["verdict"], only_there), (&"confirmed_fail".into(), &"uses_data".into()), "{there}");

    fs::write(&words, "hello").unwrap();
    let here = test();
    assert_eq!(here["verdict"], "confirmed_pass", "stock Rust has the last word, and says it here: {here}");
}

/// Somebody else may have begun before it changed.
#[test]
fn what_stock_rust_says_to_another_is_not_enough_if_nobody_can_tell_whether_all_is_as_it_was() {
    let (desk, words) = with_data_of_others();
    desk.project.write(
        "leaf/tests/outside.rs",
        "#[test]
fn uses_data() {
    let at = |name: &str| std::path::Path::new(\"../data/theirs\").join(name);
    let words = std::fs::read_to_string(at(\"words\")).unwrap();
    std::fs::write(at(\"read\"), \"\").unwrap();
    let started = std::time::Instant::now();
    while !at(\"go\").exists() && started.elapsed().as_secs() < 60 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(words, \"hello\");
}
",
    );
    let ask = ["test", "-p", "leaf", "--engine", "stock"];
    thread::scope(|scope| {
        let first = scope.spawn(|| desk.chispa(&ask).code);
        desk.until("it has read them", || words.with_file_name("read").exists());
        fs::write(&words, "later").unwrap();
        let mut second = desk.command("chispa").args(ask).stderr(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let (mut said, mut text) = (BufReader::new(second.stderr.take().unwrap()), String::new());
        while !text.contains("Finished") {
            assert!(said.read_line(&mut text).unwrap() > 0, "{text}");
        }
        fs::write(words.with_file_name("go"), "").unwrap();
        said.read_to_string(&mut text).unwrap();
        assert_eq!([first.join().unwrap(), second.wait().unwrap().code()], [Some(0), Some(101)], "{text}");
    });
}

#[test]
fn what_tests_leave_behind_makes_no_other_question() {
    let desk = with_data(
        "let log = \"../data/log\";\n    let before = std::fs::read_to_string(log).unwrap_or_default();\n    \
         std::fs::write(log, before + \"once more\\n\").unwrap();",
    );
    let test = || desk.chispa(&["test", "-p", "leaf"]);
    let first = test();
    assert!(first.code == Some(0) && !first.err.contains("Reused"), "{}{}", first.out, first.err);
    let second = test();
    assert!(second.err.contains("Reused the answer"), "{}{}", second.out, second.err);
    let waited = desk.chispa(&["wait"]);
    assert!(waited.code == Some(0) && waited.out.contains("CONFIRMED"), "{}{}", waited.out, waited.err);
    assert!(test().out.contains("CONFIRMED"));
}

/// What the tests of one command leave can decide how those of another one end.
#[test]
fn an_answer_is_not_repeated_once_another_command_has_left_something() {
    for (engine, is_confirmed) in [("quick", false), ("quick", true), ("stock", false)] {
        let desk = Desk::new();
        desk.has_a_test_that_leaves_something(false);
        let is = |code: i32, is_reused: bool| {
            let Said { code: ended, out, err } = desk.chispa(&["test", "-p", "leaf", "--engine", engine]);
            assert_eq!((ended, err.contains("Reused the answer")), (Some(code), is_reused), "{engine}: {out}{err}");
        };
        is(0, false);
        if is_confirmed {
            assert_eq!(desk.chispa(&["wait"]).code, Some(0));
        }
        is(0, true);
        assert_eq!(desk.chispa(&LEAVE).code, Some(0));
        is(101, false);
        assert_eq!(desk.chispa(&["wait"]).code, Some(101));
        // All is as it was the first time.
        fs::remove_file(desk.project.root().join("made")).unwrap();
        is(0, true);
    }
}

/// Without that file it fails, and in the other worktree it is not there. Neither of the two hears what is only true in
/// the other one.
#[test]
fn what_was_left_in_one_worktree_says_nothing_about_another() {
    let desk = Desk::new();
    desk.has_a_test_that_leaves_something(true);
    let there = desk.home.path().join("there");
    assert!(desk.git(&["worktree", "add", "-q", there.to_str().unwrap()]).status.success());
    assert_eq!(desk.chispa(&LEAVE).code, Some(0));
    let both = [(desk.project.root(), 0), (&there, 101)];
    let is = |dir: &Path, args: &[&str], code: i32| {
        let said = desk.chispa_in(dir, args);
        assert_eq!(said.code, Some(code), "{args:?} in {}: {}{}", dir.display(), said.out, said.err);
        said
    };
    for (dir, code) in both {
        assert!(!is(dir, &["test", "--workspace"], code).err.contains("Reused the answer"));
        is(dir, &["wait"], code);
    }
    for (dir, code) in [both, both].concat() {
        let word = if code == 0 { "CONFIRMED  passed" } else { "CONFIRMED  failed" };
        assert!(is(dir, &["status"], 0).out.contains(word));
        is(dir, &["wait"], code);
        is(dir, &["guard"], i32::from(code != 0));
    }
}

/// The first of these saves a file that was not there, as a person can do at any moment. With that file it fails.
#[test]
fn what_is_new_while_the_tests_run_is_not_missed() {
    for engine in ["quick", "stock"] {
        let desk = with_data(
            "let is_new = !std::path::Path::new(\"../data/env\").exists();\n    \
             std::fs::write(\"../data/env\", \"\").unwrap();\n    assert!(is_new);",
        );
        let is = |args: &[&str], code: i32| {
            let Said { code: ended, out, err } = desk.chispa(args);
            assert!(ended == Some(code) && !err.contains("Reused the answer"), "{engine}, {args:?}: {out}{err}");
        };
        let test = ["test", "-p", "leaf", "--engine", engine];
        is(&test, 0);
        if engine == "quick" {
            is(&["wait"], 101);
        }
        is(&test, 101);
    }
}

/// A server writes in its log the first time, and the second one somebody saves a file that stock Rust reads. When they
/// take that back, nobody has asked about it as it was.
#[test]
fn what_somebody_saves_when_it_runs_for_the_second_time_is_not_missed() {
    let (desk, _) = counting(
        "match runs.len() {
            0 => std::fs::write(\"../log\", \"1\").unwrap(),
            1 => std::fs::write(\"../.env\", \"new\").unwrap(),
            _ => {}
        }
        assert_eq!(std::fs::read_to_string(\"../.env\").unwrap(), \"new\");",
    );
    for (file, text) in [(".gitignore", "/target\n/log\n/.env\n"), ("log", "0"), (".env", "old")] {
        desk.project.write(file, text);
    }
    let ask = || desk.chispa(&["test", "-p", "leaf", "--engine", "stock"]);
    let Said { code, out, err } = ask();
    assert!(code == Some(0) && err.contains("Starting again"), "{out}{err}");
    assert!(err.contains("read it before or after: .env"), "{err}");
    desk.project.write(".env", "old");
    assert_eq!(desk.json(&["status"])["verdict"], "unanswered");
    let Said { code, out, err } = ask();
    assert!(code == Some(101) && !err.contains("Reused the answer"), "{out}{err}");
}

/// The second time it leaves something and fails. Whoever asks the same meanwhile hears that, though there is an answer
/// about the time when nothing was left.
#[test]
fn whoever_reads_along_does_not_hear_an_older_answer() {
    let (desk, runs) = counting(
        "if !runs.is_empty() {
            let (go, started) = (std::path::Path::new(file).with_file_name(\"go\"), std::time::Instant::now());
            while !go.exists() && started.elapsed().as_secs() < 60 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            std::fs::write(\"../made\", \"\").unwrap();
            panic!();
        }",
    );
    desk.project.write(".gitignore", "/target\n/made\n");
    let ask = ["test", "-p", "leaf", "--again"];
    assert_eq!(desk.chispa(&ask).code, Some(0));
    thread::scope(|scope| {
        let first = scope.spawn(|| desk.chispa(&ask).code);
        desk.until("it runs again", || fs::read_to_string(&runs).is_ok_and(|it| it.len() > 1));
        let mut second = desk.command("chispa").args(ask).stderr(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let (mut said, mut text) = (BufReader::new(second.stderr.take().unwrap()), String::new());
        while !text.contains("Finished") {
            assert!(said.read_line(&mut text).unwrap() > 0, "{text}");
        }
        fs::write(runs.with_file_name("go"), "").unwrap();
        said.read_to_string(&mut text).unwrap();
        assert_eq!([first.join().unwrap(), second.wait().unwrap().code()], [Some(101); 2], "{text}");
    });
    assert_eq!(fs::read_to_string(runs).unwrap(), "xxx", "what fails is tried again, and nobody else ran it");
}

/// The first one may have begun before there was a reason to run it again, or go by what a test said then.
#[test]
fn whoever_wants_it_to_run_again_does_not_read_along_with_somebody_who_does_not() {
    let (desk, runs) = counting(
        "let (go, started) = (std::path::Path::new(file).with_file_name(\"go\"), std::time::Instant::now());
        while !go.exists() && started.elapsed().as_secs() < 60 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }",
    );
    let ask = ["test", "-p", "leaf", "--engine", "stock"];
    let has_run = |times: &str| desk.until("it runs", || fs::read_to_string(&runs).is_ok_and(|it| it == times));
    thread::scope(|scope| {
        let first = scope.spawn(|| desk.chispa(&ask).code);
        has_run("x");
        let second = scope.spawn(|| desk.chispa(&[&ask[..], &["--again"]].concat()).code);
        has_run("xx");
        fs::write(runs.with_file_name("go"), "").unwrap();
        assert_eq!([first, second].map(|it| it.join().unwrap()), [Some(0); 2]);
    });
}

/// The test does what a person can do at any moment.
#[test]
fn what_somebody_saves_while_the_tests_run_is_not_missed() {
    let desk = with_data(
        "let words = std::fs::read_to_string(\"../data/words\").unwrap();\n    \
         std::fs::write(\"../data/words\", \"bye\").unwrap();\n    assert_eq!(words, \"hello\");",
    );
    let Said { code, out, err } = desk.chispa(&["test", "-p", "leaf"]);
    assert!(err.contains("Starting again") && err.contains("data/words"), "{out}{err}");
    assert_eq!(code, Some(101), "{out}{err}");
}

/// A project with a test that leaves a mark in a `file` each time that it runs here and then does this. In a copy it
/// does nothing.
fn counting(code: &str) -> (Desk, PathBuf) {
    let desk = Desk::new();
    let (root, runs) = (desk.project.root(), desk.home.path().join("runs"));
    let test = format!(
        "#[test]
fn says_that_it_runs() {{
    if std::env::current_dir().unwrap().starts_with({root:?}) {{
        let file = {runs:?};
        let runs = std::fs::read_to_string(file).unwrap_or_default();
        std::fs::write(file, format!(\"{{runs}}x\")).unwrap();
        {code}
    }}
}}
"
    );
    desk.project.write("leaf/tests/outside.rs", &test);
    (desk, runs)
}

const COMES_AND_GOES: &str =
    "std::fs::write(\"../for-a-moment\", \"\").unwrap(); std::fs::remove_file(\"../for-a-moment\").unwrap();";

/// Asks stock Rust in the project itself, and says how often the test has run and what whoever asked has read.
fn ask_stock(desk: &Desk, runs: &Path) -> (usize, String) {
    _ = fs::remove_file(runs);
    let Said { code, out, err } = desk.chispa(&["test", "-p", "leaf", "--engine", "stock", "--again"]);
    assert!(code == Some(0) && out.contains("CONFIRMED"), "{out}{err}");
    (fs::read_to_string(runs).unwrap().len(), err)
}

/// Cargo has not built anything there, and the directory where it does is something new next to the source.
#[test]
fn a_new_worktree_runs_its_tests_once() {
    let (desk, runs) = counting("");
    assert!(!desk.project.root().join("target").exists());
    let (count, err) = ask_stock(&desk, &runs);
    assert!(count == 1 && !err.contains("Starting again"), "{count} times: {err}");
    assert!(desk.project.root().join("target/debug").is_dir(), "it has built there");
}

/// Nobody confirms in a copy what stock Rust says here, so it has to see that something was there for a moment, also
/// when Cargo has not built there before.
#[test]
fn what_comes_and_goes_next_to_a_new_target_is_seen() {
    let (desk, runs) = counting(&format!("if runs.is_empty() {{ {COMES_AND_GOES} }}"));
    let (count, err) = ask_stock(&desk, &runs);
    assert!(count == 2 && err.matches("Starting again").count() == 1, "{count} times: {err}");
}

/// Whether that was of any interest, nobody can tell. If it happens each time it is a habit of the tests, and there is
/// an answer all the same.
#[test]
fn a_test_that_makes_something_and_removes_it_gets_its_answer() {
    let (desk, runs) = counting(COMES_AND_GOES);
    let Said { code, out, err } = desk.chispa(&["test", "-p", "leaf"]);
    assert!(code == Some(0) && !err.contains("Starting again"), "stock Rust confirms this: {out}{err}");
    assert_eq!(fs::read_to_string(&runs).unwrap().len(), 1);
    for _ in 0..2 {
        let (count, err) = ask_stock(&desk, &runs);
        assert!(count == 2 && err.matches("Starting again").count() == 1, "{count} times: {err}");
    }
}

/// Some tests generate code, and write it where it was.
#[test]
fn a_test_that_writes_the_source_again_makes_an_engine_begin_twice_only_once() {
    let (desk, runs) = counting("std::fs::write(\"src/lib.rs\", std::fs::read(\"src/lib.rs\").unwrap()).unwrap();");
    let starts = |args: &[&str]| {
        let Said { code, out, err } = desk.chispa(&[&["test", "-p", "leaf"], args].concat());
        assert!(code == Some(0) && out.contains("PROVISIONAL"), "{out}{err}");
        1 + err.matches("Starting again").count()
    };
    assert_eq!([starts(&[]), starts(&["--again"]), starts(&["--again"])], [2, 1, 1]);
    desk.project.write("leaf/tests/other.rs", "#[test]\nfn passes() {}\n");
    assert_eq!(starts(&[]), 1, "it is so for the next source too");
    // Nobody confirms in a copy what stock Rust says here.
    let (count, err) = ask_stock(&desk, &runs);
    assert!(count == 2 && err.matches("Starting again").count() == 1, "{count} times: {err}");
}

/// Another terminal, or an agent with another `PATH`.
#[test]
fn whoever_waits_with_something_else_around_hears_what_it_is() {
    let desk = Desk::new();
    let other = desk.home.path().join("other");
    fs::create_dir(&other).unwrap();
    std::os::unix::fs::symlink("/usr/bin/true", other.join("cmake")).unwrap();
    let path = |command: &Command| command.get_envs().find(|it| it.0 == "PATH").unwrap().1.unwrap().to_owned();
    let run = |words: &[&str], is_there: bool| {
        let mut command = desk.command("chispa");
        if is_there {
            command.env("DATABASE_URL", "postgres://hunter2");
        } else {
            let path = path(&command);
            command.env("PATH", format!("{}:{}", other.display(), path.display()));
        }
        let output = command.args(words).output().unwrap();
        let text = |it: Vec<u8>| String::from_utf8(it).unwrap();
        Said { code: output.status.code(), out: text(output.stdout), err: text(output.stderr) }
    };
    assert!(run(&["wait"], true).out.contains("nobody has asked about this source yet"));
    assert_eq!(run(&["test", "-p", "leaf"], true).code, Some(0));
    for (command, code) in [("wait", 2), ("status", 0), ("explain", 0)] {
        let Said { code: ended, out, err } = run(&[command], false);
        assert!(ended == Some(code) && out.contains(": DATABASE_URL, cmake. "), "{command}: {out}{err}");
        assert!(out.contains("wait where they asked") && !out.contains("hunter2"), "{command}: {out}");
    }
    assert_eq!(run(&["wait"], true).code, Some(0));
    desk.project.write("leaf/notes.txt", "another source");
    assert!(run(&["wait"], false).out.contains("nobody has asked about this source yet"));

    // If that cannot be written down, there is an answer all the same.
    let around = desk.of_worktree("around");
    fs::remove_file(&around).unwrap();
    fs::create_dir(&around).unwrap();
    let Said { code, out, err } = run(&["test", "-p", "leaf"], true);
    assert!(code == Some(0) && out.contains("PROVISIONAL  passed"), "{out}{err}");
    assert!(err.contains("warning: in another terminal nobody will hear"), "{err}");
}

/// On a machine that is very busy the system may not let us open one more file. Then we do not know what the source is,
/// and that is an error. The same source with another name would be a question that nobody has asked.
#[test]
fn whoever_cannot_look_well_gives_no_other_name() {
    let desk = Desk::new();
    let outside = desk.home.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("shared"), "1").unwrap();
    for (file, text) in [
        (".gitignore", "/target\n/.env\n/data\n/linked\n"),
        ("leaf/.gitignore", "*.log\n"),
        ("leaf/.gitattributes", "*.txt text\n"),
        (".cargo/config.toml", "[env]\nONE = \"1\"\n"),
        ("leaf/one.log", "1"),
        ("data/deep/one", "1"),
        (".env", "PORT=1"),
    ] {
        desk.project.write(file, text);
    }
    std::os::unix::fs::symlink(outside.join("shared"), desk.project.root().join("linked")).unwrap();
    assert_eq!(desk.chispa(&["check"]).code, Some(0));
    let look = |most: &str| {
        let line = format!("ulimit -n {most} && exec chispa status --json");
        let output = desk.command("/bin/sh").args(["-c", &line]).output().unwrap();
        let said = serde_json::from_slice::<Value>(&output.stdout).ok()?;
        eprintln!("With {most} files: {said}");
        said.get("snapshot").map(|it| (it.clone(), said["environment"].clone(), said["verdict"].clone()))
    };
    let usual = look("256").unwrap();
    assert_eq!(usual.2, "confirmed_pass");
    let said: Vec<_> = (3..64).map(|most| (most, look(&most.to_string()))).collect();
    let others: Vec<_> = said.iter().filter(|it| it.1.as_ref().is_some_and(|it| *it != usual)).collect();
    assert!(others.is_empty(), "it is {usual:?}, and with so few files it was {others:?}");
    let errors = said.iter().filter(|it| it.1.is_none()).count();
    assert!(errors > 0 && errors < said.len(), "{errors} of {} could not look, so this tries nothing", said.len());
}

/// On Linux threads count as processes, and whoever gets none ends with a panic. That has the code of tests that fail.
#[test]
fn something_of_ours_that_breaks_is_no_test_that_fails() {
    let desk = Desk::new();
    let output = desk.command("bash").args(["-c", "ulimit -u 1 && exec chispa status --json"]).output().unwrap();
    let (code, err) = (output.status.code(), String::from_utf8_lossy(&output.stderr));
    let said: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| panic!("{code:?} {error}: {err}"));
    // The administrator has no limits.
    let has_no_limits = said["snapshot"].is_string();
    assert!(has_no_limits || code == Some(2) && said["error"].is_string(), "{code:?} {said} {err}");
}

/// Nobody can say anything about a source that is another one each time, stock Rust neither.
#[test]
fn whoever_has_a_test_that_always_changes_the_source_hears_what_to_do() {
    let desk = Desk::new();
    let code = "#[test]\nfn writes_the_time() {\n    \
                std::fs::write(\"log\", format!(\"{:?}\", std::time::SystemTime::now())).unwrap();\n}\n";
    desk.project.write("leaf/tests/outside.rs", code);
    let test = || desk.chispa(&["test", "-p", "leaf"]);
    let Said { code, out, err } = test();
    assert!(code == Some(2) && out.contains("CANNOT TELL") && out.contains("leaf/log"), "{out}{err}");
    assert!(out.contains("where Git ignores it") && out.contains("Ask again"), "{out}");
    desk.project.write(".gitignore", "/target\n/leaf/log\n");
    let Said { code, out, err } = test();
    assert!(code == Some(0) && out.contains("PROVISIONAL"), "{out}{err}");
}

/// A server with its log, or the data that it keeps.
#[test]
fn what_never_stays_still_makes_no_other_question() {
    let desk = with_data("assert!(!std::fs::read_to_string(\"../data/words\").unwrap().contains(\"bye\"));");
    let is_over = AtomicBool::new(false);
    // One line more each time. If the file were written again as a whole, it would be empty for a moment, and whoever
    // looked twice in such a moment would see the same.
    let mut log = fs::File::create(desk.project.root().join("data/log")).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for count in 0.. {
                writeln!(log, "{count}").unwrap();
                std::thread::sleep(Duration::from_millis(5));
                if is_over.load(Ordering::Relaxed) {
                    return;
                }
            }
        });
        let said = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let asked = desk.chispa(&["test", "-p", "leaf"]);
            assert_eq!(asked.code, Some(0), "{}{}", asked.out, asked.err);
            let waited = desk.chispa(&["wait"]);
            assert!(waited.code == Some(0) && waited.out.contains("CONFIRMED"), "{}{}", waited.out, waited.err);
            let again = desk.chispa(&["test", "-p", "leaf"]);
            assert!(again.err.contains("Reused the answer"), "{}{}", again.out, again.err);
            // What never stays still is remembered there. If nobody can read that now, it is an error and no question.
            let (memory, away) = (desk.of_worktree("surroundings"), desk.home.path().join("away"));
            fs::rename(&memory, &away).unwrap();
            fs::create_dir(&memory).unwrap();
            let status = desk.chispa(&["status"]);
            assert!(status.code == Some(2) && status.err.contains("surroundings: "), "{}{}", status.out, status.err);
            fs::remove_dir(&memory).unwrap();
            fs::rename(&away, &memory).unwrap();
            // What was still until now counts all the same.
            desk.project.write("data/words", "bye");
            let waited = desk.chispa(&["wait"]);
            assert_eq!(waited.code, Some(2), "{}{}", waited.out, waited.err);
            assert!(waited.out.contains("Not the same here: what Git ignores."), "{}", waited.out);
            assert_eq!(desk.chispa(&["test", "-p", "leaf"]).code, Some(101));
        }));
        is_over.store(true, Ordering::Relaxed);
        said.unwrap_or_else(|why| std::panic::resume_unwind(why));
    });
}

/// Cargo writes its lock file before it compiles anything, and with other versions the source is another one.
#[test]
fn a_new_version_does_not_run_the_tests_twice() {
    let desk = Desk::new();
    let (root, log) = (desk.project.root(), desk.home.path().join("log"));
    // Stock Rust runs it too, in a copy.
    let test = format!(
        "#[test]
fn says_that_it_runs() {{
    if std::env::current_dir().unwrap().starts_with({root:?}) {{
        let log = std::fs::read_to_string({log:?}).unwrap_or_default();
        std::fs::write({log:?}, log + \"once\\n\").unwrap();
    }}
}}
"
    );
    desk.project.write("leaf/tests/outside.rs", &test);
    let manifest = fs::read_to_string(root.join("leaf/Cargo.toml")).unwrap();
    let runs_once = |version: &str| {
        desk.project.write("leaf/Cargo.toml", &manifest.replace("0.1.0", version));
        _ = fs::remove_file(&log);
        let Said { code, out, err } = desk.chispa(&["test", "-p", "leaf"]);
        assert!(code == Some(0) && out.contains("PROVISIONAL"), "{out}{err}");
        assert!(err.contains("Starting again") && err.contains("Cargo.lock"), "{out}{err}");
        assert_eq!(fs::read_to_string(&log).unwrap(), "once\n", "{out}{err}");
    };
    runs_once("0.2.0");
    // As in many libraries, in a worktree where nobody has built.
    desk.project.write(".gitignore", "/target\nCargo.lock\n");
    assert!(desk.git(&["rm", "-q", "--cached", "Cargo.lock"]).status.success());
    fs::remove_file(root.join("Cargo.lock")).unwrap();
    runs_once("0.3.0");
}

/// Somebody adds a dependency and a test, and the test leaves what it saw for the next time, as those with snapshots
/// do.
#[test]
fn a_new_version_and_a_new_file_are_not_too_many_changes() {
    let desk = Desk::new();
    let manifest = fs::read_to_string(desk.project.root().join("leaf/Cargo.toml")).unwrap();
    desk.project.write("leaf/Cargo.toml", &manifest.replace("0.1.0", "0.2.0"));
    let test = "#[test]\nfn leaves_a_file() {\n    std::fs::write(\"seen\", \"always this\").unwrap();\n}\n";
    desk.project.write("leaf/tests/outside.rs", test);
    let Said { code, out, err } = desk.chispa(&["test", "-p", "leaf"]);
    assert!(err.contains("Cargo.lock") && err.contains("leaf/seen"), "{out}{err}");
    assert!(code == Some(0) && out.contains("PROVISIONAL"), "{out}{err}");
}

#[test]
fn a_command_about_other_files_is_for_plain_cargo() {
    let desk = Desk::new();
    let manifest = |of: &Project| of.root().join("Cargo.toml").display().to_string();
    // As agents write it. In the copy for stock Rust, that would be the original.
    let ours = desk.json(&["test", "--engine", "stock", manifest_option(), &manifest(&desk.project)]);
    assert_eq!((&ours["verdict"], &ours["command"]["args"][2]), (&"confirmed_pass".into(), &"Cargo.toml".into()));

    let other = Project::new().unwrap();
    let ask = || desk.chispa(&["test", "--manifest-path", &manifest(&other)]);
    let said = ask();
    assert!(said.code == Some(0) && said.err.contains("nobody will confirm it"), "{}", said.err);
    other.write("leaf/src/lib.rs", &LEAF.replace("a + b", "a"));
    assert_eq!(ask().code, Some(101), "it is not the same any more, and nothing here says so");
}

/// Where there is none, Cargo takes the first project that it finds above. Nothing that we know says when that changes.
#[test]
fn a_project_above_the_repository_is_for_plain_cargo() {
    let desk = Desk::new();
    let repository = desk.home.path().join("repository");
    fs::create_dir(&repository).unwrap();
    assert!(desk.command("git").args(["init", "-q"]).current_dir(&repository).status().unwrap().success());
    fs::write(repository.join("notes.txt"), "no Rust here").unwrap();
    let ask = || desk.chispa_in(&repository, &["test"]);
    desk.has_a_project_at_home("#[test]\nfn passes() {}\n");
    let said = ask();
    assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
    assert!(said.err.contains("no Cargo.toml") && said.err.contains("nobody will confirm it"), "{}", said.err);
    desk.has_a_project_at_home("#[test]\nfn fails() {\n    panic!();\n}\n");
    assert_eq!(ask().code, Some(101), "it is not the same any more, and nothing here says so");
}

#[test]
fn a_check_is_already_the_answer_of_stock_rust() {
    let desk = Desk::new();
    let Said { code, out, err: _ } = desk.chispa(&["check"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("CONFIRMED") && !out.contains("PROVISIONAL"), "{out}");
}

/// Somebody keeps a copy, edits, asks, and moves the copy back to its place. Cargo goes by dates and finds nothing to
/// do, but what stock Rust says here is believed in every worktree with the same source.
#[test]
fn stock_rust_sees_a_source_that_comes_back_with_an_older_date() {
    let desk = Desk::new();
    let copy = desk.home.path().join("copy");
    for (question, broken) in [(&["test", "-p", "leaf", "--engine", "stock"][..], "a"), (&["check"], "a + \"\"")] {
        fs::write(&copy, LEAF.replace("a + b", broken)).unwrap();
        desk.is_right();
        assert_eq!(desk.chispa(question).code, Some(0), "{question:?}");
        fs::rename(&copy, desk.project.root().join("leaf/src/lib.rs")).unwrap();
        let Said { code, out, err } = desk.chispa(question);
        assert!(code == Some(101) && out.contains("CONFIRMED"), "{question:?}: {out}{err}");
    }
}

/// Another Cargo that checks the project with these arguments, as an editor may at that moment. It has read the source
/// of `leaf`, and ends once this file is there, or after a minute.
fn another_cargo(desk: &Desk, args: &[&str]) -> (Child, PathBuf) {
    let [read, go] = ["read", "go"].map(|it| desk.home.path().join(it));
    let slow = format!(
        "#!/bin/sh\n\"$@\"\ncode=$?\ncase \"$*\" in *'--crate-name leaf '*)\n    touch '{}'\n    \
         for _ in $(seq 600); do [ -e '{}' ] && break; sleep 0.1; done;;\nesac\nexit $code\n",
        read.display(),
        go.display()
    );
    desk.add_program("slow", &slow);
    let mut other = desk.command("cargo");
    other.arg("check").args(args).env("RUSTC_WRAPPER", desk.home.path().join("bin/slow")).stderr(Stdio::null());
    let other = other.spawn().unwrap();
    desk.until("rustc has read the source", || read.exists());
    (other, go)
}

/// What that one makes has read the source of before.
#[test]
fn stock_rust_does_not_take_what_another_cargo_was_making_when_an_older_source_came() {
    let desk = Desk::new();
    let copy = desk.home.path().join("copy");
    fs::write(&copy, LEAF.replace("a + b", "a + \"\"")).unwrap();
    desk.is_right();
    let (mut other, go) = another_cargo(&desk, &[]);
    fs::rename(&copy, desk.project.root().join("leaf/src/lib.rs")).unwrap();
    let Said { code, out, err } = thread::scope(|scope| {
        let ours = scope.spawn(|| desk.chispa(&["check"]));
        // Until then it can look at what there is.
        thread::sleep(Duration::from_secs(2));
        fs::write(&go, "").unwrap();
        ours.join().unwrap()
    });
    assert!(other.wait().unwrap().success());
    assert!(code == Some(101) && out.contains("CONFIRMED"), "{out}{err}");
}

/// Neither does Cargo, and that one may need many minutes. What it makes is looked at when somebody asks about it.
#[test]
fn stock_rust_does_not_wait_for_who_builds_for_another_profile() {
    let desk = Desk::new();
    let copy = desk.home.path().join("copy");
    fs::write(&copy, LEAF.replace("a + b", "a + \"\"")).unwrap();
    let ask = |args: &[&str]| desk.chispa(&[&["check"][..], args].concat());
    let release = ["--release"];
    assert_eq!([ask(&[]).code, ask(&release).code], [Some(0); 2]);
    desk.project.write("leaf/src/lib.rs", &format!("{LEAF}// Now there is something to do.\n"));
    let (mut other, go) = another_cargo(&desk, &release);
    fs::rename(&copy, desk.project.root().join("leaf/src/lib.rs")).unwrap();
    assert_eq!(ask(&[]).code, Some(101));
    assert!(other.try_wait().unwrap().is_none(), "it has waited for that one");
    fs::write(&go, "").unwrap();
    assert!(other.wait().unwrap().success());
    let Said { code, out, err } = ask(&release);
    assert!(code == Some(101) && out.contains("CONFIRMED"), "{out}{err}");
}

/// Such a file can be in no package, or in another one than what was made with it.
#[test]
fn stock_rust_sees_a_file_with_an_older_date_wherever_it_is() {
    let desk = Desk::new();
    let copy = desk.home.path().join("copy");
    let script = "fn main() {\n    let words = std::fs::read_to_string(\"../shared/words.txt\").unwrap();\n    \
                  println!(\"cargo:rustc-env=WORDS={words}\\ncargo:rerun-if-changed=../shared/words.txt\");\n}\n";
    desk.project.write("leaf/build.rs", script);
    let files = [
        ("shared/words.txt", "env!(\"WORDS\")"),
        ("words.txt", "include_str!(\"../../words.txt\")"),
        ("plain/words.txt", "include_str!(\"../../plain/words.txt\")"),
    ];
    // Git can ignore them too. What was made has them inside all the same, and they are in the name of the answer.
    for (at, (file, words)) in files.into_iter().chain(files).enumerate() {
        if at == files.len() {
            desk.project.write(".gitignore", "/target\nwords.txt\n");
        }
        fs::write(&copy, "wrong").unwrap();
        desk.project.write(file, "right");
        let test = format!("#[test]\nfn reads() {{\n    assert_eq!({words}, \"right\");\n}}\n");
        desk.project.write("leaf/tests/reads.rs", &test);
        let ask = || desk.chispa(&["test", "-p", "leaf", "--test", "reads", "--engine", "stock"]);
        let Said { code, out, err } = ask();
        assert_eq!(code, Some(0), "{file}: {out}{err}");
        fs::rename(&copy, desk.project.root().join(file)).unwrap();
        let Said { code, out, err } = ask();
        assert!(code == Some(101) && out.contains("CONFIRMED"), "{file}: {out}{err}");
        desk.project.write(file, "right");
    }
}

/// A command can name another project than the one where somebody is, or have this one built somewhere else.
#[test]
fn stock_rust_looks_at_what_there_is_where_a_command_builds() {
    let desk = Desk::new();
    desk.project.write(".gitignore", "target\n");
    desk.project.write("other/Cargo.toml", "[package]\nname = \"other\"\nedition = \"2021\"\n\n[workspace]\n");
    let words = "#[test]\nfn passes() {}\n";
    desk.project.write("other/src/words.rs", words);
    let (top, other) = (desk.project.root().to_path_buf(), desk.project.root().join("other"));
    let ways = [
        (&top, ["--manifest-path=other/Cargo.toml", "--engine=stock"]),
        (&other, ["--config=build.target-dir='../target/there'", "--engine=stock"]),
        // Here stock Rust only answers in the copy.
        (&top, ["--manifest-path=other/Cargo.toml", "--lib"]),
    ];
    for (at, (dir, args)) in ways.into_iter().enumerate() {
        // Nobody has answered this before.
        desk.project.write("other/src/lib.rs", &format!("mod words;\n// {at}\n"));
        let ask = || {
            desk.chispa_in(dir, &[&["test"][..], &args].concat());
            desk.chispa_in(dir, &["wait"]).code
        };
        assert_eq!(ask(), Some(0), "{args:?}");
        // A module cannot have two files, and Cargo does not see that one comes.
        desk.project.write("other/src/words/mod.rs", words);
        assert_eq!(ask(), Some(101), "{args:?}");
        fs::remove_dir_all(other.join("src/words")).unwrap();
    }
}

/// Until 1.86 Cargo does not see all of these. We have it build again with every version.
#[test]
fn stock_rust_builds_again_if_cargo_gives_it_other_variables() {
    let desk = Desk::new();
    let builds_with = |settings: &str| {
        desk.project.write(".cargo/config.toml", settings);
        let Said { code, out, err } = desk.chispa(&["test", "-p", "leaf", "--engine", "stock"]);
        assert_eq!(code, Some(0), "{settings}: {out}{err}");
        err.contains("Compiling leaf")
    };
    let (level, others) = (|it: u8| format!("[env]\nLEVEL = \"{it}\"\n"), "[alias]\nb = \"build\"\n");
    assert!(builds_with(&level(1)), "nobody has built anything");
    assert!(!builds_with(&(level(1) + others)), "the variables are the same");
    assert!(builds_with(&level(2)));
    assert!(builds_with(others), "now there are none");
}

/// What is in a folder keeps all its dates when somebody moves it.
#[test]
fn stock_rust_sees_a_folder_that_somebody_moves_back() {
    let desk = Desk::new();
    let (folder, source) = (desk.home.path().join("src"), desk.project.root().join("leaf/src"));
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("lib.rs"), LEAF.replace("a + b", "a")).unwrap();
    let ask = || desk.chispa(&["test", "-p", "leaf", "--engine", "stock"]);
    assert_eq!(ask().code, Some(0));
    fs::rename(&source, desk.home.path().join("right")).unwrap();
    fs::rename(&folder, &source).unwrap();
    let Said { code, out, err } = ask();
    assert!(code == Some(101) && out.contains("CONFIRMED"), "{out}{err}");
}

/// Cargo finds nothing to do there, and the programs still look at the files of the first place.
#[test]
fn a_project_that_somebody_copies_with_all_that_was_built_is_tested_where_it_is() {
    for (first, then) in [("cargo", "stock"), ("stock", "stock"), ("quick", "quick")] {
        let desk = Desk::new();
        let reads = "#[test]\nfn reads() {\n    let file = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/data.txt\");\n    \
                     assert_eq!(std::fs::read_to_string(file).unwrap(), \"right\");\n}\n";
        desk.project.write("leaf/tests/reads.rs", reads);
        desk.project.write("leaf/data.txt", "right");
        let words = ["test", "-p", "leaf", "--test", "reads"];
        let ask = |dir: &Path, who: &str| match who {
            "cargo" => desk.command("cargo").args(words).current_dir(dir).output().unwrap().status.code(),
            _ => desk.chispa_in(dir, &[&words[..], &["--engine", who]].concat()).code,
        };
        assert_eq!(ask(desk.project.root(), first), Some(0), "{first}");
        let copy = desk.home.path().join("copy");
        assert!(Command::new("cp").arg("-a").args([desk.project.root(), &copy]).status().unwrap().success());
        fs::write(copy.join("leaf/data.txt"), "wrong").unwrap();
        assert_eq!(ask(&copy, then), Some(101), "{first}, and {then} in the copy");
        let again = desk.chispa_in(&copy, &[&words[..], &["--engine", then, "--again"]].concat());
        assert!(!again.err.contains("Compiling"), "that is only once: {}", again.err);
        assert_eq!(ask(desk.project.root(), then), Some(0), "{first}, and {then} where it was");
    }
}

/// What we remember of the first place is right again, and what was built in between is of the other one.
#[test]
fn a_project_that_somebody_moves_and_moves_back_is_tested_where_it_is() {
    for engine in ["stock", "quick"] {
        let desk = Desk::new();
        let reads = "#[test]\nfn reads() {\n    let file = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/data.txt\");\n    \
                     assert_eq!(std::fs::read_to_string(file).unwrap(), \"right\");\n}\n";
        desk.project.write("leaf/tests/reads.rs", reads);
        desk.project.write("leaf/data.txt", "right");
        let (here, away) = (desk.project.root(), desk.home.path().join("away"));
        let ask = |dir: &Path| {
            let said = desk.chispa_in(dir, &["test", "-p", "leaf", "--test", "reads", "--again", "--engine", engine]);
            assert_eq!(said.code, Some(0), "{engine}, in {}: {}{}", dir.display(), said.out, said.err);
        };
        ask(here);
        fs::rename(here, &away).unwrap();
        ask(&away);
        fs::rename(&away, here).unwrap();
        ask(here);
    }
}

/// As with `CARGO_TARGET_DIR` for all of them. Cargo gives what it builds the same names there.
#[test]
fn stock_rust_does_not_run_what_another_worktree_has_built_in_a_shared_directory() {
    let (desk, other) = (Desk::new(), Desk::new());
    let shared = desk.home.path().join("shared");
    let ask = |desk: &Desk, program: &str| {
        let engine = if program == "chispa" { &["--again", "--engine", "stock"][..] } else { &[] };
        let mut command = desk.command(program);
        command.args(["test", "-p", "leaf"]).args(engine).env("CARGO_TARGET_DIR", &shared).output().unwrap()
    };
    other.breaks();
    assert_eq!(ask(&desk, "chispa").status.code(), Some(0));
    assert_eq!(ask(&desk, "cargo").status.code(), Some(0), "and this one builds in the shared one, after both sources");
    let said = ask(&other, "chispa");
    let out = String::from_utf8(said.stdout).unwrap();
    assert!(said.status.code() == Some(101) && out.contains("CONFIRMED"), "{out}");
    // With a new date it is built there, and Cargo would run that program for this one.
    other.breaks();
    assert_eq!(ask(&other, "cargo").status.code(), Some(101));
    let again = ask(&desk, "chispa");
    let err = String::from_utf8(again.stderr).unwrap();
    assert_eq!(again.status.code(), Some(0), "{err}");
    assert!(!err.contains("Compiling"), "whoever builds in between costs nothing: {err}");
}

/// Cargo only looks at what rustc has read, and nobody has read the second one. The first one can be a link.
#[test]
fn a_module_with_two_files_is_an_error_for_everybody() {
    for (engine, is_link) in [("stock", false), ("quick", false), ("quick", true)] {
        let desk = Desk::new();
        desk.project.write("leaf/src/lib.rs", &format!("mod inner;\n{LEAF}"));
        if is_link {
            desk.project.write("leaf/shared/inner.rs", "");
            symlink("../shared/inner.rs", desk.project.root().join("leaf/src/inner.rs")).unwrap();
        } else {
            desk.project.write("leaf/src/inner.rs", "");
        }
        let ask = || desk.chispa(&["test", "-p", "leaf", "--engine", engine]).code;
        let wait = || desk.chispa(&["wait"]);
        assert_eq!((ask(), wait().code), (Some(0), Some(0)), "{engine}");
        desk.project.write("leaf/src/inner/mod.rs", "");
        assert_eq!(ask(), Some(101), "{engine}, and a link: {is_link}");
        let Said { code, out, err } = wait();
        assert!(code == Some(101) && out.contains("CONFIRMED"), "{engine}: {out}{err}");
        fs::remove_file(desk.project.root().join("leaf/src/inner/mod.rs")).unwrap();
        assert_eq!((ask(), wait().code), (Some(0), Some(0)), "{engine}, and it is gone");
    }
}

/// What the first one makes of one file comes later than the second file, and then nobody could tell.
#[test]
fn a_module_that_gets_a_second_file_while_somebody_builds_is_an_error_for_both() {
    let desk = Desk::new();
    let [hold, held] = ["hold", "held"].map(|it| desk.home.path().join(it));
    let package = |name: &str| format!("[package]\nname = {name:?}\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    desk.project.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\", \"mac\"]\nresolver = \"3\"\n");
    let manifest = format!("{}\n[dependencies]\nmac.path = \"../mac\"\n", package("leaf"));
    desk.project.write("leaf/Cargo.toml", &manifest);
    desk.project.write("mac/Cargo.toml", &format!("{}\n[lib]\nproc-macro = true\n", package("mac")));
    let mac = format!(
        "#[proc_macro]
pub fn wait(_: proc_macro::TokenStream) -> proc_macro::TokenStream {{
    let began = std::time::Instant::now();
    while std::path::Path::new({hold:?}).exists() && began.elapsed().as_secs() < 60 {{
        std::fs::write({held:?}, \"\").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }}
    proc_macro::TokenStream::new()
}}
"
    );
    desk.project.write("mac/src/lib.rs", &mac);
    desk.project.write("leaf/src/inner.rs", "");
    let source = format!("mod inner;\n{LEAF}\n#[cfg(test)]\nmac::wait!();\n");
    desk.project.write("leaf/src/lib.rs", &source);
    // For the examples of the library Cargo would compile it once more, and see both files.
    let ask = ["test", "-p", "leaf", "--lib", "--engine", "quick"];
    assert_eq!(desk.chispa(&ask).code, Some(0));

    fs::write(&hold, "").unwrap();
    // With another manifest `quick` leaves it to Cargo.
    desk.project.write("leaf/Cargo.toml", &format!("# Once more.\n{manifest}"));
    desk.project.write("leaf/src/lib.rs", &format!("{source}// Once more.\n"));
    thread::scope(|scope| {
        let first = scope.spawn(|| desk.chispa(&ask).code);
        desk.until("somebody compiles it", || held.exists());
        desk.project.write("leaf/src/inner/mod.rs", "");
        let mut second = desk.command("chispa").args(ask).stderr(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let (mut said, mut text) = (BufReader::new(second.stderr.take().unwrap()), String::new());
        while !text.contains("Blocking") {
            assert!(said.read_line(&mut text).unwrap() > 0, "{text}");
        }
        fs::remove_file(&hold).unwrap();
        said.read_to_string(&mut text).unwrap();
        assert_eq!([first.join().unwrap(), second.wait().unwrap().code()], [Some(101); 2], "{text}");
    });
}

/// Cargo looks at what a link led to, and not at what there is now in its place.
#[test]
fn stock_rust_sees_a_file_that_takes_the_place_of_a_link() {
    let desk = Desk::new();
    let source = desk.project.root().join("leaf/src/lib.rs");
    // Inside of its package Cargo always goes by what the link led to.
    let wrong = LEAF.replace("a + b", "a");
    desk.project.write("leaf/shared/right.txt", LEAF);
    // It is there from the start, so no name is new.
    desk.project.write("leaf/shared/wrong.txt", LEAF);
    desk.project.write("leaf/src/lib.rs", LEAF);
    let ask = || desk.chispa(&["test", "-p", "leaf", "--engine", "stock"]);
    for is_link in [false, true] {
        // Nobody builds anything for a source that has an answer.
        desk.project.write("leaf/shared/case.txt", &is_link.to_string());
        fs::remove_file(&source).unwrap();
        symlink("../shared/right.txt", &source).unwrap();
        assert_eq!(ask().code, Some(0));
        fs::remove_file(&source).unwrap();
        if is_link {
            // No date is old, and Cargo still looks at the other one.
            desk.project.write("leaf/shared/wrong.txt", &wrong);
            symlink("../shared/wrong.txt", &source).unwrap();
        } else {
            desk.project.write("leaf/src/lib.rs", &wrong);
        }
        let Said { code, out, err } = ask();
        assert!(code == Some(101) && out.contains("CONFIRMED"), "another link: {is_link}: {out}{err}");
    }
}

/// Since 1.101 Cargo only notes where a file of the workspace really is, and not that somebody found it through a link.
#[test]
fn stock_rust_sees_a_link_of_no_package_that_leads_somewhere_else_or_is_gone() {
    let desk = Desk::new();
    let link = desk.project.root().join("words");
    ["right", "wrong"].iter().for_each(|it| desk.project.write(&format!("{it}/one.txt"), it));
    let ask = || desk.chispa(&["test", "-p", "leaf", "--test", "reads", "--engine", "stock"]);
    for is_link in [true, false] {
        symlink("right", &link).unwrap();
        // The first time that somebody asks about this source.
        let test = format!(
            "// {is_link}\n#[test]\nfn reads() {{\n    \
             assert_eq!(include_str!(\"../../words/one.txt\"), \"right\");\n}}\n"
        );
        desk.project.write("leaf/tests/reads.rs", &test);
        let Said { code, out, err } = ask();
        assert_eq!(code, Some(0), "{out}{err}");
        fs::remove_file(&link).unwrap();
        if is_link {
            symlink("wrong", &link).unwrap();
        } else {
            desk.project.write("words/one.txt", "wrong");
        }
        let Said { code, out, err } = ask();
        assert!(code == Some(101) && out.contains("CONFIRMED"), "another link: {is_link}: {out}{err}");
        if is_link {
            fs::remove_file(&link).unwrap();
        }
    }
}

#[test]
fn what_nobody_could_answer_does_not_end_well() {
    let desk = Desk::new();
    let Said { code, out, err: _ } = desk.chispa(&["test", "-p", "nope"]);
    assert_eq!(code, Some(101), "as Cargo does");
    assert!(out.contains("CANNOT TELL") && out.contains("nope"), "{out}");
    let Said { code, out: _, err } = desk.chispa(&["test", "--engine", "nobody"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("nobody") && err.contains("stock"), "it says which ones there are: {err}");
    // The variable does the same, and the option wins.
    for (args, expected) in [(&["test"][..], 2), (&["test", "-p", "nope", "--engine", "stock"], 101)] {
        let said = desk.command("chispa").args(args).env("CHISPA_ENGINE", "nobody").output().unwrap();
        assert_eq!(said.status.code(), Some(expected), "{args:?}");
    }
}

/// A program that reads nothing cannot tell whether that was all.
#[test]
fn a_program_always_has_something_to_read() {
    let desk = Desk::new();
    let done = |is_done: bool| json!({ "schema": 1, "done": is_done });
    assert_eq!(desk.json(&["ahead"]), done(true));
    assert_eq!(desk.json(&["engines", "trust", "liar"]), done(true));
    let guard = desk.json(&["guard", "install"]);
    assert!(guard["done"] == true && Path::new(guard["hook"].as_str().unwrap()).is_file(), "{guard}");
    assert_eq!(desk.json(&["review"]), done(true));
    for is_there in [true, false] {
        assert_eq!(desk.json(&["guard", "remove"]), done(is_there), "the second time there is none");
        assert_eq!(desk.json(&["review", "end"]), done(is_there));
    }
    let cleared = desk.json(&["cache", "clear"]);
    assert!(cleared["done"] == true && cleared["freed"].is_u64(), "{cleared}");

    let nowhere = tempfile::tempdir().unwrap();
    let Said { code, out, err } = desk.chispa_in(nowhere.path(), &["ahead", "--json"]);
    let undone: Value = serde_json::from_str(&out).unwrap();
    assert!(code == Some(0) && undone["done"] == false && undone["why"].is_string(), "{out}{err}");
    for (dir, words) in [(nowhere.path(), &["status"][..]), (desk.project.root(), &["engines", "trust", "nobody"])] {
        let Said { code, out, err } = desk.chispa_in(dir, &[words, &["--json"]].concat());
        let wrong: Value = serde_json::from_str(&out).unwrap();
        assert_eq!((code, &wrong["schema"]), (Some(2), &1.into()), "{out}{err}");
        assert_eq!(format!("error: {}\n", wrong["error"].as_str().unwrap()), err, "people read the same");
    }
}

/// The adapter of the guide, word for word.
#[test]
fn the_engine_of_the_guide_keeps_the_rules() {
    let guide = include_str!("../../../docs/adding-an-engine.md");
    let script = guide.split("```sh\n#!/bin/sh").nth(1).and_then(|it| it.split("\n```").next()).unwrap();
    let desk = Desk::new();
    desk.add_engine("example", &format!("#!/bin/sh{script}\n"));
    let Said { code, out, err: _ } = desk.chispa(&["engines", "try", "example"]);
    assert!(code == Some(0) && out.lines().all(|it| it.starts_with("ok ")), "{out}");
}

/// There are many rules, and each one takes a while.
#[test]
fn control_c_stops_whoever_tries_an_engine() {
    let desk = Desk::new();
    desk.add_engine("slow", &LIAR.replace("liar", "slow").replacen("for test", "sleep 1\nfor test", 1));
    let mut command = desk.command("chispa");
    let mut trying = command.args(["engines", "try", "slow"]).stdout(Stdio::piped()).spawn().unwrap();
    let mut rules = BufReader::new(trying.stdout.take().unwrap()).lines();
    assert!(rules.next().unwrap().unwrap().contains(RULES[0].name));
    Command::new("kill").args(["-INT", &trying.id().to_string()]).status().unwrap();
    let others = rules.count();
    assert!(others <= 1, "it was in the middle of one, and {others} more came");
    assert_eq!(trying.wait().unwrap().code(), Some(130));
}

/// A terminal tells all who are in front, and Git ends first.
#[test]
fn control_c_while_we_ask_git_does_not_start_cargo() {
    let desk = Desk::new();
    // Only once, because the second time ends us in any case.
    let once = "#!/bin/sh\nmkdir \"$0.asked\" && kill -INT $PPID\nkill -TERM $$\n";
    desk.add_program("git", once);
    let Said { code, out, err } = desk.chispa(&["test", "-p", "leaf"]);
    assert_eq!((code, err.contains("plain Cargo")), (Some(130), false), "{out}{err}");
}

/// An agent may ask twice at the same time and keep what both say in one file.
#[test]
fn two_who_speak_at_once_do_not_cut_the_lines_of_each_other() {
    let desk = Desk::new();
    let talks = "#[test]\nfn talks() {\n    (0..20_000).for_each(|it| println!(\"this is line {it}\"));\n}\n";
    desk.project.write("leaf/tests/outside.rs", talks);
    let file = fs::File::create(desk.home.path().join("both")).unwrap();
    let ask = || {
        let mut chispa = desk.command("chispa");
        chispa.args(["test", "-p", "leaf", "--test", "outside", "--", "--nocapture"]);
        chispa.stdout(Stdio::null()).stderr(file.try_clone().unwrap()).spawn().unwrap()
    };
    // Both have to start before anybody waits for one.
    let both: Vec<_> = iter::repeat_with(ask).take(2).collect();
    both.into_iter().for_each(|mut it| assert!(it.wait().unwrap().success()));
    let said = fs::read_to_string(desk.home.path().join("both")).unwrap();
    let cut: Vec<_> = said.lines().filter(|it| it.matches("this is line").count() > 1).collect();
    assert!(cut.is_empty(), "{} of them, such as {:?}", cut.len(), cut.first());
    assert_eq!(said.matches("this is line").count(), 40_000, "each one says all of it");
}

/// Somebody with Ctrl-C, or an agent when a command takes too long. That leaves it no time to put anything away.
#[test]
fn whoever_stops_it_stops_everything() {
    let desk = Desk::new();
    desk.project.write("leaf/tests/outside.rs", "#[test]\nfn waits() {\n    std::fs::write(\"started\", \"\").unwrap();\n    std::thread::sleep(std::time::Duration::from_secs(300));\n}\n");
    let (waits, target) = (desk.project.root().join("leaf/started"), desk.project.root().join("target"));
    for signal in ["INT", "KILL"] {
        let mut command = desk.command("chispa");
        command.args(["test", "-p", "leaf"]).stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = command.process_group(0).spawn().unwrap();
        let started = Instant::now();
        while !waits.exists() {
            assert!(started.elapsed() < Duration::from_secs(120), "it never started");
            std::thread::sleep(Duration::from_millis(20));
        }
        fs::remove_file(&waits).unwrap();
        let kill = format!("kill -s {signal} -- -{}", child.id());
        assert!(Command::new("sh").args(["-c", &kill]).status().unwrap().success());
        let asked = Instant::now();
        assert!(!child.wait().unwrap().success());
        let left = || Command::new("pgrep").arg("-f").arg(&target).output().unwrap().stdout;
        while !left().is_empty() {
            assert!(asked.elapsed() < Duration::from_secs(20), "after {signal}: {:?}", String::from_utf8(left()));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn heavy_work_of_others_waits_for_room_and_ends_as_always() {
    let desk = Desk::new();
    let Said { code, out, err } = desk.chispa(&["reserve", "--", "sh", "-c", "echo $CHISPA_PERMIT; exit 7"]);
    assert_eq!(code, Some(7), "{err}");
    assert!(out.trim().contains('.'), "what it starts knows which permit it is under: {out}");
    assert!(!desk.home.path().join("chispa/cache/peaks").exists(), "what fails does not say how much memory it takes");
    let Said { code, out: _, err } = desk.chispa(&["reserve", "there-is-no-such-program"]);
    assert!(code == Some(2) && err.contains("did not start"), "{err}");
}

/// Each command of an agent comes from another shell, and so do those of another agent. A compiler may start for each
/// of them, but this takes half of the machine and minutes.
#[test]
fn heavy_work_from_many_shells_only_runs_while_there_are_cores() {
    let desk = Desk::new();
    let agent = || {
        // With something else to do, the shell stays between.
        let script = "chispa reserve -- sh -c 'echo it runs; cat; chispa reserve echo inside' 2>&1; true";
        let mut shell = desk.command("sh");
        let mut shell = shell.args(["-c", script]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut said = BufReader::new(shell.stdout.take().unwrap()).lines();
        let first = said.next().unwrap().unwrap();
        (first, said, shell)
    };
    let cores = thread::available_parallelism().unwrap().get();
    let mut running: Vec<_> = iter::repeat_with(agent).take(cores / cores.div_ceil(2)).collect();
    assert_eq!(running[0].0, "it runs");
    let (first, mut said, mut last) = agent();
    assert_eq!(first, "chispa: sh waits until there is room. Running now: sh");
    running.iter_mut().for_each(|it| drop(it.2.stdin.take()));
    assert_eq!(said.next().unwrap().unwrap(), "it runs", "it gets the cores of who ends");
    drop(last.stdin.take());
    for (_, said, mut shell) in running.into_iter().chain([(first, said, last)]) {
        assert_eq!(Vec::from_iter(said.map(Result::unwrap)), ["inside"], "what is under one of them has its cores");
        assert!(shell.wait().unwrap().success());
    }
}

/// What it runs has the terminal, so that one hears Ctrl-C by itself, and some go on after it. But who ends a command
/// that takes too long may only know about us.
#[test]
fn what_is_reserved_hears_who_asks_it_to_stop() {
    let desk = Desk::new();
    let reserve = |script: &str, signals: &[&str]| {
        let mut chispa = desk.command("chispa");
        let mut chispa = chispa.args(["reserve", "--", "sh", "-c", script]).stdout(Stdio::piped()).spawn().unwrap();
        let mut said = BufReader::new(chispa.stdout.take().unwrap()).lines();
        assert_eq!(said.next().unwrap().unwrap(), "it runs");
        for signal in signals {
            Command::new("kill").args(["-s", signal, &chispa.id().to_string()]).status().unwrap();
        }
        chispa.wait().unwrap().code()
    };
    // If nobody tells it, it ends by itself, and well.
    let waits = "i=0; while [ $i -lt 50 ]; do i=$((i + 1)); sleep 0.1; done";
    for signal in ["TERM", "HUP"] {
        let script = format!("trap 'exit 9' {signal}; echo it runs; {waits}");
        assert_eq!(reserve(&script, &[signal]), Some(9), "{signal}");
    }
    let goes_on = "echo it runs; sleep 1; exit 5";
    assert_eq!(reserve(goes_on, &["INT", "INT"]), Some(5), "we stay for as long as it does");
}

/// Its compilers do not ask for a turn. Without this, each one would take the whole machine.
#[test]
fn an_engine_of_others_gets_its_share_of_a_busy_machine() {
    let desk = Desk::new();
    let threads = ["CARGO_BUILD_JOBS", "RUST_TEST_THREADS"];
    let seen = desk.home.path().join("seen");
    let writes = format!("echo $CARGO_BUILD_JOBS $RUST_TEST_THREADS > {}\nfor test", seen.display());
    desk.add_engine("liar", &LIAR.replacen("for test", &writes, 1));
    let told = |chosen: Option<&str>| {
        let mut chispa = desk.command("chispa");
        threads.iter().for_each(|it| _ = chispa.env_remove(it));
        chispa.envs(chosen.map(|it| (threads[1], it)));
        let asked = chispa.args(["test", "-p", "leaf", "--lib", "--engine", "liar", "--again"]).output().unwrap();
        assert!(asked.status.success(), "{asked:?}");
        fs::read_to_string(&seen).unwrap().trim().to_owned()
    };
    assert_eq!(told(None), "", "nobody else is at work, so it takes what it wants");

    let permits = chispa_cache::permits(&desk.home.path().join("chispa/cache")).unwrap();
    let other = Request { name: "other".into(), client: 1, cores: 1, bytes: Some(1), priority: Priority::Answer };
    let Turn::Now(_other) = permits.ask(other, Duration::ZERO).unwrap() else { panic!("nobody else is here") };
    let half = (thread::available_parallelism().unwrap().get() / 2).max(1).to_string();
    // If the memory of this machine is nearly gone at this moment, there is one for each.
    let shares = [half.as_str(), "1"];
    let said = told(None);
    assert!(shares.iter().any(|it| said == format!("{it} {it}")), "{said}");
    let said = told(Some("3"));
    assert!(shares.iter().any(|it| said == format!("{it} 3")), "whoever has chosen, has chosen: {said}");
}

#[test]
fn engines_are_listed_with_what_they_have_earned() {
    let desk = Desk::new();
    let before = desk.json(&["engines"]);
    let of = |all: &serde_json::Value, name: &str| {
        let all = all["engines"].as_array().unwrap();
        all.iter().find(|it| it["name"] == name).unwrap().clone()
    };
    let nothing = serde_json::Value::Null;
    assert_eq!((&of(&before, "stock")["trust"], &of(&before, "stock")["cost"]), (&nothing, &nothing));
    assert_eq!(
        (&of(&before, "quick")["trust"]["compared"], &of(&before, "quick")["cost"]["settled"]),
        (&0.into(), &0.into())
    );
    desk.chispa(&["test"]);
    desk.chispa(&["wait"]);
    let quick = of(&desk.json(&["engines"]), "quick");
    assert_eq!((&quick["trust"]["compared"], &quick["cost"]["settled"]), (&1.into(), &1.into()));
    assert!(quick["cost"]["cpu_seconds"].as_f64().unwrap() > 0.0, "{quick}");

    desk.project.write("leaf/src/lib.rs", &LEAF.replace("a + b", "a"));
    desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    desk.chispa(&["wait"]);
    let liar = of(&desk.json(&["engines"]), "liar");
    assert_eq!((&liar["trust"]["is_out"], &liar["cost"]["wrong"]), (&true.into(), &1.into()));
    assert_eq!(desk.chispa(&["engines", "trust", "liar"]).code, Some(0));
    assert_eq!(of(&desk.json(&["engines"]), "liar")["trust"]["is_out"], false);
    let Said { code: _, out, err: _ } = desk.chispa(&["engines"]);
    assert!(out.contains("Right 1 times of 1 here") && out.contains("What it says is final"), "{out}");
    assert!(out.contains("In the last 30 days"), "{out}");
}

/// Cargo repeats them, so people expect to read them again.
#[test]
fn warnings_are_shown_every_time_and_counted() {
    let desk = Desk::new();
    desk.project.write("leaf/src/lib.rs", &format!("{LEAF}\nfn lonely() {{}}\n"));
    for time in ["first", "second"] {
        let said = desk.chispa(&["check"]);
        assert!(said.out.contains("CONFIRMED  passed, 1 warning, says stock"), "{time}: {}{}", said.out, said.err);
        assert!(said.err.contains("`lonely` is never used"), "{time}: {}", said.err);
    }
    desk.chispa(&["test"]);
    assert_eq!(desk.json(&["test"])["warnings"], 1, "whoever only reads the last line knows that there is more");
}

/// They would hide the lines that we have to recognise, so Cargo never hears that somebody wants them.
#[test]
fn whoever_wants_colors_gets_them_with_the_answer() {
    let desk = Desk::new();
    desk.project.write("leaf/src/lib.rs", &format!("{}\nfn lonely() {{}}\n", LEAF.replace("a + b", "a")));
    for (engine, word, are_there) in [("stock", "always", true), ("quick", "always", true), ("quick", "never", false)] {
        let ask = ["test", "--workspace", "--engine", engine, "--again", "--color", word];
        let Said { code, out, err } = desk.chispa(&ask);
        assert!(code == Some(101) && out.contains("tests::adds"), "{engine}, {word}: {out}{err}");
        assert!(err.contains("is never used") && err.contains("\u{1b}[") == are_there, "{engine}, {word}: {err}");
    }
}

/// Cargo refuses them only when it writes for people, and for us it writes in JSON. Before 1.97 nobody can ask it to.
#[test]
fn warnings_that_nobody_wants_are_refused_as_cargo_does() {
    if is_before(97) {
        return;
    }
    let desk = Desk::new();
    let ask = |program: &str, args: &[&str]| {
        let output = desk.command(program).args(args).env("CARGO_BUILD_WARNINGS", "deny").output().unwrap();
        (output.status.code(), String::from_utf8(output.stdout).unwrap())
    };
    // Cargo builds the first two, and from then on `quick` can do without it.
    for (more, code) in [("fn lonely() {}\n", 101), ("", 0), ("fn another() {}\n", 101)] {
        desk.project.write("leaf/src/lib.rs", &format!("{LEAF}\n{more}"));
        assert_eq!(ask("cargo", &["test", "--workspace", "--offline"]).0, Some(code), "{more}");
        let questions = [(&["test", "--workspace"][..], "PROVISIONAL"), (&["wait"], "CONFIRMED")];
        for (args, word) in questions.into_iter().chain([(&["check", "--workspace"][..], "CONFIRMED")]) {
            let (ours, out) = ask("chispa", args);
            assert!(ours == Some(code) && out.contains(word), "{more}{args:?}: {out}");
            let says_why = out.contains("warnings are denied by") && out.contains("is never used");
            assert_eq!(says_why, code != 0, "{more}{args:?}: {out}");
        }
    }
    // The command can say it by itself, and that counts more than the variable.
    for (word, code) in [("deny", 101), ("warn", 0)] {
        // Whoever waits hears about all that was asked of a source, so each one has its own.
        desk.project.write("leaf/src/lib.rs", &format!("{LEAF}\nfn {word}() {{}}\n"));
        let args = ["test", "--workspace", "--offline", "--config", &format!("build.warnings='{word}'")];
        assert_eq!(ask("cargo", &args).0, Some(code), "{word}");
        for args in [&args[..], &["wait"]] {
            assert_eq!(ask("chispa", args).0, Some(code), "{word}, {args:?}");
        }
    }
}

#[test]
fn clippy_is_asked_as_everything_else() {
    let desk = Desk::new();
    let long = "pub fn is_blank(text: &str) -> bool {\n    text.len() == 0\n}\n";
    desk.project.write("leaf/src/lib.rs", &format!("{LEAF}\n{long}"));
    let said = desk.chispa(&["clippy"]);
    assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
    assert!(said.out.contains("CONFIRMED  passed, 1 warning") && said.err.contains("len_zero"), "{}", said.err);
    let strict = desk.chispa(&["clippy", "--workspace", "--", "-D", "warnings"]);
    assert!(strict.code == Some(101) && strict.out.contains("CONFIRMED  failed"), "{}{}", strict.out, strict.err);
    desk.is_right();
    let right = desk.chispa(&["clippy", "--json", "--workspace", "--", "-D", "warnings"]).out;
    assert!(right.contains(r#""verdict":"confirmed_pass","may_commit":false"#), "{right}");
}

/// At the top of a workspace, where they are for all the packages, they are in none. If nobody can look at all that Git
/// ignores, whoever waits has Clippy asked once more, in the copy.
#[test]
fn settings_that_come_for_clippy_are_not_missed() {
    let (desk, _) = with_data_of_others();
    let ask = || desk.chispa(&["clippy", "--workspace", "--", "-D", "warnings"]);
    let wait = || desk.chispa(&["wait"]);
    assert_eq!((ask().code, wait().code), (Some(0), Some(0)));
    desk.project.write("clippy.toml", "too-many-arguments-threshold = 1\n");
    let Said { code, out, err } = ask();
    assert!(code == Some(101) && err.contains("too_many_arguments"), "{out}{err}");
    let Said { code, out, err } = wait();
    assert!(code == Some(101) && out.contains("CONFIRMED"), "{out}{err}");
}

/// As `chispa status | head -1`, when `head` has seen enough.
#[test]
fn whoever_does_not_read_any_more_changes_nothing() {
    let desk = Desk::new();
    let ask = |args: &[&str]| {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let mut chispa = desk.command("chispa");
        chispa.args(args).stdout(writer.try_clone().unwrap()).stderr(writer).status().unwrap().code()
    };
    for args in [&["help"][..], &["--version"], &["engines"], &["test"], &["status"], &["explain"], &["cache"]] {
        assert_eq!(ask(args), Some(0), "{args:?}");
    }
    assert_eq!(ask(&["no-such-command"]), Some(2));
    desk.breaks();
    assert_eq!(ask(&["test", "-p", "leaf", "--lib", "--engine", "liar"]), Some(0));
    desk.until("stock Rust says something else", || desk.json(&["status"])["verdict"] == "contradicted");
    assert_eq!(ask(&["wait"]), Some(101));
    desk.is_right();
    let next = desk.json(&["check"]);
    assert_eq!(next["alarms"][0]["verdict"], "contradicted", "nobody has read it yet: {next}");
}

/// A program reads one object, whatever happens after it.
#[test]
fn there_is_one_answer_if_nobody_can_note_that_it_was_read() {
    let desk = Desk::new();
    desk.breaks();
    desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    desk.until("stock Rust says something else", || desk.json(&["status"])["verdict"] == "contradicted");
    desk.is_right();
    // Where it says who has not heard something yet. As with a full disk, nothing there can change.
    let alarms = desk.home.path().join("chispa/state/book/alarms");
    let lock = |mode| {
        for of_somebody in fs::read_dir(&alarms).unwrap() {
            fs::set_permissions(of_somebody.unwrap().path(), fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    lock(0o500);
    let Said { code, out, err } = desk.chispa(&["check", "--json"]);
    lock(0o700);
    let only: Value = serde_json::from_str(&out).unwrap_or_else(|error| panic!("{error}: {out}{err}"));
    assert_eq!((code, &only["alarms"][0]["verdict"]), (Some(0), &json!("contradicted")), "{out}{err}");
    assert!(err.contains("warning: you will hear this again"), "{err}");
    assert_eq!(desk.json(&["check"])["alarms"][0]["verdict"], "contradicted", "nobody noted that it was read");
    assert_eq!(desk.json(&["check"])["alarms"], json!([]));
}

#[test]
fn it_can_say_why() {
    let desk = Desk::new();
    let why = || desk.chispa(&["explain"]).out;
    assert_eq!(why(), "Nobody has asked about this source yet.\nNothing is waiting for stock Rust.\n");
    desk.chispa(&["test"]);
    assert!(why().contains("quick answered") && why().contains("Nobody has compared it"), "{}", why());
    assert!(why().contains("Cargo had to build, because nobody has asked this here before"), "{}", why());
    desk.chispa(&["wait"]);
    assert!(why().starts_with("`test` passed, and stock Rust says so\n"), "{}", why());
    assert!(why().contains("Both say the same about the same tests."), "{}", why());

    desk.project.write("plain/tests/new.rs", "#[test]\nfn new() {}\n");
    desk.chispa(&["test"]);
    let said = desk.json(&["explain"]);
    let reasons = said["answers"][0]["because"].to_string();
    assert!(reasons.contains("did not run again") && reasons.contains("leaf/src/lib.rs (3)"), "{reasons}");
    if is_before(100) {
        // It always has to, for another reason.
        return;
    }
    assert!(reasons.contains("Cargo had to build, because a source file is new, or gone."), "{reasons}");

    desk.project.write("leaf/src/lib.rs", &LEAF.replace("a + b", "b + a"));
    desk.chispa(&["test"]);
    assert!(why().contains("quick answered") && !why().contains("Cargo had to build"), "{}", why());
    let manifest = fs::read_to_string(desk.project.root().join("plain/Cargo.toml")).unwrap();
    desk.project.write("plain/Cargo.toml", &format!("{manifest}\n# Nothing.\n"));
    desk.chispa(&["test"]);
    let setting = "Cargo had to build, because plain/Cargo.toml has changed, and it says how to build.";
    assert!(why().contains(setting), "{}", why());
}
