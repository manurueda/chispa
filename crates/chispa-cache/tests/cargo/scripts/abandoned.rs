//! Build scripts that go on when nobody wants what they do any more.
//!
//! Cargo runs only one at a time in each directory, but if somebody kills it, what it had started does not end. Where
//! nothing of ours is between Cargo and the script, that is so with us too, and there is nothing to test.

use std::process::{Child, Stdio};
use std::thread::sleep;
use std::time::Duration;

use super::*;

/// A script that takes as long as we want in the first worktree. What it does depends on how its package describes
/// itself, which Cargo tells it.
const PATIENT: &str = r#"
    let words_of_it = var("CARGO_PKG_DESCRIPTION").unwrap();
    if words_of_it == "slow" && out("").to_str().unwrap().contains("/one/") {
        fs::write(out("waits"), "").unwrap();
        while !out("go").exists() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    words(words_of_it);
    fs::write(out("done"), "").unwrap();
"#;

fn describe(desk: &Desk, description: &str) {
    let text = package("dep", "").replace("edition", &format!("description = '{description}'\nedition"));
    fs::write(desk.path("repository").join(DEP).join("Cargo.toml"), text).unwrap();
}

/// What the script has left for the crate in this worktree.
fn words_in(worktree: &Worktree) -> String {
    fs::read_to_string(ran(worktree, "dep").join("out/words.rs")).unwrap()
}

/// Cargo while a script takes its time, and our process between the two.
struct Waiting<'a> {
    worktree: &'a Worktree<'a>,
    cargo: Child,
    us: String,
}

impl<'a> Waiting<'a> {
    /// Starts a build, and waits until Cargo has started the script, or us in its place.
    fn new(worktree: &'a Worktree<'a>) -> Self {
        let mut cargo = worktree.cargo("build");
        cargo.env("CHISPA_COMPILED", worktree.path.join("waiting"));
        let cargo = cargo.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        wait_for(|| script_of(&cargo).is_some());
        Self { worktree, us: script_of(&cargo).unwrap(), cargo }
    }

    /// The same, and waits until the script itself has done as much as it can without us.
    fn until_it_waits(worktree: &'a Worktree<'a>) -> Self {
        let waiting = Self::new(worktree);
        wait_for(|| waiting.out().join("waits").exists());
        waiting
    }

    /// The directory of the script.
    fn out(&self) -> PathBuf {
        let runs = homes(&self.worktree.path.join("target"), "dep").into_iter();
        let is_its = |out: &PathBuf| out.join("waits").exists() || out.join("words.rs").exists();
        runs.map(|it| it.join("out")).find(is_its).unwrap_or_default()
    }

    /// Kills Cargo, and nothing of what Cargo started. A tool with a time limit does that.
    fn abandon(&mut self) {
        self.cargo.kill().unwrap();
        self.cargo.wait().unwrap();
    }

    /// Lets the script go on.
    fn go(&self) {
        fs::write(self.out().join("go"), "").unwrap();
    }
}

/// Whether there is a process that got it.
fn signal(signal: &str, process: &str) -> bool {
    Command::new("kill").args([signal, process]).stderr(Stdio::null()).status().unwrap().success()
}

/// The process that Cargo started for a build script.
fn script_of(cargo: &Child) -> Option<String> {
    let all = Command::new("ps").args(["-ax", "-o", "ppid=,pid=,command="]).output().unwrap().stdout;
    let all = String::from_utf8_lossy(&all).into_owned();
    let mut words = all.lines().map(|it| it.split_whitespace().collect::<Vec<_>>());
    let its = |words: &Vec<&str>| words[0] == cargo.id().to_string() && words.contains(&"--build-script");
    words.find(its).map(|it| it[1].to_owned())
}

#[test]
fn an_abandoned_script_does_not_write_over_the_next_build() {
    if !shares_everything() {
        return;
    }
    let desk = desk(PATIENT);
    let one = desk.worktree("one");
    describe(&desk, "slow");
    let mut waiting = Waiting::until_it_waits(&one);
    waiting.abandon();
    describe(&desk, "quick");
    one.build("build");
    waiting.go();
    sleep(Duration::from_millis(500));
    wait_for(|| !signal("-0", &waiting.us));
    assert!(words_in(&one).contains("quick"), "{}", words_in(&one));
    assert_eq!(one.output("tool"), "\"quick\"\n");
}

#[test]
fn what_is_there_after_cargo_is_gone_is_not_kept() {
    if !shares_everything() {
        return;
    }
    let desk = desk(PATIENT);
    let [one, two, three] = ["one", "two", "three"].map(|it| desk.worktree(it));
    describe(&desk, "quick");
    three.build("build");
    describe(&desk, "slow");
    let mut waiting = Waiting::until_it_waits(&one);
    // The script ends well, but before we know there is something else in its place. As we are still there, whoever puts it
    // there waits a little for us, and then does without us.
    signal("-STOP", &waiting.us);
    waiting.go();
    wait_for(|| waiting.out().join("done").exists());
    waiting.abandon();
    describe(&desk, "quick");
    assert!(one.build("build").has("script"));
    signal("-CONT", &waiting.us);
    wait_for(|| !signal("-0", &waiting.us));
    describe(&desk, "slow");
    two.build("build");
    assert_eq!(two.output("tool"), "\"slow\"\n");
}

#[test]
fn whoever_waits_for_the_same_script_and_is_abandoned_does_nothing() {
    if !shares_everything() {
        return;
    }
    let desk = desk(PATIENT);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    describe(&desk, "slow");
    let mut first = Waiting::until_it_waits(&one);
    let mut second = Waiting::new(&two);
    sleep(Duration::from_secs(1));
    second.abandon();
    describe(&desk, "quick");
    two.build("build");
    first.go();
    assert!(first.cargo.wait().unwrap().success());
    wait_for(|| !signal("-0", &second.us));
    assert!(words_in(&two).contains("quick"), "{}", words_in(&two));
    assert_eq!(two.output("tool"), "\"quick\"\n");
}

#[test]
fn whoever_has_lost_cargo_before_it_begins_does_nothing() {
    if !shares_everything() {
        return;
    }
    let desk = desk(r#"words("done");"#);
    let one = desk.worktree("one");
    one.build("build");
    let [_, stand_in] = both(&one);
    let (out, go) = (ran(&one, "dep").join("out"), one.path.join("go"));
    let start = |line: &str| {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", line]).args([&stand_in, &go]).current_dir(&one.path);
        shell.env("OUT_DIR", &out).env("CHISPA_COMPILED", one.path.join("compiled"));
        shell.envs(one.cargo("build").get_envs().filter_map(|(name, value)| Some((name, value?))));
        fs::remove_file(out.join("words.rs")).unwrap();
        String::from_utf8(shell.output().unwrap().stdout).unwrap()
    };
    start(r#"exec "$0""#);
    assert!(out.join("words.rs").exists(), "whoever has a parent does it");
    // Here that one is gone when there is something to do.
    let late = start(r#"(while [ ! -e "$1" ]; do sleep 0.05; done; exec "$0") > /dev/null 2>&1 & echo $!"#);
    fs::write(&go, "").unwrap();
    wait_for(|| !signal("-0", late.trim()));
    assert!(!out.join("words.rs").exists());
}

#[test]
fn what_a_script_started_ends_with_it() {
    if !shares_everything() {
        return;
    }
    let desk = desk(
        r#"
        if var("CARGO_PKG_DESCRIPTION").unwrap() == "slow" {
            let wait = "while [ ! -e go ]; do sleep 0.05; done; touch late";
            // One that the script waits for, and one that it does not even know of.
            let both = format!("({wait}) & touch waits; {wait}");
            Command::new("/bin/sh").args(["-c", &both]).current_dir(out("")).status().unwrap();
        }
        words("done");
        "#,
    );
    let one = desk.worktree("one");
    describe(&desk, "slow");
    let mut waiting = Waiting::until_it_waits(&one);
    waiting.abandon();
    describe(&desk, "quick");
    one.build("build");
    waiting.go();
    sleep(Duration::from_secs(1));
    assert!(!waiting.out().join("late").exists());
}

#[test]
fn a_script_that_leaves_something_behind_is_not_for_everybody() {
    let desk = desk(
        r#"
        words("done");
        let none = Stdio::null;
        Command::new("/bin/sleep").arg("20").stdin(none()).stdout(none()).stderr(none()).spawn().unwrap();
        "#,
    );
    runs_in_every_worktree(&desk, "something that it started is still there");
}

#[test]
fn a_stand_in_in_the_place_of_the_script_says_so_and_nothing_more() {
    if !shares_everything() {
        return;
    }
    let desk = desk(r#"words(var("WORDS")); println!("cargo::rerun-if-env-changed=WORDS");"#);
    let one = desk.worktree("one");
    one.build("build");
    let [script, stand_in] = both(&one);
    // macOS does not start a program that somebody has written over.
    fs::remove_file(&script).unwrap();
    fs::copy(stand_in, script).unwrap();
    let built = one.run(one.cargo("build").env("WORDS", "again"));
    assert!(!built.success && built.said.contains("the build script is not where we left it"), "{}", built.said);
}
