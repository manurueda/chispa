//! The command as a person uses it, with builds that only copy a file.

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;

const SETUPS: &str = r#"
[[edit]]
name = "E1"
patch = "edit.patch"
vary = "4242"

[[setup]]
name = "S0"
command = ["cp", "code", "program"]

[[setup]]
name = "S1"
command = ["cp", "code", "program"]

[correct]
clean = ["cp", "code", "program"]
answer = ["cat", "program"]
"#;

const PATCH: &str = "--- a/code\n+++ b/code\n@@ -1 +1 @@\n-limit = 7\n+limit = 4242\n";

/// A scenario of its own for each test, with the repository that it builds.
struct Desk(TempDir);

impl Desk {
    fn new(blocks: usize) -> Self {
        let desk = Self(tempfile::tempdir().unwrap());
        fs::create_dir(desk.path("repository")).unwrap();
        fs::write(desk.path("repository/code"), "limit = 7\n").unwrap();
        fs::write(desk.path("edit.patch"), PATCH).unwrap();
        desk.git(&["init", "--quiet"]);
        desk.git(&["add", "."]);
        desk.git(&["commit", "--quiet", "--no-gpg-sign", "-m", "first"]);
        let commit = desk.git(&["rev-parse", "HEAD"]);
        let start = format!(
            "question = 'Does it work?'\ndecision = 'd'\nwould_change_it = 'w'\nmode = 'incremental'\nblocks = {blocks}\n\
             [workload]\nname = 'tiny'\ndirectory = 'repository'\ncommit = '{commit}'\n"
        );
        fs::write(desk.path("scenario.toml"), start + SETUPS).unwrap();
        desk
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn git(&self, arguments: &[&str]) -> String {
        let who = ["-c", "user.name=Nobody", "-c", "user.email=nobody@example.com"];
        let mut git = Command::new("git");
        let output = git.current_dir(self.path("repository")).args(who).args(arguments).output().unwrap();
        assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_chispa-bench"));
        command.current_dir(&self.0).args(arguments).stdout(Stdio::piped()).stderr(Stdio::piped());
        command
    }

    fn run(&self, name: &str) -> Command {
        self.command(&["run", "scenario.toml", "--noisy", "--work", "work", "--out", &format!("{name}.jsonl")])
    }

    /// Lets it measure for a while and then sends it a signal.
    fn interrupt(&self, name: &str, signal: &str) -> Output {
        let child: Child = self.run(name).spawn().unwrap();
        let started = Instant::now();
        while self.lines(name).len() < 4 {
            assert!(started.elapsed() < Duration::from_secs(120), "it measures nothing");
            thread::sleep(Duration::from_millis(20));
        }
        assert!(Command::new("kill").args([signal, &child.id().to_string()]).status().unwrap().success());
        child.wait_with_output().unwrap()
    }

    /// The whole lines of a file of samples.
    fn lines(&self, name: &str) -> Vec<String> {
        let text = fs::read_to_string(self.path(&format!("{name}.jsonl"))).unwrap_or_default();
        text.split_inclusive('\n').filter(|line| line.ends_with('\n')).map(str::to_owned).collect()
    }

    /// What it has left where it builds, besides the file that everybody shares.
    fn left(&self) -> Vec<String> {
        let entries = fs::read_dir(self.path("work/chispa-bench.noindex")).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.filter(|name| name != "door").collect()
    }
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&[&output.stdout[..], &output.stderr[..]].concat()).into_owned()
}

#[test]
fn one_command_measures_and_reports() {
    let desk = Desk::new(2);
    let output = desk.run("first").output().unwrap();
    assert!(output.status.success(), "{}", said(&output));
    // The header, and two setups in a block of warm-up and in two more.
    assert_eq!(desk.lines("first").len(), 1 + 2 * 3);
    let told = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(told.starts_with("first.jsonl\nfirst.html\nwarning: "), "{told}");
    assert!(told.contains("S1 against S0. The machine was not quiet: E1."), "{told}");
    assert!(fs::read_to_string(desk.path("first.html")).unwrap().contains("Does it work?"));
    assert_eq!((desk.left(), desk.git(&["status", "--porcelain"])), (Vec::new(), String::new()));

    let again = desk.run("first").output().unwrap();
    assert_eq!(again.status.code(), Some(1));
    assert!(said(&again).contains("there already") && desk.lines("first").len() == 7, "{}", said(&again));
}

#[test]
fn what_is_measured_never_hears_that_a_server_builds_for_everybody() {
    let desk = Desk::new(1);
    let scenario = fs::read_to_string(desk.path("scenario.toml")).unwrap();
    // Cargo asks whether they are there, and not what they say.
    let deaf = r#"["sh", "-c", "test -z \"${CI+heard}${TF_BUILD+heard}\" && cp code program"]"#;
    fs::write(desk.path("scenario.toml"), scenario.replace(r#"["cp", "code", "program"]"#, deaf)).unwrap();
    let output = desk.run("server").env("CI", "").env("TF_BUILD", "True").output().unwrap();
    assert!(output.status.success(), "{}", said(&output));
    let samples = &desk.lines("server")[1..];
    assert!(samples.len() == 4 && samples.iter().all(|it| it.contains(r#""exit":0"#)), "{samples:?}");
}

#[test]
fn whoever_stops_it_keeps_the_samples_and_finds_everything_clean() {
    let desk = Desk::new(5000);
    let output = desk.interrupt("stopped", "-INT");
    assert_eq!(output.status.code(), Some(1), "{}", said(&output));
    assert!(said(&output).contains("It stopped early"), "{}", said(&output));
    assert!(desk.path("stopped.html").exists());
    assert_eq!((desk.left(), desk.git(&["status", "--porcelain"])), (Vec::new(), String::new()));
}

#[test]
fn what_a_dead_run_left_is_deleted_by_the_next() {
    let desk = Desk::new(5000);
    desk.interrupt("dead", "-KILL");
    assert_eq!(desk.left().len(), 1);
    let report = desk.command(&["report", "dead.jsonl"]).output().unwrap();
    assert!(report.status.success() && said(&report).contains("It stopped early"), "{}", said(&report));
    desk.interrupt("next", "-TERM");
    assert_eq!((desk.left(), desk.git(&["status", "--porcelain"])), (Vec::new(), String::new()));
}

#[test]
fn a_trace_is_described_and_repeated() {
    let desk = Desk::new(1);
    let trace = r#"{"trace": 1}
{"at": 0, "client": 0, "edit": "E1", "lines": 1, "crate": 0, "command": "test", "result": "passed", "seconds": 0.1}
{"at": 0.3, "client": 0, "edit": null, "lines": 0, "crate": null, "command": "test", "result": "passed", "seconds": 0.1}
"#;
    fs::write(desk.path("day.jsonl"), trace).unwrap();
    let described = desk.command(&["trace", "day.jsonl"]).output().unwrap();
    assert!(said(&described).starts_with("1 client asked for 2 builds"), "{}", said(&described));
    let repeat = ["trace", "day.jsonl", "scenario.toml", "--noisy", "--work", "work", "--out", "again.jsonl"];
    let repeated = desk.command(&repeat).output().unwrap();
    assert!(repeated.status.success(), "{}", said(&repeated));
    assert_eq!(desk.lines("again").len(), 1 + 2 * 2 * 2);
}

#[test]
fn whoever_is_not_understood_gets_help_and_a_code_of_its_own() {
    let desk = Desk::new(1);
    let output = desk.command(&["measure"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(said(&output).contains("measure") && said(&output).contains("chispa-bench run"), "{}", said(&output));
    assert_eq!(desk.command(&["run", "nothing.toml"]).output().unwrap().status.code(), Some(1));
}
