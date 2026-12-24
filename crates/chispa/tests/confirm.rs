//! A fast answer now, and stock Rust behind it: the whole way, with the real command and a real repository.

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::Desk;

#[test]
fn a_right_answer_is_confirmed_behind() {
    let desk = Desk::new();
    let first = desk.chispa(&["test"]);
    assert_eq!(first.code, Some(0), "{}{}", first.out, first.err);
    assert!(first.out.contains("PROVISIONAL"), "{}", first.out);
    let then = desk.chispa(&["wait"]);
    assert_eq!(then.code, Some(0), "{}{}", then.out, then.err);
    assert!(then.out.contains("CONFIRMED"), "{}", then.out);

    let again = desk.chispa(&["test"]);
    assert!(again.out.contains("CONFIRMED"), "{}", again.out);
    assert!(!again.err.contains("Running"), "the answer is known, so nothing runs: {}", again.err);
    let forced = desk.chispa(&["test", "--again"]);
    assert!(forced.err.contains("Finished"), "{}", forced.err);
}

#[test]
fn a_wrong_answer_is_contradicted_and_told_once() {
    let desk = Desk::new();
    desk.breaks();
    let lie = desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    assert_eq!(lie.code, Some(0));
    assert!(lie.out.contains("PROVISIONAL"), "{}", lie.out);
    let truth = desk.chispa(&["wait"]);
    assert_eq!(truth.code, Some(101), "{}{}", truth.out, truth.err);
    assert!(truth.out.contains("CONTRADICTED") && truth.out.contains("tests::adds"), "{}", truth.out);

    // Whoever asked has gone on working. The next answer brings the news, whatever it is about, and only once.
    let desk = Desk::new();
    desk.breaks();
    desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    desk.until("somebody confirms it", || desk.json(&["status"])["verdict"] != "provisional_pass");
    desk.is_right();
    let next = desk.json(&["check"]);
    assert_eq!(next["verdict"], "confirmed_pass", "{next}");
    assert_eq!(next["alarms"][0]["verdict"], "contradicted", "{next}");
    assert_eq!(desk.json(&["check"])["alarms"].as_array().map_or(0, Vec::len), 0);
}

/// One that found there what another one has built could take it for its own.
#[test]
fn an_engine_builds_where_nobody_else_does() {
    let desk = Desk::new();
    let log = desk.home.path().join("log");
    let writes = format!("#!/bin/sh\n[ \"$1\" = describe ] || echo \"$*\" >> '{}'\n", log.display());
    desk.add_engine("liar", &common::LIAR.replace("#!/bin/sh\n", &writes));
    desk.breaks();
    desk.chispa(&["test", "--engine", "liar"]);
    assert!(desk.chispa(&["wait"]).out.contains("CONTRADICTED"));
    let asked = fs::read_to_string(log).unwrap();
    let places = asked.lines().filter_map(|it| it.split_once(" --target-dir ")?.1.split_once(" --"));
    let places: Vec<_> = places.map(|it| it.0).collect();
    assert_eq!(Path::new(places[0]), desk.project.root().join("target/chispa/engines/liar"), "{asked}");
    let behind = |it: &&str| it.contains("/copies/") && it.ends_with("/made/liar/target");
    assert!(places.len() > 1 && places[1..].iter().all(behind), "{asked}");
}

/// Whoever has to mend the engine wants one test, and not the whole workspace.
#[test]
fn after_a_contradiction_somebody_looks_for_a_smaller_command() {
    let desk = Desk::new();
    desk.breaks();
    desk.chispa(&["test", "--workspace", "--no-fail-fast", "--engine", "liar"]);
    let truth = desk.chispa(&["wait"]);
    assert!(truth.out.contains("CONTRADICTED"), "{}{}", truth.out, truth.err);
    // The person goes on, and that does not matter.
    desk.is_right();
    let smaller = "test -p leaf --lib -- --exact tests::adds\n";
    desk.until("it is found", || desk.reports().contains(&format!("\nSmaller      {smaller}")));
    let report = desk.reports();
    assert!(report.contains(&format!("once each:\n  shows the same  {smaller}\nThis report")), "{report}");
    desk.until("nothing is running", || desk.processes().is_empty());
}

#[test]
fn whoever_looks_for_a_smaller_command_leaves_the_copy_to_others() {
    let desk = Desk::new();
    let busy = desk.home.path().join("busy");
    let hangs = format!("#!/bin/sh\ncase \"$*\" in *'-p leaf --lib'*) touch '{}'; sleep 600;; esac\n", busy.display());
    desk.add_engine("liar", &common::LIAR.replace("#!/bin/sh\n", &hangs));
    desk.breaks();
    desk.chispa(&["test", "--workspace", "--engine", "liar"]);
    assert!(desk.chispa(&["wait"]).out.contains("CONTRADICTED"));
    desk.until("somebody looks for it", || busy.exists());
    desk.is_right();
    assert_eq!(desk.json(&["test", "--engine", "quick"])["verdict"], "provisional_pass");
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_pass");
    let halfway = "\nThere was no time to look for less than this command.\n";
    desk.until("the report says it", || desk.reports().contains(halfway));
    desk.until("nothing is running", || desk.processes().is_empty());
}

/// There is always something that a test may depend on and that nobody sees. Nobody can look into a shell.
#[test]
fn what_was_remembered_wrongly_is_not_believed_again() {
    let desk = Desk::new();
    let outside = desk.home.path().join("outside");
    let look = format!("grep -q well '{}'", outside.display());
    let test = format!(
        "#[test]
        fn is_well() {{
            assert!(std::process::Command::new(\"/bin/sh\").args([\"-c\", {look:?}]).status().unwrap().success());
        }}"
    );
    desk.project.write("leaf/tests/health.rs", &test);
    let quick = &["test", "--engine", "quick"];
    let edit = |number: u8| desk.project.write("plain/tests/case.json", &number.to_string());
    fs::write(&outside, "well").unwrap();
    assert_eq!(desk.json(quick)["verdict"], "provisional_pass");
    assert!(desk.chispa(&["wait"]).out.contains("CONFIRMED  passed"));

    fs::write(&outside, "ill").unwrap();
    edit(1);
    assert_eq!(desk.json(quick)["verdict"], "provisional_pass", "nothing that we know of has touched it");
    let truth = desk.chispa(&["wait"]);
    assert!(truth.out.contains("CONTRADICTED") && truth.out.contains("is_well"), "{}{}", truth.out, truth.err);
    fs::write(&outside, "well").unwrap();
    edit(2);
    assert_eq!(desk.json(quick)["verdict"], "provisional_pass", "it runs, and it is well");
    fs::write(&outside, "ill").unwrap();
    edit(3);
    assert_eq!(desk.json(quick)["verdict"], "provisional_fail", "it runs always");
}

/// Many tests use a file with a fixed name, and two runs at once would find what the other one left.
#[test]
fn what_runs_behind_does_not_meet_what_runs_in_front() {
    let desk = Desk::new();
    let ours = format!("mine-{}", desk.home.path().file_name().unwrap().display());
    let test = format!(
        "#[test]
        fn nobody_else_was_here() {{
            let place = std::env::temp_dir().join({ours:?});
            let me = std::env::current_dir().unwrap().display().to_string();
            if !place.exists() {{
                std::fs::write(&place, &me).unwrap();
            }}
            assert_eq!(std::fs::read_to_string(&place).unwrap(), me);
        }}"
    );
    desk.project.write("leaf/tests/place.rs", &test);
    assert_eq!(desk.json(&["test", "-p", "leaf", "--test", "place"])["verdict"], "provisional_pass");
    let then = desk.chispa(&["wait"]);
    assert!(then.out.contains("CONFIRMED  passed"), "{}{}", then.out, then.err);
}

/// macOS takes some variables away from the programs of the system, and one of those gives us the low priority.
#[test]
fn whoever_confirms_behind_has_the_same_variables() {
    let desk = Desk::new();
    let ask = |args: &[&str]| {
        let mut chispa = desk.command("chispa");
        let said = chispa.args(args).arg("--json").env("DYLD_FALLBACK_LIBRARY_PATH", "/nowhere").output().unwrap();
        serde_json::from_slice::<serde_json::Value>(&said.stdout).unwrap()["verdict"].clone()
    };
    assert_eq!(ask(&["test"]), "provisional_pass");
    desk.until("somebody confirms it", || ask(&["status"]) == "confirmed_pass");
}

/// People have passwords in their variables, and give a target directory or a report to somebody else.
#[test]
fn the_values_of_variables_stay_out_of_what_we_keep() {
    const SECRET: &str = "salado-7391";
    let desk = Desk::new();
    let ask = |args: &[&str]| {
        let said = desk.command("chispa").args(args).env("MY_TOKEN", SECRET).output().unwrap();
        String::from_utf8(said.stdout).unwrap()
    };
    assert!(ask(&["test"]).contains("PROVISIONAL  passed"), "our engine starts the tests itself");
    assert!(ask(&["wait"]).contains("CONFIRMED  passed"));
    desk.breaks();
    ask(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    assert!(ask(&["wait"]).contains("CONTRADICTED"), "and this one leaves a report");
    let ours = [desk.home.path().join("chispa"), desk.project.root().join("target")];
    assert!(ours.iter().all(|it| it.is_dir()));
    let found = Command::new("grep").args(["-rlF", SECRET]).args(&ours).output().unwrap();
    assert_eq!(String::from_utf8(found.stdout).unwrap(), "");
}

#[test]
fn whoever_only_looked_is_told_too() {
    let desk = Desk::new();
    desk.breaks();
    assert!(desk.commit("wrong").status.success());
    let other = desk.home.path().join("other");
    assert!(desk.git(&["worktree", "add", "-q", other.to_str().unwrap()]).status.success());
    desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    let seen = desk.chispa_in(&other, &["status"]);
    assert!(seen.out.contains("PROVISIONAL  passed"), "it is the same source: {}{}", seen.out, seen.err);

    assert!(desk.chispa(&["wait"]).out.contains("CONTRADICTED"));
    fs::write(other.join("notes.txt"), "they went on with something else").unwrap();
    let next = desk.chispa_in(&other, &["check"]);
    assert!(next.out.contains("CONTRADICTED") && next.out.contains("some time ago"), "{}{}", next.out, next.err);
}

#[test]
fn an_engine_that_is_wrong_in_front_loses_its_trust_too() {
    let desk = Desk::new();
    desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "stock"]);
    let strict = common::LIAR.replace(r#""passed","tests":2"#, r#""failed","tests":2"#).replacen(
        "for test",
        "echo '{\"error\":{\"code\":\"E0308\",\"message\":\"no\"}}'\nfor test",
        1,
    );
    desk.add_engine("liar", &strict);
    let said = desk.json(&["test", "-p", "leaf", "--lib", "--engine", "liar", "--again"]);
    assert_eq!(said["verdict"], "contradicted", "stock Rust said something else before, so it is asked now: {said}");
    let engines = desk.json(&["engines"]);
    let liar = engines["engines"].as_array().unwrap().iter().find(|it| it["name"] == "liar").unwrap();
    assert_eq!(liar["trust"]["wrong"], 1, "{engines}");
}

#[test]
fn whoever_asks_for_stock_rust_gets_stock_rust() {
    let desk = Desk::new();
    let words = ["test", "-p", "leaf", "--lib", "--engine"];
    let ask = |engine: &str| desk.json(&[&words[..], &[engine]].concat());
    desk.close_gate();
    assert_eq!(ask("liar")["verdict"], "provisional_pass");
    let quick = ask("quick");
    assert_eq!(quick["engine"]["name"], "quick", "what another one said is not what was asked for: {quick}");
    let stock = ask("stock");
    assert_eq!((&stock["verdict"], &stock["may_commit"]), (&"confirmed_pass".into(), &true.into()), "{stock}");
}

#[test]
fn only_the_newest_source_matters() {
    let desk = Desk::new();
    desk.chispa(&["test"]);
    desk.breaks();
    let wrong = desk.json(&["test"]);
    assert_eq!(wrong["verdict"], "provisional_fail");
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_fail");
    assert_eq!(desk.json(&["status"])["snapshot"], wrong["snapshot"]);
    desk.project.write("leaf/new.txt", "nobody has asked about this");
    let status = desk.json(&["status"]);
    assert_ne!(status["snapshot"], wrong["snapshot"]);
    assert_eq!(
        status["verdict"], "unanswered",
        "an old verdict is never shown as if it were about the source as it is now"
    );
}

#[test]
fn what_is_asked_while_stock_rust_is_busy_with_the_rest_has_its_turn() {
    let desk = Desk::new();
    desk.close_gate();
    desk.chispa(&["test"]);
    desk.until("stock Rust has started", || desk.diary().contains("\"started\""));
    desk.chispa(&["test", "-p", "leaf"]);
    desk.open_gate();
    desk.until("nobody is behind", || desk.processes().is_empty());
    let answers = desk.json(&["explain"])["answers"].clone();
    let words: Vec<_> = answers.as_array().unwrap().iter().map(|it| &it["verdict"]).collect();
    assert_eq!(words, ["confirmed_pass"; 2], "{}", desk.diary());
}

#[test]
fn an_engine_that_cannot_tell_leaves_it_to_stock_rust() {
    let desk = Desk::new();
    let silent = "#!/bin/sh\necho '{\"describe\":{\"engine\":\"liar\",\"version\":\"1\",\"checks_borrows\":true,\"runs_tests\":true,\"targets\":[]}}'\necho '{\"unanswered\":{\"reason\":\"inline assembly\"}}'\n";
    desk.add_engine("liar", silent);
    let answer = desk.json(&["test", "--engine", "liar"]);
    assert_eq!(answer["verdict"], "confirmed_pass", "{answer}");
}

#[test]
fn if_cargo_fails_it_does_not_matter_that_the_tests_pass() {
    let desk = Desk::new();
    let cargo = format!("#!/bin/sh\n{:?} \"$@\" || exit\n[ \"$1\" != test ]\n", env!("CARGO"));
    desk.add_program("cargo", &cargo);
    let said = desk.chispa(&["test"]);
    assert!(said.code == Some(1) && !said.out.contains("passed"), "{:?} {}{}", said.code, said.out, said.err);
}

#[test]
fn outside_a_repository_it_is_plain_cargo() {
    let desk = Desk::new();
    fs::remove_dir_all(desk.project.root().join(".git")).unwrap();
    let said = desk.chispa(&["test"]);
    assert_eq!(said.code, Some(0));
    assert!(said.err.contains("Git"), "it says why nothing will be confirmed: {}", said.err);
}

/// Ohm calls itself 1.100.0-dev, as every compiler that somebody has built by themselves.
#[test]
fn a_changed_compiler_confirms_nothing() {
    let desk = Desk::new();
    let changed = "#!/bin/sh\nPATH=\"${PATH#*:}\"\nrustc \"$@\" | sed 's/1\\.[0-9]*\\.[0-9]*/&-dev/'\n";
    desk.add_program("rustc", changed);
    let said = desk.chispa(&["test"]);
    assert_eq!(said.code, Some(0), "{}", said.err);
    assert!(said.err.contains("-dev") && said.err.contains("nobody will confirm it"), "{}", said.err);
    assert!(!said.out.contains("CONFIRMED") && !said.out.contains("PROVISIONAL"), "{}", said.out);
}

/// What rustc says of itself is remembered, and that could be wrong in some way that nobody has thought of.
#[test]
fn whoever_confirms_asks_the_tools_again() {
    let desk = Desk::new();
    desk.json(&["status"]);
    let memory = desk.home.path().join("chispa/state/tools");
    // In each line there is a hash of the rest, who was asked, two things about the toolchain and what rustc said.
    let another = |line: &str| {
        let mut words: Vec<_> = line.split(' ').skip(1).map(str::to_owned).collect();
        words[3] += "21";
        let line = words.join(" ");
        format!("{} {line}\n", blake3::hash(line.as_bytes()))
    };
    let remembered: String = fs::read_to_string(&memory).unwrap().lines().map(another).collect();
    fs::write(&memory, &remembered).unwrap();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    assert_eq!(desk.json(&["wait"])["verdict"], "unanswered", "that was with tools that do not exist");
    assert_ne!(fs::read_to_string(&memory).unwrap(), remembered);
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_pass");
}

#[test]
fn nothing_is_left_behind() {
    let desk = Desk::new();
    desk.chispa(&["test"]);
    desk.chispa(&["wait"]);
    desk.until("nothing is running", || desk.processes().is_empty());
    let status = String::from_utf8(desk.git(&["status", "--porcelain"]).stdout).unwrap();
    assert_eq!(status, "", "the project is as it was");
}
