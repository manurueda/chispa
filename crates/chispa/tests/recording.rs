//! What is recorded of a session, and that nothing in it says what the session was about.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use chispa_trace::{Asked, Line, Outcome, Trace};
use common::{Desk, LEAF, LIAR, Said};
use serde_json::Value;

/// All the words that a recording can have. The rest are numbers.
const WORDS: &str = "at build check client clippy command confirm cpu failed passed provisional result risky seconds \
                     source step superseded test trace wait";

/// What nobody else may read, wherever it is: in a path, in the code, in Git or in the answer.
const SECRET: &str = "confidential";

/// A person who records what they do.
struct Recorded {
    desk: Desk,
    file: PathBuf,
}

impl Recorded {
    fn new() -> Self {
        let desk = Desk::new();
        Self { file: desk.home.path().join("session.jsonl"), desk }
    }

    fn command(&self, dir: &Path, args: &[&str]) -> Command {
        let mut command = self.desk.command("chispa");
        command.args(args).current_dir(dir).env("CHISPA_RECORD", &self.file);
        command
    }

    fn chispa_in(&self, dir: &Path, args: &[&str]) -> Said {
        let output = self.command(dir, args).output().unwrap();
        let text = |it: Vec<u8>| String::from_utf8(it).unwrap();
        Said { code: output.status.code(), out: text(output.stdout), err: text(output.stderr) }
    }

    /// Asks a fast engine about the tests, and says what is new in the recording.
    fn test_in(&self, dir: &Path) -> Line {
        let before = self.asked().len();
        let said = self.chispa_in(dir, &["test", "--engine", "liar"]);
        assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
        let asked = self.asked();
        assert_eq!(asked.len(), before + 1, "{}", said.err);
        asked[before].clone()
    }

    fn said(&self) -> String {
        fs::read_to_string(&self.file).unwrap_or(Trace::first())
    }

    /// What somebody asked. What happens behind goes on by itself.
    fn asked(&self) -> Vec<Line> {
        let lines = Trace::read(&self.said()).unwrap().lines;
        lines.into_iter().filter(|it| it.command != Asked::Confirm).collect()
    }

    fn only_one(&self) -> Line {
        let mut asked = self.asked();
        assert_eq!(asked.len(), 1, "{}", self.said());
        asked.remove(0)
    }

    /// The last time that stock Rust was asked behind or in front, if it agreed.
    fn confirmed(&self) -> Option<Line> {
        let lines = Trace::read(&self.said()).unwrap().lines;
        let last = lines.into_iter().rfind(|it| it.command == Asked::Confirm);
        last.filter(|it| it.result == Outcome::Passed)
    }
}

#[test]
fn a_session_is_there_from_the_first_question_to_the_last() {
    let it = Recorded::new();
    let (project, root) = (&it.desk.project, it.desk.project.root());
    let first = it.chispa_in(root, &["test", "--engine", "liar"]);
    assert!(first.err.contains("recording this session") && first.err.contains("unset CHISPA_RECORD"), "{}", first.err);
    let first = it.only_one();
    assert_eq!((first.at, first.client, first.command, first.source), (0.0, 0, Asked::Test, Some(0)));
    assert_eq!((first.result, first.provisional), (Outcome::Passed, true));
    assert!(first.seconds > 0.0);

    assert_eq!(it.chispa_in(root, &["wait"]).code, Some(0));
    let last = it.asked().pop().unwrap();
    assert_eq!((last.command, last.result, last.source), (Asked::Wait, Outcome::Passed, Some(0)));
    assert!(!last.provisional);
    // Whoever does it behind says it somewhat later.
    it.desk.until("it is confirmed", || it.confirmed().is_some());
    let confirmed = it.confirmed().unwrap();
    assert!(confirmed.source == Some(0) && confirmed.cpu > 0.0, "it built something: {confirmed:?}");
    assert_eq!(it.chispa_in(root, &["wait", "--timeout", "0"]).code, Some(0));
    let step = it.asked().pop().unwrap();
    assert_eq!((step.command, step.source), (Asked::Step, Some(0)));
    let again = it.test_in(root);
    assert_eq!((again.source, again.provisional), (Some(0), false), "nobody has edited anything");

    project.write("leaf/src/lib.rs", &format!("{LEAF}fn side() -> u32 {{\n    4\n}}\n"));
    let line = it.test_in(root);
    assert_eq!((line.source, line.provisional, line.risky), (Some(1), true, false));
    project.write("plain/src/main.rs", "fn main() {\n    unsafe {}\n}\n");
    let line = it.test_in(root);
    assert_eq!((line.source, line.provisional, line.risky), (Some(2), true, true));
}

#[test]
fn nothing_in_it_says_what_it_was_about() {
    let it = Recorded::new();
    let (project, root) = (&it.desk.project, it.desk.project.root());
    let code = |number| format!("pub fn {SECRET}() -> (&'static str, u32) {{\n    (\"{SECRET}\", {number})\n}}\n");
    project.write(&format!("leaf/src/{SECRET}.rs"), &code(1234));
    project.write("leaf/src/lib.rs", &format!("mod {SECRET};\n{LEAF}"));
    assert!(it.desk.commit(SECRET).status.success());
    let theirs = it.desk.home.path().join(SECRET);
    assert!(it.desk.git(&["worktree", "add", "-q", "-b", SECRET, theirs.to_str().unwrap()]).status.success());

    let which = |dir: &Path| {
        let line = it.test_in(dir);
        (line.client, line.source.unwrap())
    };
    assert_eq!([which(root), which(&theirs)], [(0, 0), (1, 0)], "two worktrees have the same source");
    fs::write(theirs.join(format!("leaf/src/{SECRET}.rs")), code(5678)).unwrap();
    project.write(&format!("leaf/src/{SECRET}.rs"), &code(9999));
    assert_eq!([which(&theirs), which(root)], [(1, 1), (0, 2)]);
    assert!(it.desk.commit(SECRET).status.success());
    assert_eq!(which(root), (0, 2), "to commit is no edit");
    // What does not compile is said with names, paths and code.
    project.write("leaf/src/lib.rs", &format!("mod {SECRET};\nfn {SECRET}() {{ {SECRET} }}\n"));
    let broken = it.chispa_in(root, &["check"]);
    assert!(broken.code == Some(101) && broken.err.contains(SECRET), "{}", broken.err);
    assert_eq!(it.asked().pop().unwrap().result, Outcome::Failed);

    for line in it.said().lines() {
        for (name, value) in serde_json::from_str::<serde_json::Map<_, _>>(line).unwrap() {
            let is_known = |word: &str| WORDS.split_whitespace().any(|it| it == word);
            assert!(is_known(&name), "{name}");
            match value {
                Value::String(word) => assert!(is_known(&word), "{word}"),
                Value::Number(_) | Value::Bool(_) => {}
                other => panic!("{other}"),
            }
        }
        for number in ["1234", "5678", "9999"] {
            assert!(!line.contains(number), "{line}");
        }
    }
}

#[test]
fn whoever_stops_a_question_is_there_too() {
    let it = Recorded::new();
    let started = it.desk.home.path().join("started");
    let slow = format!("touch '{}'\nsleep 100 & wait\nfor test", started.display());
    it.desk.add_engine("slow", &LIAR.replace("liar", "slow").replacen("for test", &slow, 1));
    let mut asking = it.command(it.desk.project.root(), &["test", "--engine", "slow"]);
    let mut asking = asking.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    it.desk.until("it begins", || started.exists());
    Command::new("kill").args(["-INT", &asking.id().to_string()]).status().unwrap();
    assert_eq!(asking.wait().unwrap().code(), Some(130));
    let line = it.only_one();
    assert_eq!((line.command, line.result, line.source), (Asked::Test, Outcome::Superseded, None));
}

#[test]
fn nobody_records_what_they_did_not_ask_for() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["test", "--engine", "liar"]).code, Some(0));
    assert_eq!(desk.chispa(&["wait"]).code, Some(0));
    assert!(!desk.home.path().join("chispa/state/recordings").exists());
}

#[test]
fn an_answer_is_the_same_if_it_cannot_be_recorded() {
    let it = Recorded::new();
    fs::write(&it.file, "my notes").unwrap();
    let said = it.chispa_in(it.desk.project.root(), &["test", "--engine", "liar"]);
    assert!(said.code == Some(0) && said.err.contains("Choose another file"), "{}", said.err);
    assert_eq!(it.said(), "my notes");
}
