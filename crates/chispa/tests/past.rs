//! What a test program said is good in any worktree, as long as everything that it looked at is the same.

// Elsewhere nobody can look at what programs do.
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

mod common;

use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::thread;

use common::{Desk, LEAF, Said};

/// Two worktrees of a project that has one more test, in a file of its own.
struct Worktrees {
    desk: Desk,
    one: PathBuf,
    two: PathBuf,
}

impl Worktrees {
    fn new(test: &str) -> Self {
        let desk = Desk::new();
        desk.project.write("leaf/tests/added.rs", &format!("#[test]\nfn it() {{\n    {test}\n}}\n"));
        desk.project.write("leaf/data.txt", "some data");
        assert!(desk.commit("one more test").status.success());
        let (one, two) = (desk.project.root().to_path_buf(), desk.home.path().join("two"));
        assert!(desk.git(&["worktree", "add", "-q", two.to_str().unwrap()]).status.success());
        Self { desk, one, two }
    }

    /// Asks in a worktree, and gives the test programs that really ran, by the sources that Cargo names.
    fn ran(&self, worktree: &Path) -> Vec<String> {
        let said = self.desk.chispa_in(worktree, &["test", "--engine", "quick"]);
        assert_eq!(said.code, Some(0), "{}", said.err);
        let word = |line: &str, before: &str| {
            let rest = line.trim_start().strip_prefix(before)?;
            Some(rest.split(" (").next()?.trim_start_matches("unittests ").to_owned())
        };
        let ran = |line| word(line, "Running ").or_else(|| Some(format!("doc {}", word(line, "Doc-tests ")?)));
        let mut ran: Vec<_> = said.err.lines().chain(said.out.lines()).filter_map(ran).collect();
        ran.sort();
        ran
    }

    /// An edit that no test hears of. Without one, whoever asks gets the answer that somebody had about the same
    /// source.
    fn touch(&self, worktree: &Path) {
        fs::write(worktree.join("README.md"), worktree.as_os_str().as_encoded_bytes()).unwrap();
    }
}

const IT: &str = "tests/added.rs";
const ALL: [&str; 6] = ["doc leaf", "src/lib.rs", "src/main.rs", IT, "tests/custom.rs", "tests/outside.rs"];

#[test]
fn what_somebody_has_tested_does_not_run_in_another_worktree() {
    let it = Worktrees::new("assert!(std::fs::read_to_string(\"data.txt\").unwrap().len() > 2);");
    assert_eq!(it.ran(&it.one), ALL);
    it.touch(&it.two);
    assert_eq!(it.ran(&it.two), [""; 0]);

    fs::write(it.two.join("leaf/data.txt"), "other data").unwrap();
    assert_eq!(it.ran(&it.two), [IT], "nobody else has read that");

    fs::write(it.two.join("leaf/src/lib.rs"), LEAF.replace("a + b", "b + a")).unwrap();
    assert_eq!(it.ran(&it.two), ["doc leaf", "src/lib.rs", "tests/outside.rs"], "only what has that function");
}

/// Two functions, each one with its tests, and one that takes long. Nobody looks at what tests reach if that takes more
/// than a third of the time of all of them, and a Chispa that is not optimized is slow at it.
const TWO: &str = r#"pub fn one() -> u8 {
    1
}

pub fn two() -> u8 {
    2
}

#[cfg(test)]
mod tests {
    #[test]
    fn long() {
        std::thread::sleep(std::time::Duration::from_secs(5));
    }

    #[test]
    fn ones() {
        assert_eq!(super::one(), 1);
    }

    #[test]
    fn twos() {
        assert_eq!(super::two(), 2);
    }
}
"#;

#[test]
fn after_an_edit_only_the_tests_that_reach_it_run() {
    let it = Worktrees::new("");
    let ask = |library: &str| {
        it.desk.project.write("leaf/src/lib.rs", library);
        it.desk.chispa(&["test", "--engine", "quick", "-p", "leaf", "--lib"])
    };
    let ran = |said: &Said| {
        let name = |line: &str| Some(line.strip_prefix("test tests::")?.split(' ').next()?.to_owned());
        let mut ran: Vec<_> = said.err.lines().chain(said.out.lines()).filter_map(name).collect();
        ran.sort();
        ran.join(" ")
    };
    let said = ask(TWO);
    assert_eq!((said.code, &*ran(&said)), (Some(0), "long ones twos"), "{}{}", said.err, said.out);

    let said = ask(&TWO.replace("    2\n", "    \"ab\".len() as u8\n"));
    assert_eq!((said.code, &*ran(&said)), (Some(0), "twos"), "{}{}", said.err, said.out);
    assert!(said.err.contains("Reused 2 results from 1 test program that only ran"), "{}", said.err);

    // The other function is as it was at first. And if one fails, all of them run as Cargo runs them.
    let said = ask(&TWO.replace("    1\n", "    3\n"));
    assert_eq!((said.code, &*ran(&said)), (Some(101), "long ones ones twos"), "{}{}", said.err, said.out);
}

/// Whoever follows links finds nothing in either worktree, and this one does not follow them.
#[test]
fn a_link_that_leads_nowhere_is_something() {
    let it = Worktrees::new("println!(\"{}\", std::path::Path::new(\"link\").is_symlink());");
    assert_eq!(it.ran(&it.one), ALL);
    symlink("nothing", it.two.join("leaf/link")).unwrap();
    assert_eq!(it.ran(&it.two), [IT]);
}

/// As those do that look for the program that they test. From outside the worktree, the way up does not lead to it.
#[test]
fn a_test_that_goes_up_from_where_it_is() {
    let it = Worktrees::new(
        "let mut up = std::env::current_exe().unwrap();\n    \
         while !up.join(\"leaf/data.txt\").exists() {\n        assert!(up.pop());\n    }",
    );
    assert_eq!(it.ran(&it.one), ALL);
    it.touch(&it.two);
    assert_eq!(it.ran(&it.two), [""; 0]);

    fs::write(it.two.join("README.md"), "one more edit").unwrap();
    let elsewhere = it.desk.home.path().join("elsewhere");
    let mut chispa = it.desk.command("chispa");
    chispa.args(["test", "--engine", "quick"]).current_dir(&it.two).env("CARGO_TARGET_DIR", elsewhere);
    let said = chispa.output().unwrap();
    assert_eq!(said.status.code(), Some(101), "{}", String::from_utf8_lossy(&said.stdout));
}

/// Next to the worktrees there can be something for each one of them, with its name.
#[test]
fn a_test_that_reads_what_has_the_name_of_its_worktree() {
    let it = Worktrees::new(
        "let package = std::env::current_dir().unwrap();\n    \
         let worktree = package.parent().unwrap();\n    \
         let its_own = worktree.with_file_name(\"data\").join(worktree.file_name().unwrap());\n    \
         assert_eq!(std::fs::read_to_string(its_own).unwrap(), \"fine\");",
    );
    let three = it.desk.home.path().join("three");
    assert!(it.desk.git(&["worktree", "add", "-q", three.to_str().unwrap()]).status.success());
    let data = it.desk.home.path().join("data");
    fs::create_dir(&data).unwrap();
    fs::write(data.join("two"), "fine").unwrap();
    fs::write(data.join("three"), "not at all").unwrap();
    assert_eq!(it.ran(&it.two), ALL);
    it.touch(&three);
    let said = it.desk.chispa_in(&three, &["test", "--engine", "quick"]);
    assert_eq!(said.code, Some(101), "{}{}", said.out, said.err);
}

/// Cargo does not know that this test, or this example in the documentation, has anything to do with the other package.
#[test]
fn what_a_test_reads_can_be_in_another_package() {
    const READS: &str = "assert!(std::fs::read_dir(\"../other\").unwrap().count() < 3);";
    for (test, example, who) in [(READS, "", IT), ("", READS, "doc leaf")] {
        let it = Worktrees::new(test);
        // rustdoc does not compile the examples of this edition together, but for us.
        let manifest = fs::read_to_string(it.one.join("leaf/Cargo.toml")).unwrap().replace("2024", "2021");
        for (file, text) in [
            ("other/Cargo.toml", "[package]\nname = \"other\"\nedition = \"2024\"\n"),
            ("other/src/lib.rs", ""),
            ("leaf/Cargo.toml", &manifest),
            ("leaf/src/lib.rs", &format!("//! ```\n//! {example}\n//! ```\n{LEAF}")),
        ] {
            it.desk.project.write(file, text);
        }
        assert!(it.ran(&it.one).contains(&who.to_owned()), "{who}");
        it.desk.project.write("other/notes.txt", "");
        let said = it.desk.chispa_in(&it.one, &["test", "--engine", "quick"]);
        assert_eq!(said.code, Some(101), "{who}: {}{}", said.out, said.err);
    }
}

#[test]
fn nobody_knows_what_the_network_will_say_the_next_time() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || listener.incoming().for_each(drop));
    let it = Worktrees::new(&format!("std::net::TcpStream::connect((\"127.0.0.1\", {port})).unwrap();"));
    assert_eq!(it.ran(&it.one), ALL);
    for worktree in [&it.one, &it.two] {
        it.touch(worktree);
        assert_eq!(it.ran(worktree), [IT], "{}", worktree.display());
    }
}

/// A test that starts while a program of another package is not built yet. Cargo does not know that it may run it.
struct Overtaken {
    desk: Desk,
    /// What the test does.
    test: &'static str,
}

impl Overtaken {
    /// When everything is built, and somebody has seen what the test looks at. If `is_by_cargo`, we do not know how to
    /// build it again.
    fn new(test: &'static str, is_by_cargo: bool) -> Self {
        let it = Self { desk: Desk::new(), test };
        let project = &it.desk.project;
        let write = |more: &str| {
            let members = "[\"leaf\", \"macros\", \"plain\"]";
            project.write("Cargo.toml", &format!("[workspace]\nmembers = {members}\nresolver = \"3\"\n{more}"));
        };
        write("");
        let manifest = fs::read_to_string(project.root().join("plain/Cargo.toml")).unwrap();
        project.write("plain/Cargo.toml", &format!("{manifest}\n[dev-dependencies]\nmacros.path = \"../macros\"\n"));
        let manifest = "[package]\nname = \"macros\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\n";
        project.write("macros/Cargo.toml", &format!("{manifest}proc-macro = true\ntest = false\ndoctest = false\n"));
        let places = it.desk.home.path().join("tmp").display().to_string();
        project.write("macros/src/lib.rs", &WAITS.replace("PLACES", &places));
        // The first time Cargo writes its lock file.
        assert_eq!([0, 1].map(|_| it.ask(1, "nothing").code), [Some(0); 2]);
        if is_by_cargo {
            write("# This can say anything.\n");
        }
        it
    }

    /// Asks when somebody has edited the test and the program, which now says that. The program is not built before
    /// somebody has started the test more often than `times`.
    fn ask(&self, says: u64, times: &str) -> Said {
        let project = &self.desk.project;
        let tool = format!("macros::after!({times});\n\nfn main() {{\n    println!(\"{says}\");\n}}\n");
        project.write("plain/examples/tool.rs", &tool);
        // An edit that is in the program too, or nobody would run it.
        let test = STARTS.replace("NOW", times).replace("ROOT", &project.root().display().to_string());
        project.write("leaf/tests/added.rs", &test.replace("DOES", self.test));
        self.desk.chispa(&["test", "--engine", "quick", "--workspace"])
    }

    /// The same once the test has started, and how often it starts.
    fn ask_meanwhile(&self, says: u64) -> (Said, usize) {
        let before = self.starts();
        let said = self.ask(says, &before.to_string());
        (said, self.starts() - before)
    }

    /// How often somebody has started the test.
    fn starts(&self) -> usize {
        let places = fs::read_dir(self.desk.home.path().join("tmp")).unwrap();
        places.filter_map(|it| Some(fs::read(it.unwrap().path().join("starts")).ok()?.len())).sum()
    }
}

/// A macro that gives nothing, but not before somebody has started the test more often than that, if it is a number.
const WAITS: &str = r#"use proc_macro::TokenStream;

#[proc_macro]
pub fn after(times: TokenStream) -> TokenStream {
    let Ok(times) = times.to_string().parse::<u64>() else { return TokenStream::new() };
    let is_after = || {
        let places = std::fs::read_dir("PLACES").unwrap().flatten();
        places.map(|it| it.path().join("starts").metadata().map_or(0, |it| it.len())).sum::<u64>() > times
    };
    // If nobody ever starts it, whoever waits for us says so.
    (0..6000).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        is_after()
    });
    TokenStream::new()
}
"#;

/// A test that counts how often it starts, where a test can leave what it wants. Whoever confirms does not count.
const STARTS: &str = r#"#[test]
fn it() {
    println!("NOW");
    if std::env::current_dir().unwrap().starts_with("ROOT") {
        let starts = std::fs::File::options().create(true).append(true).open(std::env::temp_dir().join("starts"));
        std::io::Write::write_all(&mut starts.unwrap(), b"x").unwrap();
    }
    DOES
}
"#;

#[test]
fn a_test_goes_on_if_it_has_nothing_to_do_with_what_is_built_after_it() {
    for is_by_cargo in [false, true] {
        let it = Overtaken::new("assert_eq!(leaf::add(2, 2), 4);", is_by_cargo);
        let (said, starts) = it.ask_meanwhile(2);
        assert_eq!((said.code, starts), (Some(0), 1), "{is_by_cargo}: {}{}", said.err, said.out);
        assert_eq!(said.err.matches("test it ... ok").count(), 1, "{is_by_cargo}: {}", said.err);
    }
}

#[test]
fn a_test_that_has_run_what_was_there_before_runs_again() {
    let test = r#"let me = std::env::current_exe().unwrap();
    let tool = me.ancestors().find(|it| it.ends_with("debug")).unwrap().join("examples/tool");
    assert_eq!(std::process::Command::new(tool).output().unwrap().stdout, b"1\n");"#;
    for is_by_cargo in [false, true] {
        let (said, starts) = Overtaken::new(test, is_by_cargo).ask_meanwhile(2);
        // Early, then with the new program, and then alone, before anybody believes that it fails.
        assert_eq!((said.code, starts), (Some(101), 3), "{is_by_cargo}: {}{}", said.err, said.out);
        assert!(said.err.contains("test it ... FAILED"), "{is_by_cargo}: {}", said.err);
        assert!(!said.err.contains("test it ... ok"), "nobody wants to read that: {}", said.err);
    }
}

/// Nobody would have taken it away in the other worktree.
#[test]
fn a_test_that_takes_a_file_away_runs_in_every_worktree() {
    let it = Worktrees::new(
        "std::fs::write(\"../target/old\", \"\").unwrap();\n    std::fs::remove_file(\"../target/old\").unwrap();",
    );
    // Not in the source, because then it would be an edit.
    let old = |worktree: &Path| worktree.join("target/old");
    for worktree in [&it.one, &it.two] {
        fs::create_dir_all(worktree.join("target")).unwrap();
        fs::write(old(worktree), "some data").unwrap();
    }
    assert_eq!(it.ran(&it.one), ALL);
    it.touch(&it.two);
    assert_eq!(it.ran(&it.two), [IT]);
    assert!(!old(&it.one).exists() && !old(&it.two).exists());
}

/// A comment does not change the program, so that does not say whether somebody reads the text.
#[test]
fn what_nobody_could_see_may_have_read_the_sources() {
    let looks = "std::process::Command::new(\"/bin/sh\").args([\"-c\", \"! grep -r LATER src\"])";
    let it = Worktrees::new(&format!("assert!({looks}.status().unwrap().success());"));
    assert_eq!(it.ran(&it.one), ALL);
    let said = |comment| {
        fs::write(it.one.join("leaf/src/lib.rs"), LEAF.replace("a + b", &format!("a + b // {comment}"))).unwrap();
        it.desk.chispa_in(&it.one, &["test", "--engine", "quick"])
    };
    assert_eq!(said("done").code, Some(0));
    let answer = said("LATER");
    assert_eq!(answer.code, Some(101), "{}{}", answer.out, answer.err);
}

#[test]
fn what_nobody_could_see_runs_in_every_worktree() {
    let starts_a_closed_one =
        "assert!(std::process::Command::new(\"/bin/sh\").args([\"-c\", \"true\"]).status().unwrap().success());";
    let asks_the_kernel = "let process: u32;\n    \
        unsafe { std::arch::asm!(\"svc #0x80\", in(\"x16\") 20, lateout(\"x0\") process, lateout(\"x1\") _) };\n    \
        assert_eq!(process, std::process::id());";
    for test in [starts_a_closed_one, asks_the_kernel] {
        let it = Worktrees::new(test);
        assert_eq!(it.ran(&it.one), ALL);
        it.touch(&it.two);
        assert_eq!(it.ran(&it.two), [IT], "{test}");
    }
}
