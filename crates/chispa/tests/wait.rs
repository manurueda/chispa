//! Waiting for stock Rust, and what can happen meanwhile.

mod common;

use std::fs;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::Desk;
use serde_json::Value;

/// The version of the source that a message is about.
fn name(message: &Value) -> &str {
    message["snapshot"].as_str().unwrap()
}

/// Somebody who is confirming in front, and has been for a moment.
fn wait(desk: &Desk) -> Child {
    let asked = |diary: &str| diary.matches("\"asked\"").count();
    let before = asked(&desk.diary());
    let waiting = desk.command("chispa").args(["wait", "--json"]).stdout(Stdio::piped()).spawn().unwrap();
    let is_at_it = |diary: &str| diary.rsplit("\"asked\"").next().is_some_and(|it| it.contains("started"));
    desk.until("they start", || asked(&desk.diary()) > before && is_at_it(&desk.diary()));
    // Whoever was doing it behind has time to notice.
    thread::sleep(Duration::from_millis(500));
    waiting
}

#[test]
fn whoever_stops_waiting_loses_nothing() {
    let desk = Desk::new();
    desk.close_gate();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    let mut waiting = wait(&desk);
    assert!(Command::new("kill").args(["-INT", &waiting.id().to_string()]).status().unwrap().success());
    assert_eq!(waiting.wait().unwrap().code(), Some(130), "like any program that somebody stops");
    desk.open_gate();
    desk.until("somebody confirms it behind", || desk.json(&["status"])["verdict"] == "confirmed_pass");
}

#[test]
fn whoever_dies_waiting_loses_nothing() {
    let desk = Desk::new();
    desk.close_gate();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    let mut waiting = wait(&desk);
    waiting.kill().unwrap();
    waiting.wait().unwrap();
    desk.open_gate();
    desk.until("somebody confirms it behind", || desk.json(&["status"])["verdict"] == "confirmed_pass");
}

/// A test that reads something that Git ignores, and a confirmation that takes as long as we want.
fn with_data() -> Desk {
    let desk = Desk::new();
    let test = "assert_eq!(std::fs::read_to_string(\"../data/words\").unwrap(), \"hello\");";
    desk.project.write("leaf/tests/outside.rs", &format!("#[test]\nfn uses_data() {{\n    {test}\n}}\n"));
    desk.project.write(".gitignore", "/target\n/data\n");
    assert!(desk.commit("with data").status.success());
    desk.project.write("data/words", "hello");
    desk.close_gate();
    desk
}

/// What somebody hears who waits until stock Rust has finished, and the exit code.
fn hear(desk: &Desk) -> (Value, Option<i32>) {
    let waiting = wait(desk);
    desk.open_gate();
    let said = waiting.wait_with_output().unwrap();
    (serde_json::from_slice(&said.stdout).unwrap(), said.status.code())
}

/// A server does not stop writing because somebody waits.
#[test]
fn whoever_waits_still_asks_about_the_same() {
    let desk = with_data();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    desk.project.write("data/log", "a server is running");
    assert_eq!(desk.json(&["status"])["verdict"], "provisional_pass");
    let (said, code) = hear(&desk);
    assert_eq!((&said["verdict"], code), (&"confirmed_pass".into(), Some(0)), "{said}");
    fs::remove_file(desk.project.root().join("data/log")).unwrap();
    assert_eq!(desk.json(&["status"])["verdict"], "provisional_pass", "stock Rust has not seen it without the log");
}

/// Whatever the engine said was about something else.
#[test]
fn stock_rust_answers_about_what_it_has_seen() {
    let desk = with_data();
    let status = || desk.json(&["status"])["verdict"].clone();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    desk.project.write("data/words", "bye");
    let (said, code) = hear(&desk);
    assert_eq!((&said["verdict"], code), (&"confirmed_fail".into(), Some(101)), "{said}");
    assert_eq!(status(), "confirmed_fail");
    desk.project.write("data/words", "hello");
    assert_eq!(status(), "provisional_pass", "nobody has confirmed this one");
}

#[test]
fn whoever_has_finished_a_step_has_it_confirmed_now_and_goes_on() {
    let desk = Desk::new();
    desk.has_seen_quick_be_right();
    desk.close_gate();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    let explained = desk.chispa(&["explain"]).out;
    assert!(explained.contains("if nothing changes"), "it would wait for a pause: {explained}");
    let started = || desk.diary().matches("\"started\"").count();
    let before = started();
    let said = desk.chispa(&["wait", "--timeout", "0"]);
    assert!(said.code == Some(2) && said.out.contains("PROVISIONAL"), "{}{}", said.out, said.err);
    desk.until("somebody confirms it behind", || started() > before);
    assert!(desk.about_worktrees("confirmation.log").contains("because an agent has finished a step"));
    // Whoever says it twice does not make them begin again.
    desk.chispa(&["wait", "--timeout", "0"]);
    thread::sleep(Duration::from_millis(500));
    assert!(started() == before + 1 && !desk.diary().contains("\"stopped\""), "{}", desk.diary());
    desk.open_gate();
    desk.until("it is confirmed", || desk.json(&["status"])["verdict"] == "confirmed_pass");
}

#[test]
fn what_changes_meanwhile_is_not_confirmed() {
    let desk = Desk::new();
    desk.close_gate();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    let waiting = wait(&desk);
    desk.project.write("leaf/notes.txt", "somebody goes on typing");
    desk.open_gate();
    let said = waiting.wait_with_output().unwrap();
    let text: Value = serde_json::from_slice(&said.stdout).unwrap();
    assert_eq!((&text["verdict"], &text["may_commit"]), (&"superseded".into(), &false.into()), "{text}");
    assert_eq!(said.status.code(), Some(2), "nobody knows anything about the source of now");
}

#[test]
fn a_source_that_comes_back_is_confirmed_at_the_first_try() {
    let desk = Desk::new();
    desk.close_gate();
    let first = desk.json(&["test"]);
    desk.project.write("leaf/notes.txt", "for a moment");
    let second = desk.json(&["test"]);
    let started = format!("{{\"started\":{{\"snapshot\":\"{}", name(&second));
    desk.until("the first one is left behind", || desk.diary().contains(&started));
    std::fs::remove_file(desk.project.root().join("leaf/notes.txt")).unwrap();
    desk.open_gate();
    let back = desk.json(&["wait"]);
    assert_eq!((&back["snapshot"], &back["verdict"]), (&first["snapshot"], &"confirmed_pass".into()), "{back}");
}

#[test]
fn what_is_stopped_does_not_say_how_much_memory_it_takes() {
    let desk = Desk::new();
    desk.close_gate();
    for text in ["the first one", "a newer one"] {
        desk.project.write("leaf/notes.txt", text);
        let started = format!("{{\"started\":{{\"snapshot\":\"{}", name(&desk.json(&["test"])));
        desk.until("it starts behind", || desk.diary().contains(&started));
    }
    assert!(!desk.home.path().join("chispa/state/confirmations/peaks").exists());
}

/// Whoever waits does it in front, because what runs behind is slow, unless that is nearly done. How long it takes can
/// only be known from the same command.
#[test]
fn a_short_command_does_not_make_a_long_one_nearly_done() {
    let desk = Desk::new();
    let start = Instant::now();
    desk.json(&["test", "-p", "leaf", "--lib"]);
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_pass");
    let longer_than_that = start.elapsed();

    desk.close_gate();
    let started = format!("{{\"started\":{{\"snapshot\":\"{}", name(&desk.json(&["test"])));
    desk.until("it starts behind", || desk.diary().contains(&started));
    thread::sleep(longer_than_that);
    let mut waiting = wait(&desk);
    desk.open_gate();
    assert!(waiting.wait().unwrap().success());
}

#[test]
fn what_only_fails_in_the_copy_does_not_fail() {
    let desk = Desk::new();
    desk.needs_something_huge();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    let said = desk.chispa(&["wait"]);
    assert_eq!(said.code, Some(2), "{}{}", said.out, said.err);
    assert!(said.out.contains("huge") && said.out.contains("chispa test --engine stock"), "{}{}", said.out, said.err);
    assert_eq!(desk.json(&["test", "--engine", "stock"])["verdict"], "confirmed_pass", "there it passes");
}

const PLACE: [&str; 5] = ["test", "-p", "leaf", "--test", "place"];

/// Writes a test that knows whether it is in the copy. In both places it is the same program. If it fails, it shows
/// what a Cargo has said that has nothing to do with this project.
fn with_a_test_that_passes_if(desk: &Desk, is_right: &str) {
    let test = format!(
        "#[test]
        fn somewhere() {{
            println!(\"error: test failed, to rerun pass `--lib`\\n   Doc-tests twig\");
            let is_copy = std::env::current_dir().unwrap().to_str().unwrap().contains(\"/copies/\");
            assert!({is_right}, \"in the copy: {{is_copy}}\");
        }}"
    );
    desk.project.write("leaf/tests/place.rs", &test);
}

/// Waits, and gives what programs read, once we know that people read the same.
fn wait_twice(desk: &Desk, code: i32) -> (Value, String) {
    let (people, programs) = (desk.chispa(&["wait"]), desk.chispa(&["wait", "--json"]));
    assert_eq!((people.code, programs.code), (Some(code), Some(code)), "{}{}{}", people.out, people.err, programs.err);
    let programs: Value = serde_json::from_str(&programs.out).unwrap();
    assert!(people.out.contains(programs["next"].as_str().unwrap()), "{}{programs}", people.out);
    (programs, people.out)
}

/// What Chispa keeps for a month about the tests of this repository, and what it has against its engines.
fn has_in(desk: &Desk, list: &str, what: &str) -> bool {
    let files = fs::read_dir(desk.home.path().join("chispa/state").join(list)).into_iter().flatten();
    files.map(|it| fs::read_to_string(it.unwrap().path()).unwrap()).any(|it| it.contains(what))
}

/// As with a socket whose path is too long there. Stock Rust has seen it fail, so it fails.
#[test]
fn what_only_fails_in_the_copy_fails_and_says_that_it_passes_here() {
    let desk = Desk::new();
    with_a_test_that_passes_if(&desk, "!is_copy");
    for edit in ["one", "two"] {
        desk.project.write("README.md", edit);
        let first = desk.chispa(&PLACE);
        assert_eq!(first.code, Some(0), "{}{}", first.out, first.err);
        assert!(first.err.contains("Running tests/place.rs"), "nobody believes what is remembered: {}", first.err);

        let (said, text) = wait_twice(&desk, 101);
        assert_eq!((&said["verdict"], &said["may_commit"]), (&"confirmed_fail".into(), &false.into()), "{said}");
        assert_eq!(said["tests"]["failed"][0]["name"], "somewhere");
        assert_eq!(said["tests"]["failed_only_in_copy"], said["tests"]["failed"]);
        assert_eq!(said["tests"]["unstable"], Value::Array(Vec::new()));
        assert!(said["next"].as_str().unwrap().starts_with("It passes where somebody asked."), "{said}");
        assert!(
            text.contains("tests/place.rs: somewhere passed where somebody asked, and failed in the copy"),
            "{text}"
        );
        assert_eq!(desk.json(&PLACE)["verdict"], "confirmed_fail", "that it passes here is no news");
        assert!(!has_in(&desk, "flaky", "somewhere"), "or nobody would hear of it any more");
        assert!(!has_in(&desk, "ledger", "different_behaviour"), "the engine says the same there");
    }
}

/// Stock Rust has not seen it fail, and it does not pass where somebody works. So it is neither of both.
#[test]
fn what_only_fails_where_somebody_works_is_not_confirmed() {
    let desk = Desk::new();
    with_a_test_that_passes_if(&desk, "is_copy");
    for edit in ["one", "two"] {
        desk.project.write("README.md", edit);
        let first = desk.json(&PLACE);
        assert_eq!(
            first["verdict"], "provisional_fail",
            "{edit}: it passed in the copy, and that is no reason: {first}"
        );
        let next = "`chispa wait` runs it where you work again";
        desk.until("somebody finds out behind", || desk.chispa(&["explain"]).out.contains(next));

        let (said, text) = wait_twice(&desk, 2);
        assert_eq!((&said["verdict"], &said["may_commit"]), (&"unanswered".into(), &false.into()), "{said}");
        let why = "this fails where you work and passes in the copy: leaf/tests/place.rs: somewhere. \
                   `chispa test --engine stock -p leaf --test place` runs it where you work";
        assert!(said["why"].as_str().unwrap().contains(why) && text.contains(why), "{text}{said}");
        assert_eq!(desk.json(&["status"])["verdict"], "provisional_fail", "nobody knows more than before");
        assert!(!has_in(&desk, "flaky", "somewhere") && !has_in(&desk, "ledger", "different_behaviour"));
    }
    assert_eq!(desk.json(&[&PLACE[..], &["--engine", "stock"]].concat())["verdict"], "confirmed_fail");
}

#[test]
fn what_failed_once_where_somebody_works_does_not_count() {
    let desk = Desk::new();
    with_a_test_that_passes_if(&desk, "is_copy || std::fs::exists(\"../target/now\").unwrap()");
    assert_eq!(desk.json(&PLACE)["verdict"], "provisional_fail");
    fs::write(desk.project.root().join("target/now"), "").unwrap();
    let then = desk.json(&["wait"]);
    assert_eq!(then["verdict"], "confirmed_pass", "{then}");
    assert_eq!(then["tests"]["unstable"][0]["name"], "somewhere", "{then}");
}

/// Stock Rust always runs one program after the other, and the first one leaves something that the second one does not
/// like. On its own the second one passes, but that is not what was asked.
#[test]
fn what_only_fails_after_another_test_fails() {
    let desk = Desk::new();
    let left = "std::path::Path::new(env!(\"CARGO_TARGET_TMPDIR\")).join(\"left\")";
    let test = |name: &str, body: &str| {
        desk.project.write(&format!("leaf/tests/{name}.rs"), &format!("#[test]\nfn {name}() {{\n    {body}\n}}\n"));
    };
    test("a_leaves", &format!("std::fs::write({left}, \"\").unwrap();"));
    test("b_finds", &format!("assert!(std::fs::remove_file({left}).is_err());"));
    // An engine that runs everything at once may see both ends, and that must not hide it the next time.
    for edit in ["one", "two"] {
        desk.project.write("README.md", edit);
        desk.json(&["test", "-p", "leaf", "--test", "a_leaves", "--test", "b_finds"]);
        let (said, _) = wait_twice(&desk, 101);
        let failed = &said["tests"]["failed"][0]["name"];
        assert_eq!((&said["may_commit"], failed), (&false.into(), &"b_finds".into()), "{said}");
    }
}

/// `cargo test` stops at the first program with a test that fails. So the first time stock Rust says nothing about the
/// one that always fails, and what fails that time passes in all the others.
#[test]
fn a_test_that_changes_its_mind_does_not_hide_one_that_always_fails() {
    let desk = Desk::new();
    let once = desk.home.path().join("once");
    with_a_test_that_passes_if(&desk, &format!("!is_copy || std::fs::create_dir({once:?}).is_err()"));
    desk.project.write("leaf/tests/then.rs", "#[test]\nfn never() {\n    panic!(\"it never passes\");\n}\n");
    let first = desk.json(&[&PLACE[..], &["--test", "then"]].concat());
    assert_eq!((&first["verdict"], once.exists()), (&"provisional_fail".into(), false), "{first}");

    let (said, _) = wait_twice(&desk, 101);
    assert!(once.exists(), "stock Rust has not seen it fail, so this shows nothing: {said}");
    assert_eq!((&said["verdict"], &said["may_commit"]), (&"confirmed_fail".into(), &false.into()), "{said}");
    let [failed, unstable] = ["failed", "unstable"].map(|it| said["tests"][it][0]["name"].as_str());
    assert_eq!((failed, unstable), (Some("never"), Some("somewhere")), "{said}");
}

/// Some tests ask Git about the repository where they are. The copy has to answer the same as where somebody works.
#[test]
fn what_a_test_asks_git_has_the_same_answer_in_the_copy() {
    let desk = Desk::new();
    let test = |git: &str, is_right: &str| {
        format!(
            "#[test]
            fn asks() {{
                let git = std::process::Command::new(\"git\").args({git}).output().unwrap();
                assert!({is_right}, \"{{git:?}}\");
            }}"
        )
    };
    let ask = ["test", "-p", "leaf", "--test", "git"];
    desk.project.write("leaf/tests/git.rs", &test(r#"["rev-parse", "HEAD"]"#, "git.status.success()"));
    assert_eq!(desk.json(&ask)["verdict"], "provisional_pass");
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_pass");

    desk.project.write("leaf/tests/git.rs", &test(r#"["status", "--porcelain"]"#, "git.stdout.is_empty()"));
    assert_eq!(desk.json(&ask)["verdict"], "provisional_fail", "nobody has committed this test");
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_fail");
}

#[test]
fn what_nobody_can_tell_does_not_stop_the_rest() {
    let desk = Desk::new();
    desk.needs_something_huge();
    desk.close_gate();
    // We do not want to depend on the order.
    let others = [&["test", "-p", "plain"][..], &["test", "-p", "leaf", "panics"], &["test", "-p", "leaf", "slow"]];
    assert_eq!(desk.json(&["test", "-p", "leaf"])["verdict"], "provisional_pass");
    others.iter().for_each(|it| assert_eq!(desk.json(it)["verdict"], "provisional_pass"));
    desk.open_gate();
    assert_eq!(desk.json(&["wait"])["verdict"], "unanswered");
    others.iter().for_each(|it| assert_eq!(desk.json(it)["verdict"], "confirmed_pass", "{it:?}"));
}

#[test]
fn good_news_do_not_hide_a_failure() {
    let desk = Desk::new();
    desk.add_engine("gloomy", &common::LIAR.replace("liar", "gloomy").replace("passed", "failed"));
    desk.project.write("plain/tests/custom.rs", "fn main() {\n    std::process::exit(1);\n}\n");
    assert_eq!(desk.json(&["test", "-p", "plain", "--engine", "stock"])["verdict"], "confirmed_fail");
    assert_eq!(desk.json(&["test", "-p", "leaf", "--lib", "--engine", "gloomy"])["verdict"], "provisional_fail");
    let said = desk.chispa(&["wait"]);
    assert_eq!(said.code, Some(1), "it ends as Cargo, and Cargo as the program: {}{}", said.out, said.err);
    assert!(said.out.contains("plain/tests/custom.rs"), "{}{}", said.out, said.err);
}

#[test]
fn a_doc_test_in_doubt_runs_again() {
    let desk = Desk::new();
    let liar = common::LIAR.replace(
        "for test in",
        r#"echo '{"test":{"program":"doc-tests leaf","name":"leaf/src/lib.rs - add (line 1)","result":"failed"}}'
for test in"#,
    );
    desk.add_engine("liar", &liar.replace(r#"{"result":"passed","tests":2"#, r#"{"result":"failed","tests":3"#));
    let first = desk.json(&["test", "-p", "leaf", "--engine", "liar"]);
    assert_eq!(first["verdict"], "provisional_fail", "{first}");
    let then = desk.chispa(&["wait"]);
    assert!(then.out.contains("CONTRADICTED"), "it always passes with stock Rust: {}{}", then.out, then.err);
}
