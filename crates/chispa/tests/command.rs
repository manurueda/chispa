//! The `chispa` command as a person or an agent would use it, on a real project.

mod common;

use std::os::unix::process::CommandExt;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use std::{fs, thread};

use chispa_engine::kit::{LEAF, Project};
use chispa_permits::{Priority, Request, Turn};
use common::{Desk, LIAR, Said};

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

/// A server with its log, or the data that it keeps.
#[test]
fn what_never_stays_still_makes_no_other_question() {
    let desk = with_data("assert!(!std::fs::read_to_string(\"../data/words\").unwrap().contains(\"bye\"));");
    let is_over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for count in 0.. {
                desk.project.write("data/log", &format!("{count}\n"));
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
            // What was still until now counts all the same.
            desk.project.write("data/words", "bye");
            let waited = desk.chispa(&["wait"]);
            assert!(waited.code == Some(2) && waited.out.contains("nobody has asked"), "{}{}", waited.out, waited.err);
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

#[test]
fn a_command_about_other_files_is_for_plain_cargo() {
    let desk = Desk::new();
    let manifest = |of: &Project| of.root().join("Cargo.toml").display().to_string();
    // As agents write it. In the copy for stock Rust, that would be the original.
    let ours = desk.json(&["test", "--engine", "stock", "--manifest-path", &manifest(&desk.project)]);
    assert_eq!((&ours["verdict"], &ours["command"]["args"][2]), (&"confirmed_pass".into(), &"Cargo.toml".into()));

    let other = Project::new().unwrap();
    let ask = || desk.chispa(&["test", "--manifest-path", &manifest(&other)]);
    let said = ask();
    assert!(said.code == Some(0) && said.err.contains("nobody will confirm it"), "{}", said.err);
    other.write("leaf/src/lib.rs", &LEAF.replace("a + b", "a"));
    assert_eq!(ask().code, Some(101), "it is not the same any more, and nothing here says so");
}

#[test]
fn a_check_is_already_the_answer_of_stock_rust() {
    let desk = Desk::new();
    let Said { code, out, err: _ } = desk.chispa(&["check"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("CONFIRMED") && !out.contains("PROVISIONAL"), "{out}");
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

#[test]
fn control_c_stops_everything() {
    let desk = Desk::new();
    desk.project.write("leaf/tests/outside.rs", "#[test]\nfn waits() {\n    std::fs::write(\"started\", \"\").unwrap();\n    std::thread::sleep(std::time::Duration::from_secs(300));\n}\n");
    let mut command = desk.command("chispa");
    let mut child = command
        .args(["test", "-p", "leaf"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    let started = Instant::now();
    while !desk.project.root().join("leaf/started").exists() {
        assert!(started.elapsed() < Duration::from_secs(120), "it never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap();
    let asked = Instant::now();
    assert!(!child.wait().unwrap().success());
    assert!(asked.elapsed() < Duration::from_secs(20));
    let left =
        Command::new("pgrep").args(["-f", &desk.project.root().join("target").display().to_string()]).output().unwrap();
    assert_eq!(String::from_utf8(left.stdout).unwrap(), "", "nothing is left running");
}

#[test]
fn heavy_work_of_others_waits_for_room_and_ends_as_always() {
    let desk = Desk::new();
    let Said { code, out, err } = desk.chispa(&["reserve", "--", "sh", "-c", "echo $CHISPA_PERMIT; exit 7"]);
    assert_eq!(code, Some(7), "{err}");
    assert!(out.trim().contains('.'), "what it starts knows which permit it is under: {out}");
    let Said { code, out: _, err } = desk.chispa(&["reserve", "there-is-no-such-program"]);
    assert!(code == Some(2) && err.contains("did not start"), "{err}");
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

#[test]
fn it_can_say_why() {
    let desk = Desk::new();
    let why = || desk.chispa(&["explain"]).out;
    assert_eq!(why(), "Nobody has asked about this source yet.\nNothing is waiting for stock Rust.\n");
    desk.chispa(&["test"]);
    assert!(why().contains("quick answered") && why().contains("Nobody has compared it"), "{}", why());
    desk.chispa(&["wait"]);
    assert!(why().starts_with("`test` passed, and stock Rust says so\n"), "{}", why());
    assert!(why().contains("Both say the same about the same tests."), "{}", why());

    desk.project.write("plain/tests/new.rs", "#[test]\nfn new() {}\n");
    desk.chispa(&["test"]);
    let said = desk.json(&["explain"]);
    let reasons = said["answers"][0]["because"].to_string();
    assert!(reasons.contains("did not run again") && reasons.contains("leaf/src/lib.rs (3)"), "{reasons}");
}
