//! The quick engine when it already knows what Cargo would do, with real projects and the real Cargo.

mod common;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use std::{mem, thread};

use chispa_engine::kit::{Project, RULES};
use chispa_engine::{Action, Answer, Around, Cargo, Description, Engine, Outcome, Question, Quick, Reason};
use common::{Desk, LEAF};

/// What there is in the workspace besides the usual project: all the kinds of things that Cargo builds, one above
/// another.
///
/// The script that writes a source waits a little. On Linux the clock that dates files stands still for some milliseconds,
/// and one that is as new as the start of rustc counts as an edit.
const FILES: &[(&str, &str)] = &[
    ("Cargo.toml", "[workspace]\nmembers = [\"leaf\", \"plain\", \"crates/*\"]\nresolver = \"3\"\n"),
    ("shared.rs", "pub fn shared() -> u64 {\n    5\n}\n"),
    (
        "crates/macros/Cargo.toml",
        "[package]\nname = \"macros\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\nproc-macro = true\n",
    ),
    (
        "crates/macros/src/lib.rs",
        r#"#[proc_macro]
pub fn answer(_: proc_macro::TokenStream) -> proc_macro::TokenStream {
    println!("a macro says something");
    // What somebody does at this moment.
    if let Ok(now) = std::fs::read_to_string("now") {
        let (path, text) = now.split_once('\n').unwrap();
        std::fs::write(path, text).unwrap();
        std::fs::remove_file("now").unwrap();
    }
    if std::path::Path::new("crash").exists() {
        std::process::exit(7);
    }
    "42".parse().unwrap()
}
"#,
    ),
    (
        "crates/middle/Cargo.toml",
        "[package]\nname = \"middle\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\nloud = []\n\n\
         [dependencies]\nleaf.path = \"../../leaf\"\nmacros.path = \"../macros\"\n\n\
         [[bin]]\nname = \"middle-tool\"\npath = \"src/tool.rs\"\n",
    ),
    (
        "crates/middle/src/lib.rs",
        r#"#[path = "../../../shared.rs"]
mod shared;

/// ```
/// assert_eq!(middle::double(2), 4);
/// ```
pub fn double(a: u64) -> u64 {
    let unused = 1;
    leaf::add(a, a)
}

pub fn text() -> &'static str {
    include_str!("text.txt")
}

pub const LOUD: bool = cfg!(feature = "loud");

#[cfg(test)]
mod tests {
    #[test]
    fn all() {
        assert_eq!((super::double(2), super::shared::shared()), (4, 5));
        assert_eq!((macros::answer!(), super::text()), (42, "text\n"));
    }
}
"#,
    ),
    ("crates/middle/src/text.txt", "text\n"),
    ("crates/middle/src/tool.rs", "fn main() {\n    println!(\"{}\", middle::double(3));\n}\n"),
    ("crates/middle/examples/show.rs", "fn main() {\n    println!(\"{}\", middle::double(4));\n}\n"),
    (
        "crates/middle/tests/tool.rs",
        r#"#[test]
fn it_doubles() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_middle-tool")).output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "6\n");
}
"#,
    ),
    ("crates/native/Cargo.toml", "[package]\nname = \"native\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
    (
        "crates/native/build.rs",
        r#"fn main() {
    println!("cargo::rerun-if-changed=input.txt");
    println!("cargo::warning=this is what the script thinks");
    let input = std::fs::read_to_string("input.txt").unwrap();
    let place = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("made.rs");
    std::fs::write(place, format!("pub const MADE: u64 = {};\n", input.trim())).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
}
"#,
    ),
    ("crates/native/input.txt", "3\n"),
    (
        "crates/native/src/lib.rs",
        r#"#[path = "../../../shared.rs"]
mod shared;

include!(concat!(env!("OUT_DIR"), "/made.rs"));

pub fn made() -> u64 {
    MADE + shared::shared()
}

#[test]
fn it_is_made() {
    assert_eq!(made(), 8);
}
"#,
    ),
    ("crates/loose/Cargo.toml", "[package]\nname = \"loose\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
    (
        "crates/loose/build.rs",
        r#"fn main() {
    println!("cargo::rustc-env=LOOSE={}", std::fs::read_to_string("data/loose.txt").unwrap().trim());
}
"#,
    ),
    ("crates/loose/data/loose.txt", "loose\n"),
    ("crates/loose/src/lib.rs", "#[test]\nfn it_is_loose() {\n    assert_eq!(env!(\"LOOSE\"), \"loose\");\n}\n"),
    (
        "crates/top/Cargo.toml",
        "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [dependencies]\nmiddle.path = \"../middle\"\nnative.path = \"../native\"\n",
    ),
    (
        "crates/top/src/lib.rs",
        "/// ```\n/// assert_eq!(top::all(), 16);\n/// ```\npub fn all() -> u64 {\n    middle::double(4) + native::made()\n}\n\n\
         #[test]\nfn it_is_all() {\n    assert_eq!(all(), 16);\n}\n",
    ),
];

/// In these tests this is one of the variables that only say something about the terminal: it is not in the name of
/// what is around. It is called like ours, because those are the only ones that somebody can give with a question and
/// that do not make it another one.
const TERMINAL: &str = "CHISPA_TERMINAL";

const AROUND: Around = Around { name: [7; 32], covers: |it| it != TERMINAL };

/// A workspace where somebody asks the quick engine, and hears why Cargo has to build.
struct Place {
    project: Project,
    quick: Quick,
    reasons: Arc<Mutex<Vec<Reason>>>,
}

impl Place {
    fn new() -> Self {
        let reasons = Arc::new(Mutex::new(Vec::new()));
        let hear = reasons.clone();
        let quick = Quick::new(Cargo::stock(), env!("CARGO_BIN_EXE_chispa").into());
        let quick = quick.observed(move |it| hear.lock().unwrap().push(it.clone()));
        let project = Project::new().unwrap();
        FILES.iter().for_each(|(path, text)| project.write(path, text));
        Self { project, quick, reasons }
    }

    /// The same, when somebody has already asked, and the next one can do without Cargo.
    fn asked(args: &[&str]) -> Self {
        let it = Self::new();
        // The first time Cargo writes its lock file.
        let reasons = [0, 1, 2].map(|_| it.ask_this(&it.question(args)).2.as_ref().map(number));
        assert_eq!(reasons, [Some(NEW), Some(SETTING), None]);
        it
    }

    /// Writes a file, and then waits as that script does, and for the same reason.
    fn write(&self, path: &str, text: &str) {
        self.project.write(path, text);
        thread::sleep(Duration::from_millis(20));
    }

    fn replace(&self, path: &str, old: &str, new: &str) {
        let text = fs::read_to_string(self.path(path)).unwrap();
        assert!(text.contains(old), "{path} has no {old}");
        self.write(path, &text.replace(old, new));
    }

    /// Edits the crate in the middle, and somebody else edits another file when rustc has already read that one.
    fn edit_while_it_is_compiled(&self, path: &str, text: &str) {
        self.replace("crates/middle/src/lib.rs", "let unused = 1", "let unused = 1 + 1");
        self.write("now", &format!("{path}\n{text}"));
    }

    fn path(&self, path: &str) -> PathBuf {
        self.project.root().join(path)
    }

    /// The code of a crate, for all that needs it.
    fn libraries(&self, name: &str) -> impl Iterator<Item = PathBuf> {
        let homes = fs::read_dir(self.path("target/chispa/debug/build").join(name)).unwrap();
        let files = homes.flat_map(|it| fs::read_dir(it.unwrap().path().join("out")).into_iter().flatten());
        files.map(|it| it.unwrap().path()).filter(|it| it.extension().is_some_and(|it| it == "rlib"))
    }

    /// As the command asks: with somebody in the place of rustc who remembers what it has compiled.
    fn question(&self, args: &[&str]) -> Question {
        let place = |name: &str, path: &str| (name.into(), self.path(path).into());
        Question {
            target_dir: Some(self.path("target/chispa")),
            around: Some(AROUND),
            rustc_wrapper: Some(env!("CARGO_BIN_EXE_chispa").into()),
            variables: vec![place("CHISPA_CACHE_DIR", "target/cache"), place("CHISPA_RELINK", "target/chispa/relink")],
            ..self.project.question(Action::Test, args)
        }
    }

    /// Asks, and gives the answer, what a person has read, and why Cargo had to build, if it did.
    fn ask_this(&self, question: &Question) -> (Answer, String, Option<Reason>) {
        let (answer, said) = ask(&self.quick, question);
        let mut reasons = mem::take(&mut *self.reasons.lock().unwrap());
        assert!(reasons.len() <= 1, "{reasons:?}");
        (answer, said, reasons.pop())
    }

    /// Why Cargo had to build, if it did. Whoever it was, the answer has to be the one of stock Rust.
    fn why(&self, args: &[&str]) -> Option<Reason> {
        self.why_this(&self.question(args))
    }

    fn why_this(&self, question: &Question) -> Option<Reason> {
        let (quick, said, reason) = self.ask_this(question);
        let (stock, they_said) = self.ask_stock(question);
        let part = |it: &Answer| (it.outcome.clone(), tests(it), it.errors.clone(), it.exit_code, it.warnings);
        assert_eq!(part(&quick), part(&stock), "{reason:?}\n{said}\nand stock:\n{they_said}");
        reason
    }

    /// The same question for stock Rust, which builds in another place, and what a person reads.
    fn ask_stock(&self, question: &Question) -> (Answer, String) {
        let mut theirs = Question { target_dir: Some(self.path("target")), rustc_wrapper: None, ..question.clone() };
        theirs.variables.retain(|it| it.0 == TERMINAL || !it.0.as_encoded_bytes().starts_with(b"CHISPA_"));
        ask(&Cargo::stock(), &theirs)
    }

    fn is_known(&self, args: &[&str]) {
        assert_eq!(self.why(args), None);
    }
}

fn ask(engine: &dyn Engine, question: &Question) -> (Answer, String) {
    let mut said = String::new();
    let answer = engine.answer(question, &AtomicBool::new(false), &mut |line| {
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

/// Everything but the documentation, which takes as long as the rest.
const ALL_TESTS: &[&str] = &["--tests"];

/// Where the engine keeps what it knows. The first one has a file for each question, and the others are in the home of
/// each thing that is built.
const PLANS: &str = "target/chispa/plans-4";
const UNIT: &str = "unit-3.chispa";
const RECIPE: &str = "recipe-2.chispa";

const NEW: usize = 2;
const SETTING: usize = 3;
/// How many reasons there are.
const ALL: usize = 15;

/// A number for each reason. Whoever adds one has to say here how somebody gets to it, in the test below.
fn number(reason: &Reason) -> usize {
    match reason {
        Reason::Unprepared => 0,
        Reason::Argument(_) => 1,
        Reason::New => NEW,
        Reason::Setting(_) => SETTING,
        Reason::Names => 4,
        Reason::Watched(_) => 5,
        Reason::Output(_) => 6,
        Reason::Edited(_) => 7,
        Reason::Outside(_) => 8,
        Reason::Unread(_) => 9,
        Reason::Restless(_) => 10,
        Reason::Variable(_) => 11,
        Reason::Script(_) => 12,
        Reason::Failed(_) => 13,
        Reason::Aside => 14,
    }
}

/// The same without how long things took, the order in which tests ended, and what other projects were doing.
fn timeless(said: &str) -> Vec<String> {
    let is_time = |it: &str| it.starts_with(|it: char| it.is_ascii_digit()) && it.trim_end_matches(';').ends_with('s');
    let timeless =
        |line: &str| line.split(' ').map(|it| if is_time(it) { "?" } else { it }).collect::<Vec<_>>().join(" ");
    let ours = said.lines().filter(|it| !it.starts_with("    Blocking waiting for file lock"));
    let mut lines: Vec<_> = ours.map(timeless).collect();
    // With `-q` each test is only a letter.
    let is_quiet = |line: &&mut String| line.chars().all(|it| ".iF".contains(it));
    lines.iter_mut().filter(is_quiet).for_each(|line| {
        let mut tests: Vec<_> = line.chars().collect();
        tests.sort();
        *line = tests.into_iter().collect();
    });
    lines.chunk_by_mut(|one, other| one.starts_with("test ") && other.starts_with("test ")).for_each(<[_]>::sort);
    lines
}

/// The same engine for whoever does not say what is around the source.
struct Prepared(Quick);

impl Engine for Prepared {
    fn describe(&self, dir: &Path) -> Result<Description, String> {
        self.0.describe(dir)
    }

    fn answer(&self, question: &Question, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Answer {
        self.0.answer(&Question { around: Some(AROUND), ..question.clone() }, stop, say)
    }
}

#[test]
fn it_keeps_every_rule_when_it_can_do_without_cargo() {
    let engine = Prepared(Quick::new(Cargo::stock(), env!("CARGO_BIN_EXE_chispa").into()));
    let broken: Vec<_> = RULES.iter().filter_map(|rule| Some((rule.name, rule.check(&engine).err()?))).collect();
    assert_eq!(broken, []);
}

/// With the real command, which has a cache and keeps its answers too. People have passwords in their variables, and
/// give a target directory to somebody else. And each time somebody asks from another terminal.
#[test]
fn the_command_does_not_start_cargo_test_again_and_keeps_no_secret() {
    const SECRET: &str = "salado-7391";
    const MINE: &str = "mis-cosas-1937";
    let desk = Desk::new();
    let (root, log) = (desk.project.root().display(), desk.home.path().join("log"));
    let cargo = std::env::var("CARGO").unwrap();
    // As rustup does if its own programs are not in the `PATH`.
    let more = "PATH=\"/cargo/bin:$PATH\" RUST_RECURSION_COUNT=1";
    let program = format!("#!/bin/sh\necho \"$1 $(pwd -P)\" >> {}\n{more} exec {cargo:?} \"$@\"\n", log.display());
    desk.add_program("cargo", &program);
    let path = std::env::var("PATH").unwrap();
    let ask = |terminal: &str, args: &[&str]| {
        let path = format!("{}:/{MINE}/{terminal}:{path}", desk.home.path().join("bin").display());
        let mut command = desk.command("chispa");
        command.args(args).env("MY_TOKEN", SECRET).env("PATH", path);
        let said = command.env("TERM_PROGRAM", terminal).env("CLAUDE_CODE_SSE_PORT", terminal).output().unwrap();
        String::from_utf8([said.stdout, said.stderr].concat()).unwrap()
    };
    let mut said = String::new();
    for (terminal, file, text) in [
        // Nobody compiles it, but a test could read it.
        ("1", "notes.txt", "1"),
        ("2", "notes.txt", "2"),
        ("3", "leaf/src/lib.rs", &LEAF.replace("a + b", "b + a")),
        ("4", "leaf/src/lib.rs", &LEAF.replace("a + b", "a - 1 + b + 1")),
    ] {
        desk.project.write(file, text);
        let now = ask(terminal, &["test", "--engine", "quick"]);
        assert!(now.contains("PROVISIONAL  passed") && now.contains("Finished `test`"), "{now}");
        // Whoever confirms behind does it in a copy.
        let started = fs::read_to_string(&log).unwrap();
        assert_eq!(started.lines().filter(|it| **it == format!("test {root}")).count(), 1, "{started}\n{now}");
        said += &now;
    }
    assert!(said.contains(" from 2 test programs that "), "the ones of `plain`: {said}");
    // Where Cargo builds is asked by whoever confirms behind, and they may be doing it now.
    let places = || fs::read_to_string(&log).unwrap().lines().filter(|it| **it == format!("metadata {root}")).count();
    desk.until("somebody has asked again where Cargo builds", || places() >= 2);
    said += &ask("5", &["wait"]);
    assert!(said.contains("CONFIRMED  passed"), "{said}");

    assert!(desk.project.root().join(PLANS).is_dir());
    let find = |secret: &str, but: &[&str]| {
        let in_digits: String = secret.bytes().map(|it| format!("{it:02x}")).collect();
        assert!(![secret, &in_digits].iter().any(|it| said.contains(it)), "{said}");
        let mut grep = Command::new("grep");
        grep.args(["-rlF", "-e", secret, "-e", &in_digits]).args(but).args([desk.home.path(), desk.project.root()]);
        let found = grep.output().unwrap();
        String::from_utf8([found.stdout, found.stderr].concat()).unwrap()
    };
    assert_eq!(find(SECRET, &[]), "");
    // Some look for programs all along the `PATH`, and somebody writes down where there was none.
    assert_eq!(find(MINE, &["--exclude=*.looked", "--exclude-dir=records"]), "");
}

/// Nobody here has read when one from years later builds again.
#[test]
fn a_cargo_that_nobody_here_knows_is_always_asked() {
    let desk = Desk::new();
    let (root, log) = (desk.project.root().display(), desk.home.path().join("log"));
    let cargo = std::env::var("CARGO").unwrap();
    let program = format!(
        "#!/bin/sh\necho \"$1 $(pwd -P)\" >> {}\n[ \"$1\" = -vV ] || exec {cargo:?} \"$@\"\necho cargo 1.999.0\n",
        log.display()
    );
    desk.add_program("cargo", &program);
    for text in ["one", "two", "three"] {
        // Nobody compiles it, but a test could read it.
        desk.project.write("notes.txt", text);
        assert_eq!(desk.json(&["test", "--engine", "quick"])["verdict"], "provisional_pass");
    }
    let started = fs::read_to_string(&log).unwrap();
    assert_eq!(started.lines().filter(|it| **it == format!("test {root}")).count(), 3, "{started}");
}

#[test]
fn people_read_the_same_as_when_cargo_finds_nothing_to_do() {
    for args in [&[][..], &["-q"], &["-p", "top"]] {
        let it = Place::asked(args);
        for color in [false, true] {
            let question = Question { again: true, color, ..it.question(args) };
            let (answer, known, reason) = it.ask_this(&question);
            assert_eq!(reason, None);
            let (_, from_cargo, reason) = it.ask_this(&Question { around: None, ..question });
            assert_eq!(reason, Some(Reason::Unprepared));
            let (ours, theirs) = (timeless(&known), timeless(&from_cargo));
            ours.iter().zip(&theirs).for_each(|(ours, theirs)| assert_eq!(ours, theirs, "{args:?}\n{known}"));
            assert_eq!(ours.len(), theirs.len(), "{args:?}\n{known}");
            assert!(answer.warnings > 0 && known.contains("unused variable"), "{known}");
        }
    }
}

/// With only one thing to compile, and nothing to say about the rest, because Cargo does not always go in the same
/// order.
#[test]
fn people_read_the_same_as_when_cargo_compiles_it() {
    let crates: [(&str, &str, &str, [&str; 3]); 3] = [
        ("leaf", "leaf/src/lib.rs", "a + b", ["b + a", "a + \"b\"", "let unused = 1;\n    a + b"]),
        ("middle", "crates/middle/src/lib.rs", "(4, 5)", ["(4, 4 + 1)", "(4, \"5\")", "(4, nothing)"]),
        (
            "native",
            "crates/native/src/lib.rs",
            "MADE + shared::shared()",
            ["let unused = 1;\n    MADE + shared::shared()", "MADE + shared::nothing()", "let unused = 1;\n    \"no\""],
        ),
    ];
    // What a macro prints goes another way than what rustc says, and either can be the first to arrive.
    let in_order = |said: &str| {
        let (of_macros, rest): (Vec<_>, Vec<_>) = timeless(said).into_iter().partition(|it| it.starts_with("a macro"));
        (of_macros, rest.join("\n"))
    };
    let it = Place::new();
    for (name, path, usual, edits) in crates {
        for (args, color) in [(&["-p", name, "--lib"][..], false), (&["-p", name, "--lib", "-q"], true)] {
            // The first time Cargo writes its lock file.
            it.ask_this(&it.question(args));
            for edit in edits {
                // What Cargo builds below when nobody listens is new for us too.
                it.ask_this(&it.question(args));
                it.replace(path, usual, edit);
                let question = Question { again: true, color, ..it.question(args) };
                let (_, ours, reason) = it.ask_this(&question);
                assert_eq!(reason, None);
                let (_, theirs, reason) = it.ask_this(&Question { around: None, ..question });
                assert_eq!(reason, Some(Reason::Unprepared));
                assert_eq!(in_order(&ours), in_order(&theirs), "{args:?} after {edit}");
                it.replace(path, edit, usual);
            }
        }
    }
}

/// With only one thing that does not compile each time, because Cargo does not always start with the same one.
#[test]
fn what_does_not_compile_does_not_need_cargo() {
    const TOP: &[&str] = &["-p", "top", "--lib"];
    const MIDDLE: &[&str] = &["-p", "middle", "--lib"];
    const TOOL: &[&str] = &["-p", "middle", "--test", "tool"];
    let it = Place::asked(TOP);
    for args in [MIDDLE, TOOL] {
        it.why(args);
        it.is_known(args);
    }
    let (leaf, macros) = ("leaf/src/lib.rs", "crates/macros/src/lib.rs");
    let (middle, top) = ("crates/middle/src/lib.rs", "crates/top/src/lib.rs");
    let mistakes = [
        ("a test", TOP, top, "    assert_eq!(all(), 16)", "    assert_eq!(all(), \"16\")"),
        ("a crate that others use", TOP, leaf, "a + b", "a + \"b\""),
        ("one with a warning", TOP, middle, "leaf::add(a, a)", "leaf::add(a)"),
        ("two at the same time", TOP, middle, "leaf::add(a, a)", "leaf::add(a) + leaf::nothing()"),
        ("what is not Rust", TOP, leaf, "a + b\n}", "a + b\n"),
        ("a module that is not there", TOP, leaf, "pub fn add", "mod nothing;\n\npub fn add"),
        ("a warning that nobody allows", MIDDLE, middle, "#[path", "#![deny(unused_variables)]\n\n#[path"),
        ("a macro that breaks", MIDDLE, macros, "\"42\".parse().unwrap()", "panic!(\"no\")"),
        ("what a macro gives", MIDDLE, macros, "\"42\"", "\"compile_error!(\\\"no\\\")\""),
        ("a program", TOOL, "crates/middle/src/tool.rs", "middle::double(3)", "middle::triple(3)"),
        ("who runs that program", TOOL, "crates/middle/tests/tool.rs", "EXE_middle-tool", "EXE_middle"),
    ];
    for (what, args, path, usual, mistake) in mistakes {
        it.replace(path, usual, mistake);
        assert_eq!(it.why(args), None, "{what}");
        let (answer, said, reason) = it.ask_this(&it.question(args));
        assert!(reason.is_none() && !answer.errors.is_empty(), "nobody has corrected {what}: {said}");
        it.replace(path, mistake, usual);
        assert_eq!(it.why(args), None, "{what} is right again");
    }
}

#[test]
fn it_is_right_whatever_was_asked() {
    let it = Place::asked(&[]);
    let questions = [
        &["--workspace", "--no-fail-fast"][..],
        &["-p", "leaf", "--lib"],
        &["--doc"],
        &["--test", "tool"],
        &["adds"],
        &["-Fmiddle/loud", "--", "--skip", "adds"],
        &["--all-targets", "-j2"],
        &["--release", "-p", "middle"],
    ];
    questions.iter().for_each(|args| assert_eq!(it.why(args), Some(Reason::New), "{args:?}"));
    // Several of them have a program with the same name, and it is not the same one.
    questions.iter().for_each(|args| it.is_known(args));
    it.replace("leaf/src/lib.rs", "a + b", "a");
    questions.iter().for_each(|args| it.is_known(args));
}

#[test]
fn an_edit_does_not_need_cargo() {
    let it = Place::asked(&[]);
    let edits: [(&str, &dyn Fn()); 14] = [
        ("inside of a function", &|| it.replace("leaf/src/lib.rs", "a + b", "b + a")),
        ("a mistake that the crates above notice", &|| it.replace("leaf/src/lib.rs", "b + a", "a")),
        ("undone", &|| it.replace("leaf/src/lib.rs", "    a\n", "    a + b\n")),
        ("what others see", &|| it.replace("leaf/src/lib.rs", "pub fn add", "pub fn more() {}\n\npub fn add")),
        ("a crate with a warning", &|| it.replace("crates/middle/src/lib.rs", "let unused", "let nobody_uses_it")),
        ("one warning less", &|| it.replace("crates/middle/src/lib.rs", "    let nobody_uses_it = 1;\n", "")),
        ("a program", &|| it.replace("crates/middle/src/tool.rs", "double(3)", "double(4)")),
        ("who runs that program", &|| it.replace("crates/middle/tests/tool.rs", "6\\n", "8\\n")),
        ("a macro", &|| it.replace("crates/macros/src/lib.rs", "\"42\"", "\"43\"")),
        ("the documentation", &|| {
            it.replace("crates/top/src/lib.rs", "/// assert_eq!(top::all(), 16)", "/// top::all()")
        }),
        ("a file of two crates", &|| it.replace("shared.rs", "    5\n", "    6\n")),
        ("text in a source", &|| it.write("crates/middle/src/text.txt", "other\n")),
        ("one that was there and nobody used", &|| {
            it.replace("plain/src/main.rs", "fn main() {}", "mod unused;\n\nfn main() {}")
        }),
        ("two crates", &|| {
            it.replace("leaf/src/lib.rs", "a + b", "a - b");
            it.replace("crates/top/src/lib.rs", "+ native", "- native");
        }),
    ];
    it.write("plain/src/unused.rs", "#[test]\nfn it_was_there() {}\n");
    assert_eq!(it.why(&[]), Some(Reason::Names));
    for (what, edit) in edits {
        edit();
        assert_eq!(it.why(&[]), None, "{what}");
    }
    // Cargo does not know what we have made, so it makes it again.
    assert_eq!(it.why(&["--doc"]), Some(Reason::New));
    it.is_known(&[]);
}

#[test]
fn what_was_made_with_an_older_library_is_not_good() {
    let it = Place::asked(&["-p", "top"]);
    it.replace("leaf/src/lib.rs", "a + b", "a");
    // After this, the library is new, and what `top` has is not.
    it.why(&["-p", "middle"]);
    let (answer, said, reason) = it.ask_this(&it.question(&["-p", "top"]));
    assert_eq!(reason, None);
    assert_eq!(answer.outcome, Outcome::Failed, "{said}");
}

/// Cargo builds what depends on a variable in the same place, whatever its value is.
#[test]
fn what_was_made_with_another_variable_is_not_good() {
    let it = Place::new();
    it.write(
        "plain/src/main.rs",
        "fn main() {}\n\n#[test]\nfn one() {\n    assert_eq!(option_env!(\"WHICH\"), Some(\"one\"));\n}\n",
    );
    let question = |which: &str| {
        let mut question = it.question(ALL_TESTS);
        question.variables.push(("WHICH".into(), which.into()));
        question
    };
    let [one, other] = ["one", "other"].map(question);
    // The first time Cargo writes its lock file.
    let reasons = [&one, &one, &other, &other].map(|question| it.why_this(question).as_ref().map(number));
    assert_eq!(reasons, [Some(NEW), Some(SETTING), Some(NEW), None]);
    for question in [&one, &other, &one] {
        it.why_this(question);
        assert_eq!(it.why_this(question), None);
    }
}

/// Such as an older version of us, or Cargo in the same directory.
#[test]
fn what_somebody_else_has_built_does_not_need_cargo_for_ever() {
    let it = Place::new();
    let question = it.question(ALL_TESTS);
    let built = ask(&Cargo::stock(), &Question { rustc_wrapper: None, variables: Vec::new(), ..question.clone() });
    assert_eq!(built.0.outcome, Outcome::Passed);
    assert_eq!(it.why(ALL_TESTS), Some(Reason::New));
    // Cargo compiles this one and those above, but not what is below.
    it.replace("crates/top/src/lib.rs", "+ native", "+ 0 + native");
    assert!(matches!(it.why(ALL_TESTS), Some(Reason::Edited(_))));
    it.replace("crates/top/src/lib.rs", "+ 0 + native", "+ native");
    it.is_known(ALL_TESTS);
    it.replace("leaf/src/lib.rs", "a + b", "b + a");
    it.is_known(ALL_TESTS);

    // If nobody ever hears how something is made, Cargo does not make it again each time.
    let it = Place::new();
    let question = Question { rustc_wrapper: Some("/usr/bin/env".into()), ..it.question(ALL_TESTS) };
    // The first time Cargo writes its lock file.
    (0..2).for_each(|_| _ = it.why_this(&question));
    let compiled = |sum: &str, other: &str| {
        it.replace("crates/top/src/lib.rs", sum, other);
        let (_, said, reason) = it.ask_this(&question);
        assert!(matches!(reason, Some(Reason::Edited(_))), "{reason:?}");
        said.matches("   Compiling ").count()
    };
    assert_eq!(compiled("+ native", "+ 0 + native"), 7, "every crate, and only this once");
    assert_eq!(compiled("+ 0 + native", "+ native"), 1);
}

/// Such as `option_env!("TERM_PROGRAM")`.
#[test]
fn what_was_made_in_another_terminal_is_good_unless_it_has_read_something_there() {
    let it = Place::new();
    let test = format!(
        "fn main() {{}}\n\n#[test]\nfn one() {{\n    assert_eq!(option_env!({TERMINAL:?}), Some(\"1\"));\n}}\n"
    );
    it.write("plain/src/main.rs", &test);
    let question = |terminal: &str, again| {
        let mut question = Question { again, ..it.question(ALL_TESTS) };
        question.variables.push((TERMINAL.into(), terminal.into()));
        question
    };
    let ask = |terminal: &str| it.why_this(&question(terminal, false));
    // The first time Cargo writes its lock file.
    let reasons = [ask("1"), ask("1"), ask("1"), ask("2"), ask("2"), ask("1")];
    assert_eq!(reasons, [Some(Reason::New), Some(Reason::Setting(it.path("Cargo.lock"))), None, None, None, None]);
    let (_, said, _) = it.ask_this(&question("2", true));
    assert_eq!(said.matches("   Compiling ").count(), 1, "only the one that reads it: {said}");
}

#[test]
fn what_was_left_halfway_is_finished() {
    let it = Place::asked(ALL_TESTS);
    for lines in 1..7 {
        it.replace("leaf/src/lib.rs", "a + b", "a - 1 + b + 1 - 1");
        let (stop, mut heard) = (AtomicBool::new(false), 0);
        let stopped = it.quick.answer(&it.question(ALL_TESTS), &stop, &mut |_| {
            heard += 1;
            stop.store(heard >= lines, Ordering::Relaxed);
        });
        assert!(matches!(stopped.outcome, Outcome::Unanswered(_)), "{stopped:?}");
        it.reasons.lock().unwrap().clear();
        it.why(ALL_TESTS);
        it.replace("leaf/src/lib.rs", "a - 1 + b + 1 - 1", "a + b");
        it.why(ALL_TESTS);
        it.is_known(ALL_TESTS);
    }
}

#[test]
fn what_is_stopped_while_it_is_compiled_is_made_again() {
    let it = Place::asked(ALL_TESTS);
    it.replace("leaf/src/lib.rs", "a + b", "a");
    it.edit_while_it_is_compiled("reached", "");
    let stop = AtomicBool::new(false);
    let stopped = thread::scope(|scope| {
        scope.spawn(|| {
            while !it.path("reached").exists() {
                thread::sleep(Duration::from_millis(1));
            }
            stop.store(true, Ordering::Relaxed);
        });
        it.quick.answer(&it.question(ALL_TESTS), &stop, &mut |_| {})
    });
    assert_eq!(stopped.outcome, Outcome::Unanswered("it was stopped".into()));
    assert_eq!(mem::take(&mut *it.reasons.lock().unwrap()), [], "nobody starts Cargo for whoever does not wait");
    it.is_known(ALL_TESTS);
}

#[test]
fn an_edit_while_it_is_compiled_is_an_edit() {
    let it = Place::asked(ALL_TESTS);
    let wrong = fs::read_to_string(it.path("crates/middle/src/lib.rs")).unwrap().replace("(4, 5)", "(4, 6)");
    let more = "[package]\nname = \"leaf\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ntest = false\n";
    for (path, text) in
        [("crates/middle/src/lib.rs", &*wrong), ("crates/native/input.txt", "7\n"), ("leaf/Cargo.toml", more)]
    {
        // First while we have it compiled, and then while Cargo does.
        for expected in [None, Some(Reason::New)] {
            it.edit_while_it_is_compiled(path, text);
            if expected.is_some() {
                fs::remove_dir_all(it.path(PLANS)).unwrap();
            }
            let (_, said, reason) = it.ask_this(&it.question(ALL_TESTS));
            assert_eq!(reason, expected);
            assert!(!it.path("now").exists(), "{said}");
            assert_eq!(it.why(ALL_TESTS).is_none(), path.ends_with(".rs"), "{path}");
            it.is_known(ALL_TESTS);
        }
    }
}

#[test]
fn what_others_write_in_the_worktree_is_seen_too() {
    let it = Place::new();
    it.write(
        ".cargo/config.toml",
        "[source.crates-io]\nreplace-with = \"here\"\n\n[source.here]\ndirectory = \"vendor\"\n",
    );
    it.write("vendor/small/Cargo.toml", "[package]\nname = \"small\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
    it.write("vendor/small/.cargo-checksum.json", "{\"files\":{}}");
    it.write("vendor/small/src/lib.rs", "pub fn small() -> u64 {\n    1\n}\n");
    let manifest = fs::read_to_string(it.path("plain/Cargo.toml")).unwrap();
    it.write("plain/Cargo.toml", &format!("{manifest}\n[dependencies]\nsmall = \"1\"\n"));
    it.write(
        "plain/build.rs",
        r#"fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    std::fs::write("src/made.rs", "pub fn made() -> u64 {\n    2\n}\n").unwrap();
}
"#,
    );
    it.write(
        "plain/src/main.rs",
        "mod made;\n\nfn main() {}\n\n#[test]\nfn both() {\n    assert_eq!(small::small() + made::made(), 3);\n}\n",
    );
    // Stock Cargo runs the script too, in its own directory.
    let reasons = [0, 1, 2, 3].map(|_| it.why(ALL_TESTS));
    assert_eq!(reasons.last(), Some(&None), "{reasons:?}");
    it.replace("plain/src/made.rs", "    2\n", "    1\n");
    it.is_known(ALL_TESTS);
    // Cargo does not look at this one, and only its checksum could tell somebody.
    it.replace("vendor/small/src/lib.rs", "    1\n", "    2\n");
    it.is_known(ALL_TESTS);
    it.write("vendor/small/.cargo-checksum.json", "{\"files\":{},\"package\":null}");
    assert!(matches!(it.why(ALL_TESTS), Some(Reason::Setting(_))));
}

/// Some build scripts have Cargo build something else, and read what it says. That Cargo runs us in the place of rustc
/// too.
#[test]
fn what_a_build_script_builds_is_its_own_business() {
    let it = Place::new();
    it.write(
        "crates/native/build.rs",
        r#"use std::{env, fs, path::Path, process::Command};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let place = Path::new(&env::var_os("OUT_DIR").unwrap()).join("inner");
    fs::create_dir_all(place.join("src")).unwrap();
    fs::write(place.join("Cargo.toml"), "[package]\nname = \"inner\"\nedition = \"2024\"\n\n[workspace]\n").unwrap();
    fs::write(place.join("src/lib.rs"), "").unwrap();
    let mut cargo = Command::new(env::var_os("CARGO").unwrap());
    let said = cargo.args(["build", "--offline", "--target-dir=target"]).current_dir(&place).output().unwrap();
    assert!(said.status.success() && place.join("target/debug/libinner.rlib").exists());
    fs::write(place.with_file_name("said"), said.stdout).unwrap();
    fs::write(place.with_file_name("made.rs"), "pub const MADE: u64 = 3;\n").unwrap();
}
"#,
    );
    it.why(ALL_TESTS);
    let homes = fs::read_dir(it.path("target/chispa/debug/build/native")).unwrap().map(|it| it.unwrap().path());
    let said: Vec<_> = homes.filter_map(|it| fs::read_to_string(it.join("out/said")).ok()).collect();
    assert_eq!(said, [""], "what we tell our own Cargo goes there");
}

/// Cargo would wait too. But then it would make again what the other one has just made, and their tests may be using it.
#[test]
fn whoever_asks_while_somebody_builds_waits_and_does_not_need_cargo() {
    let it = Place::asked(ALL_TESTS);
    it.replace("leaf/src/lib.rs", "a + b", "b + a");
    let lock = File::options().write(true).open(it.path("target/chispa/debug/.cargo-build-lock")).unwrap();
    lock.lock().unwrap();
    let question = it.question(ALL_TESTS);
    let stopped = it.quick.answer(&question, &AtomicBool::new(true), &mut |_| ());
    assert!(matches!(&stopped.outcome, Outcome::Unanswered(why) if why.contains("stopped")), "{stopped:?}");

    let when = || it.libraries("leaf").map(|it| fs::metadata(it).unwrap().modified().unwrap()).collect::<Vec<_>>();
    let before = when();
    let (send, lines) = mpsc::channel();
    let (first, meanwhile, reasons, (answer, said)) = thread::scope(|scope| {
        let mut said = String::new();
        let (it, question) = (&it, &question);
        let asks = scope.spawn(move || {
            let answer = it.quick.answer(question, &AtomicBool::new(false), &mut |line| {
                said += line;
                said += "\n";
                _ = send.send(line.to_owned());
            });
            (answer, said)
        });
        let first = lines.recv();
        let (meanwhile, reasons) = (when(), it.reasons.lock().unwrap().clone());
        // Whatever we have seen, it has to end.
        lock.unlock().unwrap();
        (first, meanwhile, reasons, asks.join().unwrap())
    });
    assert_eq!(first.unwrap(), "    Blocking waiting for file lock on build directory", "{said}");
    assert_eq!((meanwhile, reasons), (before.clone(), Vec::new()), "{said}");
    assert_eq!(said.matches("Blocking").count(), 1, "{said}");
    assert!(answer.outcome == Outcome::Passed && when() != before, "{said}");
    assert_eq!(*it.reasons.lock().unwrap(), Vec::new(), "{said}");
}

#[test]
fn several_can_ask_at_the_same_time() {
    let it = Place::asked(ALL_TESTS);
    it.why(&["-p", "top"]);
    for (old, new) in [("a + b", "a"), ("    a\n", "    a + b\n")] {
        it.replace("leaf/src/lib.rs", old, new);
        thread::scope(|scope| {
            for args in [ALL_TESTS, &["-p", "top"], ALL_TESTS] {
                let it = &it;
                scope.spawn(move || {
                    let (answer, said) = ask(&it.quick, &it.question(args));
                    assert_eq!(answer.outcome == Outcome::Passed, new.contains('b'), "{args:?}\n{said}");
                });
            }
        });
    }
}

#[test]
fn what_we_cannot_read_is_not_there() {
    let it = Place::asked(ALL_TESTS);
    fs::read_dir(it.path(PLANS)).unwrap().for_each(|it| fs::write(it.unwrap().path(), "{\"Ok\":").unwrap());
    assert_eq!(it.why(ALL_TESTS), Some(Reason::New));
    it.is_known(ALL_TESTS);
    let damage = |name: &str| {
        let homes = fs::read_dir(it.path("target/chispa/debug/build/middle")).unwrap().map(|it| it.unwrap().path());
        homes.map(|it| it.join(name)).filter(|it| it.exists()).for_each(|it| fs::write(it, "[]").unwrap());
    };
    damage(UNIT);
    it.is_known(ALL_TESTS);
    damage(UNIT);
    damage(RECIPE);
    assert!(matches!(it.why(ALL_TESTS), Some(Reason::Edited(_))));
    it.is_known(ALL_TESTS);
    fs::remove_dir_all(it.path("target/chispa")).unwrap();
    assert_eq!(it.why(ALL_TESTS), Some(Reason::New));
    it.is_known(ALL_TESTS);
}

#[test]
fn for_every_reason_cargo_builds_and_the_answer_is_right() {
    let it = Place::asked(ALL_TESTS);
    let mut seen = BTreeSet::from([NEW, SETTING]);
    let mut see = |what: &str, reason: Option<Reason>, expected: Reason| {
        assert_eq!(reason.as_ref().map(number), Some(number(&expected)), "{what}: {reason:?}");
        seen.insert(number(&expected));
    };

    see(
        "nothing is known of the tools",
        it.why_this(&Question { around: None, ..it.question(ALL_TESTS) }),
        Reason::Unprepared,
    );
    see("an odd argument", it.why(&["--config", "term.quiet=false"]), Reason::Argument("--config".into()));

    // What passes and does not come back.
    let once: [(&str, &dyn Fn(), Reason); 12] = [
        (
            "a manifest",
            &|| it.replace("plain/Cargo.toml", "edition", "license = \"MIT\"\nedition"),
            Reason::Setting("".into()),
        ),
        ("a configuration", &|| it.write(".cargo/config.toml", "[env]\nONE = \"1\"\n"), Reason::Setting("".into())),
        ("a new test", &|| it.write("plain/tests/new.rs", "#[test]\nfn new() {}\n"), Reason::Names),
        ("one less", &|| fs::remove_file(it.path("plain/tests/new.rs")).unwrap(), Reason::Names),
        ("what a script reads", &|| it.write("crates/native/input.txt", "4\n"), Reason::Watched(String::new())),
        ("what it may read", &|| it.write("crates/loose/README", "read me\n"), Reason::Names),
        ("the same again", &|| it.write("crates/loose/data/loose.txt", "tight\n"), Reason::Watched(String::new())),
        (
            "the script",
            &|| it.replace("crates/native/build.rs", "pub const MADE", "pub  const MADE"),
            Reason::Script(String::new()),
        ),
        (
            "a deleted library",
            &|| it.libraries("leaf").for_each(|it| fs::remove_file(it).unwrap()),
            Reason::Output("".into()),
        ),
        ("the first edit since then", &|| it.replace("leaf/src/lib.rs", "a + b", "a"), Reason::Edited(String::new())),
        (
            "one that rustc only tells Cargo",
            &|| it.replace("crates/top/src/lib.rs", "native::made()", "8"),
            Reason::Aside,
        ),
        (
            "a compiler that ends without a word",
            &|| {
                it.write("crash", "");
                it.replace("crates/middle/src/lib.rs", "let unused = 1", "let unused = 2");
            },
            Reason::Failed(String::new()),
        ),
    ];
    for (what, edit, expected) in once {
        edit();
        let comes_back = matches!(expected, Reason::Failed(_));
        see(what, it.why(ALL_TESTS), expected);
        assert_eq!(it.why(ALL_TESTS).is_some(), comes_back, "after {what}");
    }
    fs::remove_file(it.path("crash")).unwrap();
    it.why(ALL_TESTS);
    it.is_known(ALL_TESTS);
    fs::create_dir(it.path("crates/empty")).unwrap();
    see("a directory where Cargo wants a package", it.why(ALL_TESTS), Reason::Names);
    fs::remove_dir(it.path("crates/empty")).unwrap();
    it.is_known(ALL_TESTS);

    // Somebody asks from another terminal.
    let ask = |terminal: &str| {
        let mut question = it.question(ALL_TESTS);
        question.variables.push((TERMINAL.into(), terminal.into()));
        it.why_this(&question)
    };
    let script = format!("fn main() {{\n    println!(\"cargo::rerun-if-env-changed={TERMINAL}\");\n}}\n");
    it.write("plain/build.rs", &script);
    see("a script more", ask("1"), Reason::Names);
    assert_eq!(ask("1"), None);
    see("a script that looks at the terminal", ask("2"), Reason::Variable(String::new()));
    assert_eq!(ask("2"), None);
    fs::remove_file(it.path("plain/build.rs")).unwrap();
    it.why(ALL_TESTS);
    it.is_known(ALL_TESTS);

    // What does not pass: Cargo has to build every time.
    let elsewhere = tempfile::tempdir().unwrap();
    fs::create_dir(elsewhere.path().join("src")).unwrap();
    fs::write(elsewhere.path().join("Cargo.toml"), "[package]\nname = \"away\"\nedition = \"2024\"\n").unwrap();
    fs::write(elsewhere.path().join("src/lib.rs"), "").unwrap();
    let manifest = fs::read_to_string(it.path("plain/Cargo.toml")).unwrap();
    let away = format!("{manifest}\n[dependencies]\naway.path = {:?}\n", elsewhere.path().canonicalize().unwrap());
    let script = fs::read_to_string(it.path("crates/native/build.rs")).unwrap();
    let odd = script.replace("fn main() {", "fn main() {\n    println!(\"cargo::rerun-if-changed=nothing\");");
    let always: [(&str, &str, &str, &str, Reason); 2] = [
        ("a crate that is elsewhere", "plain/Cargo.toml", &away, &manifest, Reason::Outside("".into())),
        ("a script that always runs", "crates/native/build.rs", &odd, &script, Reason::Restless(String::new())),
    ];
    for (what, path, odd, usual, expected) in always {
        it.write(path, odd);
        it.why(ALL_TESTS);
        // The first time Cargo writes its lock file.
        it.why(ALL_TESTS);
        see(what, it.why(ALL_TESTS), expected.clone());
        see(what, it.why(ALL_TESTS), expected);
        it.write(path, usual);
        it.why(ALL_TESTS);
        it.why(ALL_TESTS);
        it.is_known(ALL_TESTS);
    }

    for home in fs::read_dir(it.path("target/chispa/debug/build/loose")).unwrap().map(|it| it.unwrap().path()) {
        _ = fs::remove_file(home.join(UNIT));
        let left = fs::read_dir(home.join("out")).into_iter().flatten().map(|it| it.unwrap().path());
        left.filter(|it| it.extension().is_some_and(|it| it == "d")).for_each(|it| fs::remove_file(it).unwrap());
    }
    it.why(ALL_TESTS);
    see("nobody knows what rustc read", it.why(ALL_TESTS), Reason::Unread(String::new()));

    assert_eq!(seen, (0..ALL).collect(), "somebody added a reason and not how to get to it");
}

/// What somebody can do between two questions: a file, a text in it, and others that can be in its place. With no text
/// it is about the whole file, and then nothing is that it is not there.
const HABITS: &[(&str, &str, &[Option<&str>])] = &[
    (
        "leaf/src/lib.rs",
        "a + b",
        &[Some("b + a"), Some("a"), Some("a - 1 + b + 1"), Some("a + \"b\""), Some("a + b }")],
    ),
    ("leaf/src/lib.rs", "pub fn add", &[Some("pub fn more() {}\n\npub fn add"), Some("/// Adds.\npub fn add")]),
    (
        "crates/middle/src/lib.rs",
        "    let unused = 1;\n",
        &[Some(""), Some("    let nobody = 1;\n"), Some("    leaf::more();\n")],
    ),
    ("crates/middle/src/text.txt", "", &[Some("text\n"), Some("other\n"), None]),
    ("crates/middle/src/tool.rs", "double(3)", &[Some("double(4)"), Some("triple(3)")]),
    ("crates/middle/tests/tool.rs", "6\\n", &[Some("8\\n")]),
    ("crates/middle/examples/show.rs", "double(4)", &[Some("double(5)")]),
    ("crates/macros/src/lib.rs", "\"42\"", &[Some("\"43\""), Some("\"compile_error!(\\\"no\\\")\"")]),
    ("crates/native/input.txt", "", &[Some("3\n"), Some("4\n")]),
    ("crates/native/build.rs", "pub const MADE", &[Some("pub  const MADE")]),
    ("crates/native/src/lib.rs", "MADE + shared::shared()", &[Some("shared::shared() + MADE"), Some("MADE")]),
    ("crates/loose/data/loose.txt", "", &[Some("loose\n"), Some("tight\n")]),
    ("crates/top/src/lib.rs", "+ native", &[Some("- native"), Some("+ 0 + native")]),
    ("shared.rs", "    5\n", &[Some("    6\n"), Some("    2 + 3\n")]),
    ("plain/src/main.rs", "fn main() {}", &[Some("mod more;\n\nfn main() {}")]),
    ("plain/src/more.rs", "", &[None, Some("#[test]\nfn more() {}\n"), Some("#[test]\nfn other() {}\n")]),
    ("plain/tests/new.rs", "", &[None, Some("#[test]\nfn new() {}\n")]),
    ("plain/Cargo.toml", "edition", &[Some("license = \"MIT\"\nedition")]),
    (".cargo/config.toml", "", &[None, Some("[env]\nONE = \"1\"\n")]),
];

/// Numbers that nobody can foresee, and that are the same again if somebody wants to see what happened.
struct Dice(u64);

impl Dice {
    /// One below `most`.
    fn roll(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most as u64) as usize
    }

    /// The one that a variable says, or this one.
    fn number(variable: &str, usual: u64) -> u64 {
        std::env::var(variable).map_or(usual, |it| it.parse().unwrap())
    }
}

/// Edits without any order, also of several things at a time, half of which come back later. To try others, choose
/// `CHISPA_SEED` and how many `CHISPA_STEPS`.
#[test]
fn it_is_right_whatever_somebody_does() {
    let (seed, steps) = (Dice::number("CHISPA_SEED", 7), Dice::number("CHISPA_STEPS", 12));
    let (it, mut dice) = (Place::asked(ALL_TESTS), Dice(seed));
    let read = |path: &str| fs::read_to_string(it.path(path)).ok();
    let usual: Vec<_> = HABITS.iter().map(|it| read(it.0)).collect();
    let mut now = vec![0; HABITS.len()];
    let (mut history, mut without_cargo) = (Vec::new(), 0);
    for step in 0..steps {
        for _ in 0..=dice.roll(3) {
            let at = dice.roll(HABITS.len());
            let (path, _, others) = HABITS[at];
            now[at] = if dice.roll(2) == 0 { 0 } else { dice.roll(others.len() + 1) };
            history.push(format!("{step}: {path} {}", now[at]));
            // Each file as all the habits about it say now.
            let mut text = usual[at].clone();
            for ((_, old, others), now) in HABITS.iter().zip(&now).filter(|((it, ..), now)| *it == path && **now > 0) {
                text = match others[*now - 1] {
                    Some(new) if !old.is_empty() => text.map(|it| it.replace(old, new)),
                    whole => whole.map(str::to_owned),
                };
            }
            match text {
                Some(text) => it.write(path, &text),
                None => _ = fs::remove_file(it.path(path)),
            }
        }
        let args = [ALL_TESTS, ALL_TESTS, &["--lib"], &["-p", "top"], &["-p", "middle"]][dice.roll(5)];
        let mut question = it.question(args);
        question.variables.push((TERMINAL.into(), dice.roll(2).to_string().into()));
        history.push(format!("{step}: {args:?}"));
        let (quick, said, reason) = it.ask_this(&question);
        let (stock, they_said) = it.ask_stock(&question);
        history.push(format!("{step}: {reason:?} {:?}", quick.outcome));
        let part = |it: &Answer| (it.outcome.clone(), tests(it), it.exit_code, it.errors.is_empty());
        assert_eq!(part(&quick), part(&stock), "seed {seed}: {history:#?}\n{said}\nand stock:\n{they_said}");
        // If there are several mistakes, nobody knows how many of them the compiler gets to see.
        assert!(!quick.errors.is_empty() || quick.warnings == stock.warnings, "seed {seed}: {history:#?}\n{said}");
        without_cargo += usize::from(reason.is_none());
    }
    println!("{without_cargo} of {steps} without Cargo");
    assert!(without_cargo > 0, "{history:#?}");
}

/// Some projects share what they test with among packages, or among worktrees.
#[test]
fn what_a_link_leads_to_counts() {
    const ARGS: &[&str] = &["-p", "plain", "--tests"];
    let (it, outside) = (Place::new(), tempfile::tempdir().unwrap());
    let link = |to: &Path, at: &Path| {
        _ = fs::remove_file(at);
        symlink(to, at).unwrap();
    };
    let number = |it: u64| format!("pub const NUMBER: u64 = {it};\n");
    let data = [it.path("leaf/data/case"), outside.path().join("case"), outside.path().join("deep/case")];
    fs::create_dir_all(it.path("leaf/data")).unwrap();
    fs::create_dir(outside.path().join("deep")).unwrap();
    data.iter().for_each(|it| fs::write(it, "1").unwrap());
    fs::write(outside.path().join("one.rs"), number(1)).unwrap();
    link("one.rs".as_ref(), &outside.path().join("source.rs"));
    it.write(
        "plain/tests/links.rs",
        r#"#[path = "links/source.rs"]
mod source;

#[test]
fn it_is_always_one() {
    for file in ["file", "folder/case", "away", "far/case"] {
        assert_eq!(std::fs::read_to_string(format!("tests/links/{file}")).unwrap(), "1", "{file}");
    }
    assert_eq!(source::NUMBER, 1);
}
"#,
    );
    fs::create_dir(it.path("plain/tests/links")).unwrap();
    for (to, name) in [
        (Path::new("../../../leaf/data/case"), "file"),
        (Path::new("../../../leaf/data"), "folder"),
        (&data[1], "away"),
        (&outside.path().join("deep"), "far"),
        (&outside.path().join("source.rs"), "source.rs"),
    ] {
        link(to, &it.path("plain/tests/links").join(name));
    }
    for _ in 0..2 {
        it.why(ARGS);
    }
    it.is_known(ARGS);
    for file in data {
        for text in ["2", "1"] {
            fs::write(&file, text).unwrap();
            it.why(ARGS);
        }
    }
    // One that is not in the worktree leads somewhere else now.
    for (name, value) in [("two.rs", 2), ("three.rs", 1)] {
        fs::write(outside.path().join(name), number(value)).unwrap();
        link(name.as_ref(), &outside.path().join("source.rs"));
        it.why(ARGS);
    }
    for (to, name) in [("file", "file"), ("source.rs", "source.rs")] {
        link(to.as_ref(), &it.path("plain/tests/links").join(name));
        it.why(ARGS);
    }
}

/// Many disks find a file by its name with other capital letters, and then so does Cargo.
#[test]
fn a_setting_is_one_however_its_name_is_written() {
    const ARGS: &[&str] = &["-p", "plain", "--tests", "--locked"];
    let it = Place::asked(&["-p", "plain", "--tests"]);
    let more = "\n[[bin]]\nname = \"plain\"\npath = \"src/main.rs\"\ntest = false\n";
    for (usual, odd, more) in
        [("Cargo.lock", "cargo.lock", "this is not a lock file\n"), ("plain/Cargo.toml", "plain/CARGO.TOML", more)]
    {
        fs::rename(it.path(usual), it.path(odd)).unwrap();
        if !it.path(usual).exists() {
            return;
        }
        let text = fs::read_to_string(it.path(odd)).unwrap();
        for text in [text.clone(), text.clone(), text.clone() + more, text] {
            it.write(odd, &text);
            it.why(ARGS);
        }
    }
}
