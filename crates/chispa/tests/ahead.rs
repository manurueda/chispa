//! Answers that are ready before anybody asks.

mod common;

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::process::Stdio;
use std::thread;
use std::time::Duration;

use common::{Desk, LEAF};

/// Somebody whose tests leave a mark each time that they start, and can be made to wait.
struct Busy(Desk);

impl Busy {
    fn new() -> Self {
        let busy = Self(Desk::new());
        busy.open();
        busy.write("a + b");
        busy
    }

    /// Edits the library, and says so as the hook of an editor does.
    fn edit(&self, sum: &str) {
        self.write(sum);
        assert_eq!(self.0.chispa(&["ahead"]).code, Some(0));
    }

    fn write(&self, sum: &str) {
        let (marks, gate) = (self.0.home.path().join("marks"), self.0.home.path().join("open"));
        let wait = format!(
            "use std::io::Write as _;
            let marks = std::fs::OpenOptions::new().create(true).append(true).open({marks:?});
            writeln!(marks.unwrap(), \"{sum}\").unwrap();
            while !std::path::Path::new({gate:?}).exists() {{
                std::thread::sleep(std::time::Duration::from_millis(10));
            }}"
        );
        let lib = LEAF.replace("a + b", sum).replace(r#"println!("test fake::line ... ok");"#, &wait);
        assert_ne!(lib, LEAF);
        self.0.project.write("leaf/src/lib.rs", &lib);
    }

    /// Which sums the tests have started with, in order.
    fn started(&self) -> Vec<String> {
        let marks = fs::read_to_string(self.0.home.path().join("marks")).unwrap_or_default();
        marks.lines().map(Into::into).collect()
    }

    fn open(&self) {
        fs::write(self.0.home.path().join("open"), "").unwrap();
    }

    fn close(&self) {
        fs::remove_file(self.0.home.path().join("open")).unwrap();
    }

    fn until_started(&self, sum: &str) {
        self.0.until("the tests start", || self.started().last().is_some_and(|it| it == sum));
    }

    fn working_ahead(&self) -> usize {
        self.0.processes().lines().filter(|it| it.contains("_ahead")).count()
    }
}

const ASK: [&str; 3] = ["test", "--engine", "quick"];

#[test]
fn a_failure_is_ready_and_it_can_be_read_once() {
    let busy = Busy::new();
    let Busy(desk) = &busy;
    busy.edit("a + b");
    assert_eq!(desk.chispa(&ASK).code, Some(0));
    busy.edit("a");
    desk.until("it is ready", || desk.json(&["status"])["verdict"] == "provisional_fail");
    let started = busy.started();
    assert_eq!(started.last().unwrap(), "a");
    // The first one is not there any more if it has been confirmed since.
    let events = desk.diary().lines().filter(|it| it.contains("answered")).count();
    assert!(events <= 1, "nobody has been told anything new, so there is nothing to confirm: {events}");

    let said = desk.chispa(&ASK);
    assert_eq!(said.code, Some(101), "{}", said.err);
    assert!(said.err.contains("Reused the answer"), "{}", said.err);
    assert!(said.err.contains("panicked at"), "what it printed is there: {}", said.err);
    assert_eq!(busy.started(), started, "nobody ran it again");
    desk.until("somebody confirms it", || desk.json(&["status"])["verdict"] == "confirmed_fail");
}

#[test]
fn whoever_asks_meanwhile_reads_along() {
    let busy = Busy::new();
    let Busy(desk) = &busy;
    // Whoever types a whole path asks the same thing too.
    let manifest = desk.project.root().join("Cargo.toml");
    let ask = [&ASK[..], &["--manifest-path", manifest.to_str().unwrap()]].concat();
    busy.edit("a + b");
    assert_eq!(desk.chispa(&ask).code, Some(0));
    busy.close();
    busy.edit("b + a");
    busy.until_started("b + a");
    let mut asking = desk.command("chispa").args(&ask).stderr(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
    let (mut said, mut text) = (BufReader::new(asking.stderr.take().unwrap()), String::new());
    while !text.contains("Compiling leaf") {
        assert!(said.read_line(&mut text).unwrap() > 0, "from the beginning, and before it ends: {text}");
    }
    // Whoever answers ahead sees now that somebody asks, and that it is the same.
    thread::sleep(Duration::from_millis(500));
    busy.open();
    said.read_to_string(&mut text).unwrap();
    assert_eq!(asking.wait().unwrap().code(), Some(0), "{text}");
    assert_eq!(busy.started(), ["a + b", "b + a"], "{text}");
}

#[test]
fn a_newer_edit_replaces_the_one_before() {
    let busy = Busy::new();
    let Busy(desk) = &busy;
    busy.edit("a + b");
    assert_eq!(desk.chispa(&ASK).code, Some(0));
    busy.close();
    busy.edit("a");
    busy.until_started("a");
    busy.edit("b + a");
    busy.until_started("b + a");
    // Saying it again without a change stops nothing.
    assert_eq!(desk.chispa(&["ahead"]).code, Some(0));
    thread::sleep(Duration::from_millis(500));
    busy.open();
    desk.until("it is ready", || desk.json(&["status"])["verdict"] == "provisional_pass");
    assert_eq!(busy.started(), ["a + b", "a", "b + a"]);
}

/// Whoever has asked about one package may edit another one next, and has not said that the tests of the first are
/// enough for that. About every package, it is what the guard would ask by itself.
#[test]
fn what_nobody_has_asked_is_not_enough_for_a_commit() {
    let busy = Busy::new();
    let Busy(desk) = &busy;
    let part = ["test", "-p", "plain", "--engine", "quick"];
    let edit = |sum: &str| {
        busy.edit(sum);
        desk.until("it is ready", || desk.json(&["status"])["verdict"] == "provisional_pass");
        assert!(desk.git(&["add", "-A"]).status.success());
    };
    busy.edit("a + b");
    assert_eq!(desk.chispa(&part).code, Some(0));

    // The tests of this one fail.
    edit("a");
    let said = desk.json(&["wait"]);
    assert_eq!((&said["verdict"], &said["may_commit"]), (&"confirmed_pass".into(), &false.into()), "{said}");
    assert!(said["next"].as_str().unwrap().contains("nobody has asked"), "{said}");
    assert_eq!(desk.json(&["status"])["next"], said["next"]);
    let ruling = desk.json(&["guard"]);
    assert!(ruling["may_commit"] == false && ruling.to_string().contains("adds"), "{ruling}");

    // Here somebody asks, and says with that which tests are enough. Nothing runs for it.
    edit("a + 0");
    let asked = desk.chispa(&part);
    assert!(asked.code == Some(0) && asked.err.contains("Reused the answer"), "{}", asked.err);
    assert_eq!(desk.json(&["wait"])["may_commit"], true);
    assert_eq!(desk.json(&["guard"])["may_commit"], true);

    assert_eq!(desk.chispa(&["test", "--engine", "quick"]).code, Some(101));
    edit("b + a");
    assert_eq!(desk.json(&["wait"])["may_commit"], true);
}

/// The source has the same name after it, and the tests may have read it already.
#[test]
fn an_edit_of_what_git_ignores_replaces_the_one_before_too() {
    let busy = Busy::new();
    let Busy(desk) = &busy;
    desk.project.write(".gitignore", "/target\n/.env\n");
    desk.project.write(".env", "PORT=1");
    busy.edit("a + b");
    assert_eq!(desk.chispa(&ASK).code, Some(0));
    busy.close();
    busy.edit("b + a");
    busy.until_started("b + a");
    desk.project.write(".env", "PORT=2");
    assert_eq!(desk.chispa(&["ahead"]).code, Some(0));
    desk.until("the tests start again", || busy.started().len() == 3);
    busy.open();
    desk.until("it is ready", || desk.json(&["status"])["verdict"] == "provisional_pass");
    assert_eq!(busy.started(), ["a + b", "b + a", "b + a"]);
}

#[test]
fn it_gives_way_to_another_question() {
    let busy = Busy::new();
    let Busy(desk) = &busy;
    busy.edit("a + b");
    assert_eq!(desk.chispa(&ASK).code, Some(0));
    busy.close();
    busy.edit("a");
    busy.until_started("a");
    // Its tests would wait for ever, and so would this one if both wanted the same directory.
    assert_eq!(desk.chispa(&["check"]).code, Some(0));
    desk.until("only the last question stays", || busy.working_ahead() == 1);
    assert_eq!(busy.started(), ["a + b", "a"]);
}

#[test]
fn nobody_stays_where_nobody_says_that_they_edit() {
    let busy = Busy::new();
    assert_eq!(busy.0.chispa(&ASK).code, Some(0));
    assert_eq!(busy.working_ahead(), 0, "{}", busy.0.processes());
    let nowhere = tempfile::tempdir().unwrap();
    let said = busy.0.chispa_in(nowhere.path(), &["ahead"]);
    assert_eq!((said.code, &*said.out, &*said.err), (Some(0), "", ""));
}
