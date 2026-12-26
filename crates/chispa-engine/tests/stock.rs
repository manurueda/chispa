//! The stock engine against the real Cargo.

use std::ffi::OsString;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use chispa_engine::kit::{self, LEAF, Project, is_before, tests};
use chispa_engine::{Action, Answer, Cargo, Engine, Outcome, Question};
use chispa_process::write_script;

/// Asks the stock engine, and checks that it ends as Cargo itself does.
fn ask(project: &Project, action: Action, args: &[&str]) -> (Answer, String) {
    let (answer, said) = kit::ask(&Cargo::stock(), &project.question(action, args));
    let mut plain = Command::new("cargo");
    plain
        .current_dir(project.root())
        .arg(action.name())
        .args(args)
        .env("CARGO_TARGET_DIR", project.root().join("target"));
    assert_eq!(answer.exit_code, plain.output().unwrap().status.code(), "{said}");
    (answer, said)
}

/// What the tests of the whole project say.
const ALL: [&str; 6] = [
    "doc-tests leaf leaf/src/lib.rs - add (line 1) Passed",
    "leaf/src/lib.rs tests::adds Passed",
    "leaf/src/lib.rs tests::panics Passed",
    "leaf/src/lib.rs tests::slow Ignored",
    "leaf/tests/outside.rs tests::adds Passed",
    "plain/tests/custom.rs * Passed",
];

#[test]
fn it_says_who_it_is() {
    let who = Cargo::stock().describe(Project::new().unwrap().root()).unwrap();
    assert_eq!((who.engine.as_str(), who.checks_borrows, who.runs_tests), ("stock", true, true));
    assert!(who.version.starts_with("1."), "{}", who.version);
    assert!(who.targets[0].contains('-'), "{:?}", who.targets);
}

#[test]
fn a_project_that_passes() {
    let (answer, _) = ask(&Project::new().unwrap(), Action::Test, &["--workspace"]);
    assert_eq!(answer.outcome, Outcome::Passed);
    assert_eq!(tests(&answer), ALL);
    assert!(answer.cpu_seconds > 0.0);
}

/// Whoever keeps what Cargo prints can want its bar in there too. What it says next is in the same line.
#[test]
fn a_bar_hides_nothing_of_what_cargo_says() {
    let project = Project::new().unwrap();
    let bar = [("CARGO_TERM_PROGRESS_WHEN", "always"), ("CARGO_TERM_PROGRESS_WIDTH", "80")];
    let ask = |action, args: &[&str], denies_warnings| {
        let variables = bar.map(|(name, value)| (name.into(), value.into())).into();
        let question = Question { variables, denies_warnings, ..project.question(action, args) };
        Cargo::stock().answer(&question, &AtomicBool::new(false), &mut |_| ())
    };
    assert_eq!(tests(&ask(Action::Test, &["--workspace"], false)), ALL);
    project.write("leaf/src/lib.rs", &format!("use std::fs;\n\n{LEAF}"));
    let answer = ask(Action::Check, &["-p", "leaf"], true);
    assert_eq!(answer.outcome, Outcome::Failed, "nobody uses that, and here it is too much that the compiler warns");
}

#[test]
fn the_names_are_the_same_through_a_link() {
    let (project, elsewhere) = (Project::new().unwrap(), tempfile::tempdir().unwrap());
    let link = elsewhere.path().join("link");
    std::os::unix::fs::symlink(project.root(), &link).unwrap();
    let question = project.question(Action::Test, &["-p", "leaf", "--test", "outside"]);
    let question = Question { root: link.clone(), dir: link, ..question };
    let answer = Cargo::stock().answer(&question, &AtomicBool::new(false), &mut |_| ());
    assert_eq!(tests(&answer), ["leaf/tests/outside.rs tests::adds Passed"]);
}

#[test]
fn the_names_are_the_same_if_cargo_says_more() {
    let project = Project::new().unwrap();
    let names = |more: &[&str]| tests(&ask(&project, Action::Test, &[&["--workspace"], more].concat()).0);
    let few = names(&[]);
    for more in ["-v", "-vv"] {
        assert_eq!(names(&[more]), few, "{more}");
    }
}

#[test]
fn a_test_that_fails_and_one_that_crashes() {
    let project = Project::new().unwrap();
    project.write("leaf/src/lib.rs", &LEAF.replace("a + b", "a"));
    let (answer, said) = ask(&project, Action::Test, &["-p", "leaf", "--lib"]);
    assert_eq!(answer.outcome, Outcome::Failed);
    assert_eq!(tests(&answer)[0], "leaf/src/lib.rs tests::adds Failed");
    assert_eq!(answer.tests.len(), 3, "the line that looks like a result does not count");
    assert!(said.contains("left: 1"), "a person sees why: {said}");

    project.write("leaf/src/lib.rs", &LEAF.replace("panic!()", "std::process::abort()"));
    let (answer, _) = ask(&project, Action::Test, &["-p", "leaf", "--lib"]);
    assert_eq!((answer.outcome.clone(), tests(&answer)), (Outcome::Failed, vec!["leaf/src/lib.rs * Failed".into()]));
}

#[test]
fn a_program_that_rustc_refuses() {
    let project = Project::new().unwrap();
    project.write("leaf/src/lib.rs", "pub fn add(a: u64, b: u64) -> u64 {\n    a + \"x\"\n}\n");
    for action in [Action::Check, Action::Build, Action::Test] {
        let (answer, said) = ask(&project, action, &[]);
        assert_eq!((answer.outcome, answer.errors.len()), (Outcome::Failed, 1), "{said}");
        assert_eq!(answer.errors[0].code.as_deref(), Some("E0277"));
        assert_eq!(answer.errors[0].at.as_deref(), Some("leaf/src/lib.rs:2"));
        assert!(said.contains("cannot add"), "{said}");
    }
}

#[test]
fn what_is_not_about_the_code_is_not_an_answer() {
    let project = Project::new().unwrap();
    project.write("leaf/build.rs", "fn main() {\n    std::process::exit(1)\n}\n");
    let (answer, _) = ask(&project, Action::Check, &[]);
    assert!(
        matches!(&answer.outcome, Outcome::Unanswered(why) if why.contains("build command")),
        "{:?}",
        answer.outcome
    );
}

#[test]
fn another_program_can_take_the_place_of_rustc() {
    let helper = std::env::current_exe().unwrap();
    let engines: [&dyn Engine; 2] = [&Cargo::stock(), &chispa_engine::Quick::new(Cargo::stock(), helper)];
    for engine in engines {
        let project = Project::new().unwrap();
        let wrapper = project.root().join("wrapper");
        write_script(&wrapper, "#!/bin/sh\necho \"$*\" >> \"${0%/*}/log\"\nexec \"$@\"\n").unwrap();
        let question = Question { rustc_wrapper: Some(wrapper), ..project.question(Action::Test, &["-p", "leaf"]) };
        let (_, said) = kit::ask(engine, &question);
        let log = std::fs::read_to_string(project.root().join("log")).unwrap_or_default();
        assert!(log.contains("--crate-name leaf"), "{log}\n{said}");
    }
}

/// A test may start Cargo too, and it has to find the same world as without us.
#[test]
fn tests_do_not_see_what_took_the_place_of_rustc() {
    let project = Project::new().unwrap();
    let sees_nothing = "assert!(std::env::vars_os().all(|it| it.1 != \"/usr/bin/env\"));";
    project.write("leaf/tests/outside.rs", &format!("#[test]\nfn sees_nothing() {{\n    {sees_nothing}\n}}\n"));
    let question = project.question(Action::Test, &["-p", "leaf", "--test", "outside"]);
    let question = Question { rustc_wrapper: Some("/usr/bin/env".into()), ..question };
    let answer = Cargo::stock().answer(&question, &AtomicBool::new(false), &mut |_| ());
    assert_eq!(tests(&answer), ["leaf/tests/outside.rs sees_nothing Passed"]);
}

#[test]
fn everything_goes_where_the_question_says() {
    let project = Project::new().unwrap();
    project.write(".cargo/config.toml", "[build]\ntarget-dir = \"one\"\nbuild-dir = \"two\"\n");
    let answer = project.ask(&Cargo::stock(), Action::Build, &["--config", "build.build-dir='three'"]);
    let is_there = |name| project.root().join(name).exists();
    let there = ["target", "one", "two", "three"].map(is_there);
    assert_eq!((answer.outcome, there), (Outcome::Passed, [true, false, false, false]));
}

#[test]
fn it_knows_where_cargo_puts_what_it_builds() {
    let project = Project::new().unwrap();
    let root = project.root();
    // Whoever runs this may have chosen another place for everything.
    let usual = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), Into::into);
    assert_eq!(Cargo::places(&root.join("leaf"), &[]), Ok([usual.clone(), usual.clone()]));
    project.write(".cargo/config.toml", "[build]\nbuild-dir = \"/fast\"\n");
    let fast = if is_before(91) { usual.clone() } else { "/fast".into() };
    assert_eq!(Cargo::places(root, &[]), Ok([usual, fast]));
    project.write("Cargo.toml", "nonsense");
    assert!(Cargo::places(root, &[]).unwrap_err().contains("Cargo.toml"));
}

#[test]
fn it_knows_whether_cargo_takes_every_package() {
    let project = Project::new().unwrap();
    let takes_all = |dir: &str, args: &[&str]| {
        let args: Vec<_> = args.iter().map(OsString::from).collect();
        Cargo::takes_all(&project.root().join(dir), &args)
    };
    assert_eq!(takes_all("", &["--release", "--", "--manifest-path", "leaf/Cargo.toml"]), Ok(true));
    for (dir, args) in [("leaf", &[][..]), ("leaf/src", &[]), ("", &["--manifest-path", "leaf/Cargo.toml"])] {
        assert_eq!(takes_all(dir, args), Ok(false), "{dir} {args:?}");
    }
    let members = "[workspace]\nmembers = [\"leaf\", \"plain\"]\nresolver = \"3\"\n";
    project.write("Cargo.toml", &format!("{members}default-members = [\"leaf\"]\n"));
    assert_eq!(takes_all("", &[]), Ok(false), "the project wants only one of them");
    project.write("Cargo.toml", &format!("{members}[package]\nname = \"top\"\n"));
    project.write("src/lib.rs", "");
    assert_eq!(takes_all("", &[]), Ok(false), "at the top there is a package too");
    project.write("Cargo.toml", "[workspace]\n[package]\nname = \"top\"\n");
    assert_eq!(takes_all("", &[]), Ok(true), "there is no other one");
    project.write("Cargo.toml", "nonsense");
    assert!(takes_all("", &[]).unwrap_err().contains("Cargo.toml"));
}
