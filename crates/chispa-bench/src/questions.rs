//! What people ask all the time, in a project that we make up, and what it costs, counted.
//!
//! Whatever could make a number another one is always the same: the project, how deep it is, the variables, what Chispa
//! knows before each question, and that nobody goes on behind.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::Duration;
use std::{env, fmt, fs, io, thread};

use crate::counts::{Counts, STRACE};
use crate::daemon::families;
use crate::source::git;
use crate::workshop::Workshop;

/// Every folder on the way to a file is looked at, so this is not where the variables of somebody say.
const PLACE: &str = "/tmp/chispa-questions";

/// The name of the program that we count.
pub(crate) const OURS: &str = "chispa";

/// Has every program wait a moment, 20 ms, before it ends or becomes another one. The system keeps the most memory that
/// a program has had, and forgets it with the program, so without this whoever looks may come too late.
const LINGER: [&str; 10] = [
    "strace",
    "-f",
    "-qq",
    "--seccomp-bpf",
    "-e",
    "trace=execve,exit_group",
    "-e",
    "inject=execve,exit_group:delay_enter=20000",
    "-o",
    "/dev/null",
];

/// How often we look at them, which is several times while they wait.
const LOOK: Duration = Duration::from_millis(4);

/// Whoever confirms behind starts with `nice`. This one starts nobody, so it is confirmed when we say.
const NICE: &str = "#!/bin/sh\n";

/// What would leave something to chance, to the clock or to the network.
const FIXED: [(&str, &str); 5] = [
    // Now and then something is compiled again, to see whether the cache is right.
    ("CHISPA_CHECKS", "0"),
    // Whatever takes long to compile leaves more for the others.
    ("CHISPA_SESSION_COST", "3600000"),
    ("CHISPA_UPDATE", "off"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_CONFIG_SYSTEM", "/dev/null"),
];

/// Where the compiler is, and which one.
const INHERITED: [&str; 4] = ["HOME", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN"];

/// What is in each file of a crate besides the first one.
const MODULE: &str = "pub fn scale(x: u64) -> u64 {\n    x.wrapping_mul(3)\n}\n";

/// How large the project is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    /// All the crates use the first one and the two before them, so nobody uses the last one.
    pub crates: usize,
    /// How many files each of them has besides `lib.rs`.
    pub modules: usize,
    /// Files that are not code.
    pub others: usize,
}

impl Size {
    /// For every change of Chispa.
    pub const SMALL: Self = Self { crates: 10, modules: 20, others: 200 };
    /// For every night. What is done for each file, and not only for those that change, shows here.
    pub const LARGE: Self = Self { crates: 60, modules: 40, others: 1000 };
}

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} crates", self.crates)
    }
}

/// What it took to answer a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// What had just happened.
    pub question: &'static str,
    /// What was done for it.
    pub counts: Counts,
}

/// Whether there is a program here that can count.
pub fn can_count() -> bool {
    Command::new(STRACE[0]).arg("-V").output().is_ok()
}

/// Asks everything to a program of Chispa, and counts.
pub fn ask(chispa: &Path, size: Size) -> Result<Vec<Answer>, String> {
    let desk = Desk::new("count", chispa, size)?;
    // Each time stock Rust has the last word before the next question.
    let wait = |at: &Path| desk.run(&["wait"], at);
    // Whoever asks for the first time finds less than anybody later.
    desk.day(1, |_, at| desk.run(&["test"], at).and_then(|()| wait(at)))?;
    let mut answers = Vec::new();
    desk.day(2, |question, at| {
        answers.push(Answer { question, counts: desk.count(at)? });
        wait(at)
    })?;
    Ok(answers)
}

/// The project, and a home for Chispa that knows nothing of any other.
pub(crate) struct Desk {
    size: Size,
    path: OsString,
    // It takes everything away when it goes.
    workshop: Workshop,
}

impl Desk {
    /// There can be several at once, each with a name.
    pub(crate) fn new(name: &str, chispa: &Path, size: Size) -> Result<Self, String> {
        let workshop = Workshop::open(PLACE.as_ref(), &format!("{}-{name}", process::id()))?;
        let path = programs(chispa, &workshop.root().join("bin")).map_err(|error| format!("the programs: {error}"))?;
        let desk = Self { size, path, workshop };
        desk.make_up().map_err(|error| format!("the project: {error}"))?;
        // A project has one, and whoever finds none writes it.
        done(desk.command("cargo", &desk.project()).args(["generate-lockfile", "--offline"]))?;
        git(&desk.project(), &["init", "-q"])?;
        git(&desk.project(), &["add", "-A"])?;
        let who = ["-c", "user.name=Nobody", "-c", "user.email=nobody@example.com"];
        git(&desk.project(), &[&who[..], &["commit", "-qm", "made up"]].concat())?;
        Ok(desk)
    }

    fn project(&self) -> PathBuf {
        self.workshop.root().join("project")
    }

    /// Where Chispa keeps everything.
    pub(crate) fn home(&self) -> PathBuf {
        self.workshop.root().join("home")
    }

    /// Everything that people ask all the time, one after another. On another `day` the same edits write something
    /// else.
    pub(crate) fn day(
        &self,
        day: usize,
        mut ask: impl FnMut(&'static str, &Path) -> Result<(), String>,
    ) -> Result<(), String> {
        let (here, last) = (self.project(), self.size.crates - 1);
        let there = self.workshop.root().join(format!("other{day}"));
        ask("nothing has changed", &here)?;
        self.edit(&here, last, day)?;
        ask("a body in a crate that nobody uses", &here)?;
        self.edit(&here, 0, day)?;
        ask("a body in the crate that all use", &here)?;
        git(&here, &[OsStr::new("worktree"), "add".as_ref(), "-q".as_ref(), "--detach".as_ref(), there.as_ref()])?;
        self.edit(&there, last, 100 + day)?;
        ask("a body in a new worktree", &there)
    }

    pub(crate) fn run(&self, words: &[&str], at: &Path) -> Result<(), String> {
        done(self.command(OURS, at).args(words))
    }

    /// What it takes to run the tests there.
    fn count(&self, at: &Path) -> Result<Counts, String> {
        let seen = self.workshop.root().join("seen");
        let text = |error: io::Error| format!("the counts: {error}");
        fs::create_dir(&seen).map_err(text)?;
        done(self.command(STRACE[0], at).args(&STRACE[1..]).arg(seen.join("t")).args([OURS, "test"]))?;
        let counts = Counts::read(&seen, OURS).map_err(text)?;
        fs::remove_dir_all(&seen).map_err(text)?;
        Ok(counts)
    }

    /// The most memory that one of our processes had while the tests ran there, in KB. Compilers are not ours. All of
    /// ours together would depend on how many there happen to be at once.
    pub(crate) fn memory(&self, at: &Path) -> Result<u64, String> {
        let mut command = self.command(LINGER[0], at);
        command.args(&LINGER[1..]).args([OURS, "test"]);
        let mut most = 0;
        thread::scope(|scope| {
            let asked = scope.spawn(|| done(&mut command));
            while !asked.is_finished() {
                let there = families(vec![process::id()]).into_iter();
                let about = there.filter_map(|it| fs::read_to_string(format!("/proc/{it}/status")).ok());
                most = about.filter_map(|it| peak(&it, OURS)).fold(most, u64::max);
                thread::sleep(LOOK);
            }
            asked.join().map_err(|_| "nobody could ask".to_owned())?
        })?;
        if most > 0 { Ok(most) } else { Err("nobody saw our program while it ran".into()) }
    }

    pub(crate) fn command(&self, program: &str, at: &Path) -> Command {
        let mut command = Command::new(program);
        command.current_dir(at).env_clear().env("PATH", &self.path).envs(FIXED);
        command.env("CHISPA_HOME", self.home());
        command.envs(INHERITED.iter().filter_map(|name| Some((name, env::var_os(name)?))));
        command
    }

    fn make_up(&self) -> io::Result<()> {
        let project = self.project();
        write(&project.join("Cargo.toml"), "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n")?;
        write(&project.join(".gitignore"), "/target\n")?;
        for at in 0..self.size.crates {
            write(&project.join(format!("crates/crate{at}/Cargo.toml")), &manifest(at))?;
            write(&library(&project, at), &code(self.size, at, 0))?;
            for module in 0..self.size.modules {
                write(&project.join(format!("crates/crate{at}/src/m{module}.rs")), MODULE)?;
            }
        }
        (0..self.size.others).try_for_each(|at| {
            write(&project.join(format!("docs/{}/page{at}.md", at % 10)), &"Words that nobody reads. ".repeat(40))
        })
    }

    fn edit(&self, project: &Path, at: usize, edit: usize) -> Result<(), String> {
        fs::write(library(project, at), code(self.size, at, edit)).map_err(|error| format!("an edit: {error}"))
    }
}

/// The first file of a crate. With another `edit` it has another body. Nobody asks another crate for its total: with 60
/// of them, each asking those before it, the tests would never end.
fn code(size: Size, at: usize, edit: usize) -> String {
    let modules: String = (0..size.modules).map(|it| format!("pub mod m{it};\n")).collect();
    let others: String = uses(at).iter().map(|it| format!(" + crate{it}::part()")).collect();
    let part = format!("pub fn part() -> u64 {{\n    1 + {edit}\n}}\n");
    let total = format!("pub fn total() -> u64 {{\n    part(){others}\n}}\n");
    let test = "#[test]\nfn it_adds() {\n    assert!(total() >= 1);\n}\n";
    format!("{modules}\n{part}\n{total}\n{test}")
}

/// The crates that a crate uses: the first one, and the two before it.
fn uses(at: usize) -> BTreeSet<usize> {
    [0, at.saturating_sub(2), at.saturating_sub(1)].into_iter().filter(|it| *it < at).collect()
}

fn manifest(at: usize) -> String {
    let uses: String = uses(at).iter().map(|it| format!("crate{it} = {{ path = \"../crate{it}\" }}\n")).collect();
    format!("[package]\nname = \"crate{at}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{uses}")
}

fn library(project: &Path, at: usize) -> PathBuf {
    project.join(format!("crates/crate{at}/src/lib.rs"))
}

fn write(path: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    fs::write(path, text)
}

/// Puts ours and the `nice` that starts nobody in a folder, and says where to look for programs: there before anywhere
/// else, and in as many places on every machine.
fn programs(chispa: &Path, bin: &Path) -> io::Result<OsString> {
    fs::create_dir(bin)?;
    // Chispa asks the system where it is, and tells Cargo. With a link that would be another place.
    fs::copy(chispa, bin.join(OURS))?;
    let nice = bin.join("nice");
    fs::write(&nice, NICE)?;
    fs::set_permissions(&nice, fs::Permissions::from_mode(0o755))?;
    let path = env::var_os("PATH").unwrap_or_default();
    let cargo = env::split_paths(&path).find(|it| it.join("cargo").is_file());
    let cargo = cargo.ok_or_else(|| io::Error::other("there is no Cargo"))?;
    env::join_paths([bin, &cargo, "/usr/bin".as_ref(), "/bin".as_ref()]).map_err(io::Error::other)
}

/// The most memory that a process has had, in KB, by what Linux says about it. Nothing if it is another program.
fn peak(about: &str, program: &str) -> Option<u64> {
    let value = |name| about.lines().find_map(|it| it.strip_prefix(name)).map(str::trim);
    value("Name:").filter(|it| *it == program)?;
    value("VmHWM:")?.strip_suffix(" kB")?.parse().ok()
}

/// Runs a command until it ends. If that does not go well, the error has everything that it said.
fn done(command: &mut Command) -> Result<(), String> {
    let output = command.output().map_err(|error| format!("{command:?}: {error}"))?;
    let said = || String::from_utf8_lossy(&[output.stdout.clone(), output.stderr.clone()].concat()).into_owned();
    if output.status.success() { Ok(()) } else { Err(format!("{command:?}: {}\n{}", output.status, said())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_crate_uses_the_first_one_and_nobody_the_last_one() {
        let used: Vec<_> = (0..5).map(uses).collect();
        assert_eq!(used, [vec![], vec![0], vec![0, 1], vec![0, 1, 2], vec![0, 2, 3]].map(BTreeSet::from_iter));
    }

    #[test]
    fn the_tests_of_the_last_crate_take_no_longer_than_those_of_the_first_one() {
        let last = code(Size::LARGE, 59, 7);
        assert!(last.contains("part() + crate0::part() + crate57::part() + crate58::part()"), "{last}");
        assert!(last.contains("1 + 7") && !last.contains("::total()"), "{last}");
    }

    #[test]
    fn the_most_that_a_program_has_had_is_its_own() {
        let about = "Name:\tchispa\nVmPeak:\t  90000 kB\nVmHWM:\t   8120 kB\nVmRSS:\t   4000 kB\n";
        assert_eq!(peak(about, "chispa"), Some(8120));
        assert_eq!(peak(about, "rustc"), None);
        assert_eq!(peak("Name:\tchispa\nState:\tZ (zombie)\n", "chispa"), None);
    }

    /// It has 64 MB only at the very end, and somebody else has six times as much.
    #[test]
    fn memory_is_seen_however_short_it_lasts_and_only_ours() {
        if !can_count() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let chispa = dir.path().join(OURS);
        let other = "system('perl', '-e', '$n = 384 << 20; $x = \"a\" x $n')";
        fs::write(&chispa, format!("#!/usr/bin/perl\n{other};\n$n = 64 << 20;\n$x = 'a' x $n;\n")).unwrap();
        fs::set_permissions(&chispa, fs::Permissions::from_mode(0o755)).unwrap();
        let desk = Desk::new("peak", &chispa, Size { crates: 1, modules: 0, others: 0 }).unwrap();
        for _ in 0..3 {
            let most = desk.memory(&desk.project()).unwrap();
            assert!((64 << 10..256 << 10).contains(&most), "{most} KB");
        }
    }

    #[test]
    fn a_command_that_goes_wrong_says_why() {
        let said = done(Command::new("sh").args(["-c", "echo out; echo err >&2; exit 3"])).unwrap_err();
        assert!(["out\n", "err\n", "3"].iter().all(|it| said.contains(it)), "{said}");
        assert!(done(&mut Command::new("there-is-no-such-program")).is_err());
        assert_eq!(done(&mut Command::new("true")), Ok(()));
    }
}
