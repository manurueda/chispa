//! What any engine has to do to be asked anything: the rules, and a project to try them on.
//!
//! Each rule is a question with a known answer. An engine may always say that it cannot tell, except
//! about the plain project: one that cannot answer even that is of no use.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use crate::{Action, Answer, Cargo, Engine, Outcome, Question, Test, TestResult};

/// Something that every engine must do.
pub struct Rule {
    /// In a few words.
    pub name: &'static str,
    check: fn(&dyn Engine, &Project) -> Result<(), String>,
}

impl Rule {
    /// Tries the rule on a project of its own. The error says how the engine broke it.
    pub fn check(&self, engine: &dyn Engine) -> Result<(), String> {
        let project = Project::new().map_err(|error| format!("could not write the project: {error}"))?;
        (self.check)(engine, &project)
    }
}

/// Asks an engine, and says too what whoever waits has read.
pub fn ask(engine: &dyn Engine, question: &Question) -> (Answer, String) {
    let mut said = String::new();
    let answer = engine.answer(question, &AtomicBool::new(false), &mut |line| said += &format!("{line}\n"));
    (answer, said)
}

/// Each test of an answer as `program name result`, sorted, with `*` for a whole program.
pub fn tests(answer: &Answer) -> Vec<String> {
    let show = |it: &Test| {
        format!("{} {} {:?}", it.program.as_deref().unwrap_or("?"), it.name.as_deref().unwrap_or("*"), it.result)
    };
    let mut tests: Vec<_> = answer.tests.iter().map(show).collect();
    tests.sort();
    tests
}

/// Whether the Rust of whoever runs this is older than 1.`minor`. A test about what that version brought stands aside.
pub fn is_before(minor: u32) -> bool {
    Cargo::stock().release(Path::new(".")).is_some_and(|it| it < minor)
}

/// Every rule.
pub const RULES: &[Rule] = &[
    Rule { name: "says who it is", check: says_who_it_is },
    Rule { name: "answers about a plain project", check: answers_about_a_plain_project },
    Rule { name: "names the test that fails", check: names_the_test_that_fails },
    Rule { name: "refuses wrong types", check: refuses_wrong_types },
    Rule { name: "checks borrows if it says so", check: checks_borrows_if_it_says_so },
    Rule { name: "answers about the source as it is now", check: answers_about_now },
    Rule { name: "runs everything again if asked", check: runs_everything_again_if_asked },
    Rule { name: "does not pass what it could not do", check: does_not_pass_what_it_could_not_do },
    Rule { name: "does not blame the program for what it lacks", check: does_not_blame_the_program },
    Rule { name: "leaves the source alone", check: leaves_the_source_alone },
    Rule { name: "builds where it is told", check: builds_where_it_is_told },
    Rule { name: "tells the tests where to put what they need for a moment", check: tells_the_tests_where },
    Rule { name: "stops when asked, with everything it started", check: stops_when_asked },
];

fn says_who_it_is(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    let first = engine.describe(project.root())?;
    let answered = project.ask(engine, Action::Check, &[]).engine.ok_or("its answer does not say who gave it")?;
    let known = !first.engine.is_empty() && !first.version.is_empty();
    ensure(known && first == answered, || format!("it says it is {first:?}, and then {answered:?}"))
}

fn answers_about_a_plain_project(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    if !engine.describe(project.root())?.runs_tests {
        let outcome = project.ask(engine, Action::Check, &[]).outcome;
        return ensure(outcome == Outcome::Passed, || format!("it is valid, and the engine says {outcome:?}"));
    }
    let answer = project.ask(engine, Action::Test, &["--workspace"]);
    ensure(answer.outcome == Outcome::Passed, || format!("a plain project that passes: {:?}", answer.outcome))?;
    let found = |program, name| find(&answer, program, name);
    ensure(found("leaf/src/lib.rs", "tests::adds") == Some(TestResult::Passed), || "tests::adds is missing".into())?;
    ensure(found("leaf/src/lib.rs", "tests::slow") == Some(TestResult::Ignored), || "tests::slow is ignored".into())?;
    ensure(found("leaf/tests/outside.rs", "tests::adds") == Some(TestResult::Passed), || {
        "two programs have a test with the same name, and one is missing".into()
    })
}

fn names_the_test_that_fails(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    project.write("leaf/src/lib.rs", &LEAF.replace("a + b", "a - b.min(a)"));
    let answer = project.ask(engine, Action::Test, &["-p", "leaf", "--lib"]);
    if let Outcome::Unanswered(_) = answer.outcome {
        return Ok(());
    }
    let result = find(&answer, "leaf/src/lib.rs", "tests::adds");
    ensure(answer.outcome == Outcome::Failed && result == Some(TestResult::Failed), || {
        format!("a test that fails: {:?}, and tests::adds {result:?}", answer.outcome)
    })
}

fn refuses_wrong_types(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    project.write("leaf/src/lib.rs", "pub fn add(a: u64, b: u64) -> u64 {\n    a + b;\n}\n");
    refuses(&project.ask(engine, Action::Check, &[]), "E0308")
}

fn checks_borrows_if_it_says_so(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    if !engine.describe(project.root())?.checks_borrows {
        return Ok(());
    }
    let moved = "pub fn add(a: u64, b: u64) -> u64 {\n    let c = vec![a];\n    drop(c);\n    c[0] + b\n}\n";
    project.write("leaf/src/lib.rs", moved);
    refuses(&project.ask(engine, Action::Check, &[]), "E0382")
}

fn answers_about_now(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    let wrong = LEAF.replace("a + b", "a + b + 1");
    for (step, text, expected) in [
        ("at first", LEAF, Outcome::Passed),
        ("after an edit", &wrong, Outcome::Failed),
        ("undone", LEAF, Outcome::Passed),
    ] {
        project.write("leaf/src/lib.rs", text);
        let outcome = project.ask(engine, Action::Test, &["-p", "leaf", "--lib"]).outcome;
        let honest = matches!(outcome, Outcome::Unanswered(_)) || outcome == expected;
        ensure(honest, || format!("{step} it should be {expected:?}, and it says {outcome:?}"))?;
    }
    Ok(())
}

fn runs_everything_again_if_asked(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    project.ask(engine, Action::Test, &["--workspace"]);
    let question = Question { again: true, ..project.question(Action::Test, &["--workspace"]) };
    let answer = engine.answer(&question, &AtomicBool::new(false), &mut |_| ());
    let reused = answer.tests.iter().find(|it| it.cached);
    ensure(reused.is_none(), || format!("it had to run everything, and it reused {reused:?}"))
}

fn does_not_pass_what_it_could_not_do(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    let answer = project.ask(engine, Action::Test, &["-p", "there-is-no-such-package"]);
    ensure(matches!(answer.outcome, Outcome::Unanswered(_)), || format!("no such package: {:?}", answer.outcome))
}

fn does_not_blame_the_program(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    project.write("leaf/tests/hard.rs", HARD);
    let action = if engine.describe(project.root())?.runs_tests { Action::Test } else { Action::Check };
    let outcome = project.ask(engine, action, &["-p", "leaf", "--test", "hard"]).outcome;
    ensure(outcome != Outcome::Failed, || "there is nothing wrong in the program, and it says that it fails".into())
}

fn leaves_the_source_alone(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    let before = project.files();
    for action in [Action::Check, Action::Build, Action::Test] {
        project.ask(engine, action, &[]);
    }
    let after = project.files();
    let changed: Vec<_> = before.iter().chain(&after).filter(|(k, _)| before.get(*k) != after.get(*k)).collect();
    ensure(changed.is_empty(), || format!("it changed {}", changed[0].0.display()))
}

fn builds_where_it_is_told(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    let place = project.root().join("somewhere else");
    let question = Question { target_dir: Some(place), ..project.question(Action::Check, &[]) };
    engine.answer(&question, &AtomicBool::new(false), &mut |_| ());
    ensure(!project.root().join("target").exists(), || "it built where the project does".into())
}

fn tells_the_tests_where(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    let place = project.root().join("target/only for this");
    // Whoever asks has made it already, and an older rustc puts there what it needs to link.
    fs::create_dir_all(&place).map_err(|error| format!("could not make the directory: {error}"))?;
    let test =
        format!("#[test]\nfn is_there() {{\n    assert_eq!(std::env::temp_dir().to_str(), Some({place:?}));\n}}\n");
    project.write("leaf/tests/outside.rs", &test);
    let args = ["-p", "leaf", "--test", "outside"];
    let question = Question { temporary: Some(place), ..project.question(Action::Test, &args) };
    let outcome = engine.answer(&question, &AtomicBool::new(false), &mut |_| ()).outcome;
    ensure(outcome != Outcome::Failed, || "the tests did not hear where their temporary directory is".into())
}

fn stops_when_asked(engine: &dyn Engine, project: &Project) -> Result<(), String> {
    project.write(
        "leaf/tests/outside.rs",
        "#[test]\nfn waits() {\n    std::thread::sleep(std::time::Duration::from_secs(300));\n}\n",
    );
    let question = project.question(Action::Test, &["-p", "leaf", "--test", "outside"]);
    let stop = AtomicBool::new(false);
    let answer = thread::scope(|scope| {
        let answer = scope.spawn(|| engine.answer(&question, &stop, &mut |_| ()));
        // It counts only if the test is running. An engine that cannot run it has nothing to stop.
        while project.processes().is_empty() && !answer.is_finished() {
            thread::sleep(Duration::from_millis(50));
        }
        stop.store(true, Ordering::Relaxed);
        let asked = Instant::now();
        while !answer.is_finished() && asked.elapsed() < Duration::from_secs(20) {
            thread::sleep(Duration::from_millis(20));
        }
        let late = !answer.is_finished();
        // So that we end too, whatever the engine does.
        project.processes().iter().filter(|_| late).for_each(|pid| kill(pid));
        (!late).then(|| answer.join().expect("an engine does not panic")).ok_or("20 seconds later it was still going")
    })?;
    ensure(matches!(answer.outcome, Outcome::Unanswered(_)), || format!("stopped halfway: {:?}", answer.outcome))?;
    thread::sleep(Duration::from_millis(200));
    let left = project.processes();
    left.iter().for_each(|pid| kill(pid));
    ensure(left.is_empty(), || format!("it left {} processes running", left.len()))
}

fn refuses(answer: &Answer, code: &str) -> Result<(), String> {
    let named = answer.errors.iter().any(|it| {
        it.code.as_deref() == Some(code) && it.at.as_deref().is_some_and(|at| at.starts_with("leaf/src/lib.rs:"))
    });
    match answer.outcome {
        Outcome::Unanswered(_) => Ok(()),
        Outcome::Failed if named => Ok(()),
        ref other => {
            Err(format!("it should refuse it with {code} and the place, and it says {other:?}, {:?}", answer.errors))
        }
    }
}

fn find(answer: &Answer, program: &str, name: &str) -> Option<TestResult> {
    let is_it = |it: &&crate::Test| it.program.as_deref() == Some(program) && it.name.as_deref() == Some(name);
    answer.tests.iter().find(is_it).map(|it| it.result)
}

fn ensure(kept: bool, otherwise: impl FnOnce() -> String) -> Result<(), String> {
    if kept { Ok(()) } else { Err(otherwise()) }
}

fn kill(pid: &str) {
    let _ = Command::new("kill").args(["-9", pid]).status();
}

/// A small workspace with one of everything, in a directory of its own. All of it passes.
pub struct Project {
    dir: tempfile::TempDir,
    root: PathBuf,
}

const FILES: &[(&str, &str)] = &[
    ("Cargo.toml", "[workspace]\nmembers = [\"leaf\", \"plain\"]\nresolver = \"3\"\n"),
    // Exactly as Cargo writes it, or Cargo would write it again.
    ("Cargo.lock", LOCK),
    ("leaf/Cargo.toml", "[package]\nname = \"leaf\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
    ("leaf/src/lib.rs", LEAF),
    (
        "leaf/tests/outside.rs",
        "mod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(leaf::add(2, 2), 4);\n    }\n}\n",
    ),
    (
        "plain/Cargo.toml",
        "[package]\nname = \"plain\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[[test]]\nname = \"custom\"\nharness = false\n",
    ),
    ("plain/src/main.rs", "fn main() {}\n"),
    ("plain/tests/custom.rs", "fn main() {\n    println!(\"my own harness\");\n}\n"),
];

const LOCK: &str = r#"# This file is automatically @generated by Cargo.
# It is not intended for manual editing.
version = 4

[[package]]
name = "leaf"
version = "0.1.0"

[[package]]
name = "plain"
version = "0.1.0"
"#;

/// The library of the project, to be edited by whoever tries something.
pub const LEAF: &str = r#"/// ```
/// assert_eq!(leaf::add(1, 2), 3);
/// ```
pub fn add(a: u64, b: u64) -> u64 {
    a + b
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds() {
        println!("test fake::line ... ok");
        assert_eq!(super::add(1, 2), 3);
    }

    #[test]
    #[ignore = "slow"]
    fn slow() {}

    #[test]
    #[should_panic]
    fn panics() {
        panic!()
    }
}
"#;

/// Right, and hard for a young compiler: what a panic leaves clean behind it, assembly, and instructions that only some
/// processors have.
const HARD: &str = r#"use std::arch::asm;
use std::sync::atomic::{AtomicU32, Ordering};

static CLEANED: AtomicU32 = AtomicU32::new(0);

struct Cleans;

impl Drop for Cleans {
    fn drop(&mut self) {
        CLEANED.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn a_panic_can_be_caught_and_cleans_up() {
    let caught = std::panic::catch_unwind(|| {
        let _cleans = Cleans;
        panic!("on purpose");
    });
    assert!(caught.is_err());
    assert_eq!(CLEANED.load(Ordering::Relaxed), 1);
}

#[test]
fn there_is_assembly() {
    let copy: u64;
    // Both processors call it that.
    unsafe { asm!("mov {0}, {1}", out(reg) copy, in(reg) 7_u64) };
    assert_eq!(copy, 7);
}

#[test]
#[cfg(target_arch = "aarch64")]
fn many_are_added_at_once() {
    use std::arch::aarch64::{vaddvq_u8, vdupq_n_u8};
    assert_eq!(unsafe { vaddvq_u8(vdupq_n_u8(3)) }, 48);
}

#[test]
#[cfg(target_arch = "x86_64")]
fn many_are_added_at_once() {
    use std::arch::x86_64::{_mm_cvtsi128_si64, _mm_sad_epu8, _mm_set1_epi8, _mm_setzero_si128};
    assert_eq!(unsafe { _mm_cvtsi128_si64(_mm_sad_epu8(_mm_set1_epi8(3), _mm_setzero_si128())) }, 24);
}
"#;

impl Project {
    /// Writes the project.
    pub fn new() -> io::Result<Self> {
        let dir = tempfile::tempdir()?;
        // On macOS the temporary directory is behind a link, and Cargo shows the real one.
        let root = dir.path().canonicalize()?;
        let project = Self { dir, root };
        FILES.iter().for_each(|(path, text)| project.write(path, text));
        Ok(project)
    }

    /// Where it is.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Writes one of its files.
    pub fn write(&self, path: &str, text: &str) {
        let path = self.dir.path().join(path);
        let folder = path.parent().expect("a file of the project is in a folder");
        fs::create_dir_all(folder).and_then(|()| fs::write(&path, text)).expect("our own directory is writable");
    }

    /// A question about the whole of it.
    pub fn question(&self, action: Action, args: &[&str]) -> Question {
        Question { target_dir: Some(self.root.join("target")), ..Question::new(&self.root, action, args) }
    }

    /// Asks an engine and waits.
    pub fn ask(&self, engine: &dyn Engine, action: Action, args: &[&str]) -> Answer {
        engine.answer(&self.question(action, args), &AtomicBool::new(false), &mut |_| ())
    }

    /// Everything except what was built.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let (mut files, mut pending) = (BTreeMap::new(), vec![self.root.clone()]);
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() && path != self.root.join("target") {
                    pending.push(path);
                } else if path.is_file() {
                    let name = path.strip_prefix(&self.root).unwrap_or(&path).to_owned();
                    files.insert(name, fs::read(path).unwrap_or_default());
                }
            }
        }
        files
    }

    /// The programs built from it that are running now.
    fn processes(&self) -> Vec<String> {
        let output = Command::new("ps").args(["-axo", "pid=,command="]).output();
        let text = output.map(|it| String::from_utf8_lossy(&it.stdout).into_owned()).unwrap_or_default();
        let built = self.root.join("target").display().to_string();
        let ours = text.lines().filter_map(|line| line.trim_start().split_once(' '));
        ours.filter(|(_, command)| command.trim_start().starts_with(&built)).map(|(pid, _)| pid.into()).collect()
    }
}
