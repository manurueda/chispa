//! The quick engine with the real Cargo, and with the real `chispa` as its helper.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use chispa_engine::kit::{LEAF, Project, RULES};
use chispa_engine::{Action, Answer, Cargo, Engine, Outcome, Question, Quick, TestResult};

fn quick() -> Quick {
    Quick::new(Cargo::stock(), env!("CARGO_BIN_EXE_chispa").into())
}

fn ask(engine: &dyn Engine, project: &Project, args: &[&str]) -> (Answer, String) {
    let mut said = String::new();
    let answer = engine.answer(&project.question(Action::Test, args), &AtomicBool::new(false), &mut |line| {
        said += line;
        said += "\n";
    });
    (answer, said)
}

/// `program name result`, sorted, with `*` for a whole program.
fn tests(answer: &Answer) -> Vec<String> {
    let show = |it: &chispa_engine::Test| {
        format!("{} {} {:?}", it.program.as_deref().unwrap_or("?"), it.name.as_deref().unwrap_or("*"), it.result)
    };
    let mut tests: Vec<_> = answer.tests.iter().map(show).collect();
    tests.sort();
    tests
}

#[test]
fn it_keeps_every_rule() {
    let broken: Vec<_> = RULES.iter().filter_map(|rule| Some((rule.name, rule.check(&quick()).err()?))).collect();
    assert_eq!(broken, []);
}

/// What to give Cargo to run again only what has failed, and how many programs did not get to say why. Cargo leaves out
/// the package if there is only one.
fn failures(said: &str) -> (Vec<&str>, usize) {
    let reruns = said.lines().filter_map(|it| it.split_once("test failed, to rerun pass `"));
    let reruns = reruns.map(|it| it.1.trim_start_matches("-p leaf ")).collect();
    (reruns, said.matches("process didn't exit successfully: ").count())
}

/// What it says has to be what Cargo says, down to the names and the exit code.
fn same_as_stock(library: &str) {
    let some = [&["-p", "leaf", "--lib"][..], &["--doc"], &["--", "adds"]];
    // With these it is hard to tell what the harness says from what the tests say.
    let mixed = [&["--", "--nocapture", "--test-threads=1"][..], &["--", "--quiet"]];
    for args in [&["--workspace"][..], &["--no-fail-fast"]].into_iter().chain(some).chain(mixed) {
        let project = Project::new().unwrap();
        project.write("leaf/src/lib.rs", library);
        let (stock, theirs) = ask(&Cargo::stock(), &project, args);
        let (quick, said) = ask(&quick(), &project, args);
        assert_eq!(quick.outcome, stock.outcome, "{args:?}\n{said}");
        assert_eq!(failures(&said), failures(&theirs), "{args:?}\n{said}");
        assert_eq!(tests(&quick), tests(&stock), "{args:?}\n{said}");
        assert_eq!((quick.exit_code, quick.errors), (stock.exit_code, stock.errors), "{args:?}\n{said}");
    }
}

#[test]
fn the_same_as_stock_when_all_is_well() {
    same_as_stock(LEAF);
}

#[test]
fn the_same_as_stock_when_a_test_fails() {
    same_as_stock(&LEAF.replace("a + b", "a"));
}

#[test]
fn the_same_as_stock_when_a_test_crashes() {
    same_as_stock(&LEAF.replace("panic!()", "std::process::abort()"));
}

#[test]
fn the_same_as_stock_when_the_documentation_is_wrong() {
    same_as_stock(&LEAF.replace("add(1, 2), 3);\n/// ```", "add(1, 2), 4);\n/// ```"));
}

#[test]
fn the_same_as_stock_when_it_does_not_compile() {
    same_as_stock(&LEAF.replace("a + b", "a + \"x\""));
}

/// A project whose tests leave a mark each time that they run.
struct Marked {
    project: Project,
    marks: tempfile::TempDir,
}

impl Marked {
    fn new() -> Self {
        let it = Self { project: Project::new().unwrap(), marks: tempfile::tempdir().unwrap() };
        it.project.write("plain/tests/custom.rs", &format!("fn main() {{\n{}}}\n", it.mark("custom")));
        let outside = format!("#[test]\nfn adds() {{\n{}    assert_eq!(leaf::add(2, 2), 4);\n}}\n", it.mark("outside"));
        it.project.write("leaf/tests/outside.rs", &outside);
        it
    }

    fn mark(&self, name: &str) -> String {
        let file = self.marks.path().join(name);
        format!(
            "    use std::io::Write;\n    let mut file = std::fs::File::options().append(true).create(true).open({file:?}).unwrap();\n    file.write_all(b\"x\").unwrap();\n"
        )
    }

    /// Asks, and says which programs ran.
    fn ran(&self, args: &[&str]) -> Vec<&'static str> {
        self.ran_for(&self.project.question(Action::Test, args))
    }

    fn ran_for(&self, question: &Question) -> Vec<&'static str> {
        let marks = ["custom", "outside"].map(|it| (it, self.marks.path().join(it)));
        let size = |it: &PathBuf| fs::metadata(it).map_or(0, |it| it.len());
        let before = marks.each_ref().map(|it| size(&it.1));
        let answer = quick().answer(question, &AtomicBool::new(false), &mut |_| ());
        assert_eq!(answer.outcome, Outcome::Passed);
        let all = tests(&answer).len();
        assert!(
            !question.args.is_empty() || all == 6,
            "all the tests are in the answer, also if they did not run: {all}"
        );
        marks.iter().zip(before).filter(|(mark, before)| size(&mark.1) > *before).map(|(mark, _)| mark.0).collect()
    }
}

#[test]
fn what_nothing_has_touched_does_not_run_again() {
    let it = Marked::new();
    assert_eq!(it.ran(&[]), ["custom", "outside"]);
    assert_eq!(it.ran(&[]), [""; 0]);
    let (again, said) = ask(&quick(), &it.project, &[]);
    assert!(again.tests.iter().all(|it| it.cached), "and it says so");
    assert!(said.contains("Reused 6 results from 5 test programs"), "{said}");

    it.project.write("leaf/src/lib.rs", &LEAF.replace("a + b", "b + a"));
    assert_eq!(it.ran(&[]), ["outside"], "only what uses it");
    it.project.write("plain/tests/case.json", "{}");
    assert_eq!(it.ran(&[]), ["custom"], "a file that its tests may read");
    it.project.write("shared.json", "{}");
    assert_eq!(it.ran(&[]), ["custom", "outside"], "a file that all of them may read");
    assert_eq!(it.ran(&["--", "adds"]), ["custom", "outside"], "other arguments");
    assert_eq!(it.ran(&[]), [""; 0]);
}

#[test]
fn what_nobody_believes_always_runs() {
    let it = Marked::new();
    assert_eq!(it.ran(&[]), ["custom", "outside"]);
    let doubtful = vec!["plain/tests/custom.rs".into()];
    let question = Question { doubtful, ..it.project.question(Action::Test, &[]) };
    assert_eq!(it.ran_for(&question), ["custom"]);
    assert_eq!(it.ran_for(&question), ["custom"], "and it is never remembered");
}

/// A build script that waits for a file once there is another one called `now` in its package.
fn waits_for(mark: &Path) -> String {
    format!(
        r#"use std::{{path::Path, thread::sleep, time::Duration}};
fn main() {{
    println!("cargo::rerun-if-changed=now");
    let is_there = || Path::new({mark:?}).exists();
    if Path::new("now").exists() && !(0..1000).any(|_| is_there() || {{ sleep(Duration::from_millis(10)); false }}) {{
        panic!("nobody did it while this was waiting");
    }}
}}
"#
    )
}

#[test]
fn a_program_starts_while_others_are_still_being_built() {
    let it = Marked::new();
    let marked = LEAF.replace("println!(\"test fake::line ... ok\");", &it.mark("unit"));
    it.project.write("leaf/src/lib.rs", &marked);
    let mark = it.marks.path().join("unit");
    it.project.write("plain/build.rs", &waits_for(&mark));
    let size = || fs::metadata(&mark).unwrap().len();
    it.ran(&[]);
    assert_eq!(size(), 1);

    fs::remove_file(&mark).unwrap();
    it.project.write("leaf/src/lib.rs", &marked.replace("a + b", "b + a"));
    it.project.write("plain/now", "");
    it.ran(&[]);
    assert_eq!(size(), 1, "and it does not run again afterwards");

    // If something does not compile, no test has run for whoever asked.
    it.project.write("leaf/src/lib.rs", &marked);
    it.project.write("plain/src/main.rs", "fn main() { 1 }");
    let (answer, said) = ask(&quick(), &it.project, &[]);
    assert_eq!((tests(&answer).len(), answer.outcome), (0, Outcome::Failed), "{said}");
}

/// A build script that does not want anybody to leave this mark while it runs, once there is `now` in its package.
fn notices(mark: &Path) -> String {
    format!(
        r#"fn main() {{
    println!("cargo::rerun-if-changed=now");
    let size = || std::fs::metadata({mark:?}).map_or(0, |it| it.len());
    let before = size();
    if std::path::Path::new("now").exists() {{
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert_eq!(size(), before, "it did not wait for this");
    }}
}}
"#
    )
}

#[test]
fn a_test_that_nobody_asks_for_now_does_not_start_early() {
    let it = Marked::new();
    let mark = it.marks.path().join("unit");
    let library = LEAF.replace("fn slow() {}", &format!("fn slow() {{\n{}}}", it.mark("unit")));
    it.project.write("leaf/src/lib.rs", &library);
    it.project.write("plain/build.rs", &notices(&mark));
    assert_eq!(ask(&quick(), &it.project, &["--", "--ignored"]).0.outcome, Outcome::Passed);
    assert_eq!(fs::metadata(&mark).unwrap().len(), 1);

    it.project.write("leaf/src/lib.rs", &library.replace("a + b", "b + a"));
    it.project.write("plain/now", "");
    let (answer, said) = ask(&quick(), &it.project, &[]);
    assert_eq!((answer.outcome, fs::metadata(&mark).unwrap().len()), (Outcome::Passed, 1), "{said}");
}

#[test]
fn a_test_that_others_disturb_does_not_start_early() {
    let it = Marked::new();
    let mark = it.marks.path().join("unit");
    let size = || fs::metadata(&mark).unwrap().len();
    // The first time it fails, as if something had disturbed it.
    let disturbed = it.mark("unit") + "assert!(file.metadata().unwrap().len() > 1, \"disturbed\");";
    let library = LEAF.replace("println!(\"test fake::line ... ok\");", &disturbed);
    it.project.write("leaf/src/lib.rs", &library);
    it.project.write("plain/build.rs", &notices(&mark));
    it.ran(&[]);
    assert_eq!(size(), 2, "with others around, and then alone");

    it.project.write("leaf/src/lib.rs", &library.replace("a + b", "b + a"));
    it.project.write("plain/now", "");
    it.ran(&[]);
    assert_eq!(size(), 3);
}

#[test]
fn one_that_somebody_mends_can_still_be_disturbed_by_others() {
    let it = Marked::new();
    // It fails next to others, then alone, and after the edit next to others again. Alone it would pass by now.
    let fails = it.mark("unit") + "assert!(file.metadata().unwrap().len() > 3);";
    let library = LEAF.replace("println!(\"test fake::line ... ok\");", &fails);
    it.project.write("leaf/src/lib.rs", &library);
    let args = ["--no-fail-fast"];
    assert_eq!(ask(&quick(), &it.project, &args).0.outcome, Outcome::Failed);
    it.project.write("leaf/src/lib.rs", &library.replace("a + b", "b + a"));
    let (answer, said) = ask(&quick(), &it.project, &args);
    assert_eq!(answer.outcome, Outcome::Passed, "{said}");
}

#[test]
fn a_test_never_uses_a_program_from_before_the_edit() {
    let project = Project::new().unwrap();
    let says = |word: &str| project.write("plain/src/main.rs", &format!("fn main() {{\n    print!(\"{word}\");\n}}\n"));
    says("old");
    let test = "#[test]\nfn runs_it() {\n    let it = std::process::Command::new(\"../target/debug/plain\").output().unwrap();\n    std::fs::write(\"../target/ran\", \"\").unwrap();\n    assert_eq!(it.stdout, b\"old\");\n}\n";
    project.write("leaf/tests/outside.rs", test);
    project.write("plain/build.rs", &waits_for(&project.root().join("target/ran")));
    let args = ["--workspace"];
    assert_eq!(ask(&quick(), &project, &args).0.outcome, Outcome::Passed);

    fs::remove_file(project.root().join("target/ran")).unwrap();
    says("new");
    project.write("plain/now", "");
    project.write("leaf/tests/outside.rs", &format!("// Compiled again.\n{test}"));
    let (answer, said) = ask(&quick(), &project, &args);
    assert_eq!(answer.outcome, Outcome::Failed, "it passes only with the program from before: {said}");
}

/// Adds a library to the workspace.
fn add_library(project: &Project, name: &str, uses: &str, text: &str) {
    let manifest = |name: &str, uses: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n{uses}\n")
    };
    let members = format!("[workspace]\nmembers = [\"leaf\", \"plain\", \"{name}\"]\nresolver = \"3\"\n");
    project.write("Cargo.toml", &members);
    project.write(&format!("{name}/Cargo.toml"), &manifest(name, uses));
    project.write(&format!("{name}/src/lib.rs"), text);
}

#[test]
fn the_documentation_never_uses_a_library_from_before_the_edit() {
    let (project, mark) = (Project::new().unwrap(), tempfile::tempdir().unwrap().path().join("ran"));
    fs::create_dir(mark.parent().unwrap()).unwrap();
    add_library(&project, "helper", "", "pub fn three() -> u64 {\n    3\n}\n");
    let manifest = "[package]\nname = \"leaf\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n";
    project.write("leaf/Cargo.toml", &format!("{manifest}[dev-dependencies]\nhelper.path = \"../helper\"\n"));
    let example =
        format!("std::fs::write({mark:?}, \"\").unwrap();\n/// assert_eq!(leaf::add(1, 2), helper::three());");
    let library = LEAF.replace("assert_eq!(leaf::add(1, 2), 3);", &example);
    project.write("leaf/src/lib.rs", &library);
    project.write("helper/build.rs", &waits_for(&mark));
    assert_eq!(ask(&quick(), &project, &["--workspace"]).0.outcome, Outcome::Passed);

    fs::remove_file(&mark).unwrap();
    // To build `leaf` nobody needs the other one, which waits until the documentation has run.
    project.write("leaf/src/lib.rs", &library.replace("a + b", "b + a"));
    project.write("helper/src/lib.rs", "pub fn three() -> u64 {\n    4\n}\n");
    project.write("helper/now", "");
    let (answer, said) = ask(&quick(), &project, &["--workspace"]);
    fs::remove_dir_all(mark.parent().unwrap()).unwrap();
    assert_eq!(answer.outcome, Outcome::Failed, "it passes only with the library from before: {said}");
}

/// Leaves a program that Cargo starts in the place of rustc.
fn wrapper(project: &Project, script: &str) -> PathBuf {
    let wrapper = project.root().join("target/wrapper");
    project.write("target/wrapper", script);
    fs::set_permissions(&wrapper, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    wrapper
}

/// If it started before, it would run another time as soon as the program is there.
#[test]
fn a_test_waits_for_the_program_that_cargo_tells_it_about() {
    let it = Marked::new();
    let slow =
        "#!/bin/sh\ncase \"$*\" in *\"--crate-name plain \"*\"--crate-type bin \"*) sleep 2 ;; esac\nexec \"$@\"\n";
    let rustc_wrapper = Some(wrapper(&it.project, slow));
    let question = Question { rustc_wrapper, ..it.project.question(Action::Test, &["-p", "plain"]) };
    let test = fs::read_to_string(it.project.root().join("plain/tests/custom.rs")).unwrap();
    for edit in ["first", "second"] {
        it.project.write("plain/src/main.rs", &format!("fn main() {{\n    print!(\"{edit}\");\n}}\n"));
        it.project.write("plain/tests/custom.rs", &format!("// The {edit} time.\n{test}"));
        assert_eq!(it.ran_for(&question), ["custom"]);
    }
    assert_eq!(fs::read_to_string(it.marks.path().join("custom")).unwrap(), "xx");
}

#[test]
fn the_documentation_waits_for_all_the_code_that_it_uses() {
    let project = Project::new().unwrap();
    let text = LEAF.replace("leaf::", "above::").replace("a + b", "leaf::add(a, b)");
    add_library(&project, "above", "[dependencies]\nleaf.path = \"../leaf\"\n", &text);
    // Cargo goes on as soon as it hears what `leaf` shows to others. Its code comes much later.
    let slow = r#"#!/bin/sh
for it; do [ "$last" = --out-dir ] && out=$it; last=$it; done
case "$*" in *"--crate-name leaf "*"--crate-type lib "*) ;; *) exec "$@" ;; esac
"$@" 2> "$out/said"
ended=$?
mv "$out"/libleaf-*.rlib "$out/code"
cat "$out/said" >&2
sleep 2
mv "$out/code" "$(ls "$out"/libleaf-*.rmeta | sed 's/rmeta$/rlib/')"
exit $ended
"#;
    let rustc_wrapper = Some(wrapper(&project, slow));
    let question = Question { rustc_wrapper, ..project.question(Action::Test, &["--workspace"]) };
    for edit in ["a + b", "b + a"] {
        project.write("leaf/src/lib.rs", &LEAF.replace("a + b", edit));
        let mut said = Vec::new();
        let answer = quick().answer(&question, &AtomicBool::new(false), &mut |line| said.push(line.to_owned()));
        assert_eq!(answer.outcome, Outcome::Passed, "{said:#?}");
        assert!(!said.iter().any(|it| it.contains("alone")), "it started too early: {said:#?}");
    }
}

const GOOD: &str = "leaf::f0();";

/// Asks twice about two examples of the edition of 2021, which rustdoc does not compile together by itself, and has them run
/// both times. Says how many times that was together, and how many apart.
fn ways(examples: [&str; 2]) -> [(usize, usize); 2] {
    let project = Project::new().unwrap();
    let manifest = "[package]\nname = \"leaf\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    project.write("leaf/Cargo.toml", manifest);
    let example = |at: usize| format!("/// ```\n/// {}\n/// ```\npub fn f{at}() {{}}\n", examples[at]);
    project.write("leaf/src/lib.rs", &[example(0), example(1)].join("\n"));
    let args = &["-p", "leaf", "--doc"];
    let (stock, _) = ask(&Cargo::stock(), &project, args);
    ["first", "second"].map(|time| {
        project.write("leaf/that-it-may-read.txt", time);
        let (quick, said) = ask(&quick(), &project, args);
        assert_eq!((quick.exit_code, tests(&quick)), (stock.exit_code, tests(&stock)), "{said}");
        let together = said.matches("merged doctests compilation").count();
        (together, said.matches("running 2 tests").count() - together)
    })
}

#[test]
fn examples_are_compiled_together() {
    assert_eq!(ways([GOOD, "assert_eq!(1 + 1, 2);"]), [(1, 0), (1, 0)]);
    // rustdoc tries, and if they do not compile like that it goes on by itself.
    let only_apart = "mod inner {\n/// pub fn two() {}\n/// }\n/// use crate::inner::two;\n/// fn main() { two() }";
    assert_eq!(ways([GOOD, only_apart]), [(1, 0), (1, 0)]);
}

#[test]
fn an_example_that_fails_next_to_others_is_compiled_apart_before_we_believe_it() {
    assert_eq!(ways([GOOD, "assert_eq!(1, 2);"]), [(1, 1), (1, 0)], "the second time it is no surprise");
    let notices = "assert_eq!(module_path!(), \"rust_out\");";
    assert_eq!(ways([GOOD, notices]), [(1, 1), (0, 1)], "the second time nobody tries");
}

#[test]
fn a_failure_while_somebody_else_builds_there_says_nothing() {
    let project = Project::new().unwrap();
    // As if another Cargo made this program again, each time that it runs.
    let test = r#"#[test]
fn needs_what_is_not_there() {
    let program = std::env::current_exe().unwrap();
    let new = program.with_extension("new");
    std::fs::copy(&program, &new).unwrap();
    std::fs::rename(new, program).unwrap();
    panic!("extern location for middle does not exist");
}"#;
    project.write("leaf/tests/moved.rs", test);
    let (answer, said) = ask(&quick(), &project, &["-p", "leaf", "--test", "moved"]);
    let why = |it: &Outcome| matches!(it, Outcome::Unanswered(why) if why.contains("somebody else has built"));
    assert!(why(&answer.outcome), "{:?}\n{said}", answer.outcome);
}

#[test]
fn a_failure_is_never_remembered() {
    let project = Project::new().unwrap();
    project.write("leaf/tests/outside.rs", "#[test]\nfn fails() {\n    panic!(\"again\");\n}\n");
    for _ in 0..2 {
        let (answer, said) = ask(&quick(), &project, &["-p", "leaf"]);
        assert_eq!(answer.outcome, Outcome::Failed);
        assert!(said.contains("again"), "a person can read why, every time: {said}");
        let fails = answer.tests.iter().find(|it| it.name.as_deref() == Some("fails")).unwrap();
        assert_eq!((fails.result, fails.cached), (TestResult::Failed, false));
    }
}

#[test]
fn a_project_that_chooses_its_own_runner_is_left_alone() {
    let project = Project::new().unwrap();
    let runner = "[target.'cfg(unix)']\nrunner = \"nice\"\n";
    project.write(".cargo/more.toml", runner);
    for text in [runner, "include = [\"more.toml\"]\n", "build = { rustdoc = \"mine\" }\n"] {
        project.write(".cargo/config.toml", text);
        let (answer, _) = ask(&quick(), &project, &[]);
        let why = |it: &Outcome| matches!(it, Outcome::Unanswered(why) if why.contains("config.toml"));
        assert!(why(&answer.outcome), "{text}{:?}", answer.outcome);
    }
}
