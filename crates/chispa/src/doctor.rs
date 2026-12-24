//! What is worth knowing about this machine before trusting its answers or complaining about its speed.
//!
//! It only looks. It never changes a setting.

use std::cmp::Reverse;
use std::fmt;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_cache::{NEWEST_RUST, OLDEST_RUST, Wrong};
use chispa_engine::{NEWEST_CARGO, OLDEST_CARGO};
use chispa_snapshot::NEWEST_RUSTUP;
use serde::Serialize;

use crate::sharing::is_ours;

/// Something that was looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// How bad it is.
    pub level: Level,
    /// What there is, in a sentence.
    pub text: String,
    /// What a person can do about it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advice: Option<String>,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mark = match self.level {
            Level::Good => "ok     ",
            Level::Warning => "warning",
            Level::Problem => "PROBLEM",
        };
        write!(f, "{mark}  {}", self.text)?;
        self.advice.as_ref().map_or(Ok(()), |it| write!(f, "\n         {it}"))
    }
}

/// How bad something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// As it should be.
    Good,
    /// It works, and it could be faster or surprise somebody.
    Warning,
    /// Answers may be wrong, or there may be none.
    Problem,
}

/// Where the facts come from.
pub trait Machine {
    /// What a program says, if it is there and ends well. Standard error goes after standard output.
    fn ask(&self, program: &str, args: &[&str]) -> Option<String>;
    /// A variable of the environment.
    fn variable(&self, name: &str) -> Option<String>;
    /// The program that Cargo runs in the place of rustc, wherever that was chosen.
    fn wrapper(&self) -> Option<PathBuf>;
    /// The packages about which the shared cache was wrong.
    fn wrong(&self) -> &[Wrong];
    /// Whether somebody tells rustc this for every build.
    fn tells_rustc(&self, words: &str) -> bool;
}

/// The machine we are on.
pub struct Here<'a> {
    /// The directory from which it is seen.
    pub dir: &'a Path,
    /// What Cargo runs there in the place of rustc.
    pub wrapper: Option<PathBuf>,
    /// The packages about which the shared cache was wrong.
    pub wrong: Vec<Wrong>,
}

impl Machine for Here<'_> {
    fn ask(&self, program: &str, args: &[&str]) -> Option<String> {
        let mut command = Command::new(program);
        // Otherwise rustup installs the version that is missing, when nobody has asked for it.
        command.args(args).current_dir(self.dir).env("RUSTUP_AUTO_INSTALL", "0");
        let output = command.output().ok()?;
        let text = [output.stdout, output.stderr].concat();
        output.status.success().then(|| String::from_utf8_lossy(&text).into_owned())
    }

    fn variable(&self, name: &str) -> Option<String> {
        std::env::var(name).ok().filter(|it| !it.is_empty())
    }

    fn wrapper(&self) -> Option<PathBuf> {
        self.wrapper.clone()
    }

    fn wrong(&self) -> &[Wrong] {
        &self.wrong
    }

    fn tells_rustc(&self, words: &str) -> bool {
        chispa_snapshot::tells_rustc(self.dir, words).unwrap_or(false)
    }
}

/// Correct and safe code that some versions of Rust compile wrongly when they optimise.
struct Fault {
    /// The first version that has it, and the last.
    versions: RangeInclusive<(u32, u32, u32)>,
    /// With this it does not happen.
    without: Option<&'static str>,
    advice: &'static str,
}

const FAULTS: [Fault; 2] = [
    Fault {
        versions: (1, 94, 0)..=(1, 96, 0),
        without: None,
        advice: "Use 1.98.1, or a newer one with what this command says about it then. \
                 https://github.com/rust-lang/rust/issues/158206",
    },
    Fault {
        versions: (1, 99, 0)..=(1, 100, 1),
        without: Some("-enable-dfa-jump-thread=false"),
        advice: "Until Rust mends it, put this under `[build]` in `.cargo/config.toml`: \
                 rustflags = [\"-Cllvm-args=-enable-dfa-jump-thread=false\"] \
                 https://github.com/rust-lang/rust/issues/165528",
    },
];

/// What is wrong with a version of Rust. `is_told` says whether somebody tells it something for every build.
fn fault(version: &str, is_told: impl Fn(&str) -> bool) -> Option<&'static Fault> {
    let version = numbers(version)?;
    FAULTS.iter().find(|it| it.versions.contains(&version) && !it.without.is_some_and(&is_told))
}

/// Looks at everything, the worst first.
pub fn examine(machine: &dyn Machine) -> Vec<Finding> {
    let everywhere = [rust, cargo, rustup, git, wrapper, cache, disk].as_slice();
    let on_a_mac = [first_launch, compiler_of_c, sdk].as_slice();
    let looks = everywhere.iter().chain(if cfg!(target_os = "macos") { on_a_mac } else { &[] });
    let mut found: Vec<_> = looks.filter_map(|look| look(machine)).collect();
    found.sort_by_key(|it| Reverse(it.level));
    found
}

fn rust(machine: &dyn Machine) -> Option<Finding> {
    let Some(text) = machine.ask("rustc", &["-vV"]) else {
        return not_here("Rust", machine);
    };
    let version = text.lines().find_map(|it| it.strip_prefix("release: ")).unwrap_or("of an unknown version");
    if let Some(fault) = fault(version, |it| machine.tells_rustc(it)) {
        let text = format!("Rust {version} can compile correct and safe code wrongly when it optimises.");
        return problem(&text, fault.advice);
    }
    let known = (1, OLDEST_RUST)..=(1, NEWEST_RUST);
    good_if_known(&format!("Rust {version}"), known, "every worktree compiles everything")
}

fn cargo(machine: &dyn Machine) -> Option<Finding> {
    let known = (1, OLDEST_CARGO)..=(1, NEWEST_CARGO);
    match machine.ask("cargo", &["-V"]) {
        Some(text) => good_if_known(&capital(text.trim()), known, "`quick` starts it for every answer"),
        None => not_here("Cargo", machine),
    }
}

/// Whoever has rustup may only lack the version that this project asks for.
fn not_here(name: &str, machine: &dyn Machine) -> Option<Finding> {
    if machine.ask("rustup", &["--version"]).is_none() {
        return problem(&format!("{name} is not here."), "Install it from https://rustup.rs");
    }
    let advice = "`rustup toolchain install` installs what this project asks for, and so does the next `cargo`.";
    problem(&format!("rustup has no {name} for this directory."), advice)
}

/// Whoever has none does not need one.
fn rustup(machine: &dyn Machine) -> Option<Finding> {
    let text = machine.ask("rustup", &["--version"])?;
    good_if_known(&capital(text.lines().next()?), (0, 0)..=NEWEST_RUSTUP, "every command asks it which Rust is yours")
}

/// Nobody has looked at how any other version works, so we do without what depends on that. `name` has the version
/// behind the first space.
fn good_if_known(name: &str, known: RangeInclusive<(u32, u32)>, so: &str) -> Option<Finding> {
    let version = name.split(' ').nth(1).and_then(numbers).map(|it| (it.0, it.1));
    let says = |it: &str, (one, two): &(u32, u32)| format!("{name} is {it} than {one}.{two}, so {so}.");
    let right = "It takes longer, and it is as right as with the ones that we know.";
    match version {
        Some(it) if it < *known.start() => warning(&says("older", known.start()), right),
        Some(it) if it > *known.end() => {
            warning(&says("newer", known.end()), &format!("{right} There may be a newer Chispa that knows it."))
        }
        _ => good(name),
    }
}

fn git(machine: &dyn Machine) -> Option<Finding> {
    match machine.ask("git", &["--version"]) {
        Some(text) => good(&capital(text.trim())),
        None => problem("Git is not here, so no version of the source can have a name.", "Install Git."),
    }
}

/// Two caches would each keep a copy, and each would hide from the other what it does.
fn wrapper(machine: &dyn Machine) -> Option<Finding> {
    let wrapper = machine.wrapper()?;
    if is_ours(&wrapper) {
        return good("The shared cache of Chispa is on for every Cargo.");
    }
    let text = format!("Cargo runs `{}` in the place of rustc, so our shared cache stays off.", wrapper.display());
    let advice = "To compare them, take it out of RUSTC_WRAPPER or of Cargo's configuration and try the same edits.";
    warning(&text, advice)
}

/// Whoever has it be right has nothing to read about it.
fn cache(machine: &dyn Machine) -> Option<Finding> {
    let wrong = machine.wrong();
    let folder = wrong.first()?.report.ancestors().nth(3)?;
    let packages: Vec<_> = wrong.iter().map(|it| format!("{} {}", it.package, it.version)).collect();
    let text = format!("The shared cache was wrong about {}, so nobody shares that.", packages.join(", "));
    let advice = format!(
        "There is a report in {}. Where Cargo runs without `chispa`, `cargo clean` takes away what was wrong.",
        folder.display()
    );
    problem(&text, &advice)
}

fn disk(machine: &dyn Machine) -> Option<Finding> {
    let text = machine.ask("df", &["-k", "."])?;
    let free: u64 = text.lines().last()?.split_whitespace().nth(3)?.parse().ok()?;
    let gigabytes = free >> 20;
    let text = format!("{gigabytes} GB free on this disk.");
    match gigabytes {
        0..2 => problem(&text, "Builds will fail. `chispa cache clear` frees some."),
        2..20 => warning(&text, "Each worktree of a large project can take several."),
        _ => good(&text),
    }
}

/// macOS reads every new program whole before its first launch, unless whoever starts it is exempt. The
/// answer is about the application that we were started from.
fn first_launch(machine: &dyn Machine) -> Option<Finding> {
    let script = r#"ObjC.import("ExecutionPolicy"); $.EPDeveloperTool.alloc.init.authorizationStatus"#;
    match machine.ask("osascript", &["-l", "JavaScript", "-e", script])?.trim() {
        "3" => good("macOS does not scan what this terminal compiles."),
        "0" | "1" | "2" => warning(
            "macOS scans every test program before its first launch, which takes about 80 ms and 5 ms per MB.",
            "You can allow this terminal in Privacy & Security, Developer Tools. It is a security decision: \
             nothing that it starts will be scanned.",
        ),
        _ => None,
    }
}

fn compiler_of_c(machine: &dyn Machine) -> Option<Finding> {
    let Some(text) = machine.ask("cc", &["--version"]) else {
        return problem("There is no C compiler, and Rust links with it.", "Run `xcode-select --install`.");
    };
    let version = text.lines().next().unwrap_or_default();
    if version.starts_with("Apple") {
        return good(version);
    }
    let text = format!("Programs are linked by `{version}`, which is not from Apple.");
    warning(&text, "Another linker can change how tests end. If you change it, everything is answered again.")
}

fn sdk(machine: &dyn Machine) -> Option<Finding> {
    let path = machine.variable("SDKROOT").or_else(|| machine.ask("xcrun", &["--show-sdk-path"]))?;
    let path = path.trim();
    if path.contains(".app/") || path.starts_with("/Library/Developer/") {
        return good(&format!("SDK in {path}"));
    }
    let text = format!("The SDK is in {path}, which is not where Apple puts it.");
    warning(&text, "Another SDK can change how programs behave. If you change it, everything is answered again.")
}

/// The three numbers of a version, without what follows them.
fn numbers(version: &str) -> Option<(u32, u32, u32)> {
    let mut numbers = version.split(['.', '-', '+']).map(|it| it.parse().ok());
    Some((numbers.next()??, numbers.next()??, numbers.next()??))
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn good(text: &str) -> Option<Finding> {
    Some(Finding { level: Level::Good, text: text.into(), advice: None })
}

fn warning(text: &str, advice: &str) -> Option<Finding> {
    Some(Finding { level: Level::Warning, text: text.into(), advice: Some(advice.into()) })
}

fn problem(text: &str, advice: &str) -> Option<Finding> {
    Some(Finding { level: Level::Problem, text: text.into(), advice: Some(advice.into()) })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// A machine where everything is as it should be, except what each test changes.
    struct Fake {
        says: BTreeMap<&'static str, String>,
        variables: BTreeMap<&'static str, &'static str>,
        wrapper: Option<PathBuf>,
        wrong: Vec<Wrong>,
        flags: &'static str,
    }

    impl Fake {
        fn healthy() -> Self {
            let says = [
                ("rustc -vV", "rustc 1.100.1 (20ddd0171 2026-11-30)\nhost: aarch64-apple-darwin\nrelease: 1.100.1\n"),
                ("cargo -V", "cargo 1.100.1 (aaaa 2026-11-30)\n"),
                ("rustup --version", "rustup 1.29.3 (aaaa 2026-11-02)\ninfo: This is the version for the rustup\n"),
                ("git --version", "git version 2.54.0 (Apple Git-157)\n"),
                (
                    "cc --version",
                    "Apple clang version 21.0.0 (clang-2100.0.123.102)\nTarget: arm64-apple-darwin27.0.0\n",
                ),
                ("osascript", "3\n"),
                ("xcrun --show-sdk-path", "/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk\n"),
                (
                    "df -k .",
                    "Filesystem 1024-blocks Used Available Capacity iused ifree %iused Mounted on\n\
                     /dev/disk3s5 971350180 830000000 114000000 88% 9 1 1% /System/Volumes/Data\n",
                ),
            ];
            let says = says.map(|(k, v)| (k, v.to_owned())).into();
            let flags = "-Cllvm-args=-enable-dfa-jump-thread=false";
            Self { says, variables: BTreeMap::new(), wrapper: None, wrong: Vec::new(), flags }
        }

        fn but(mut self, command: &'static str, says: &str) -> Self {
            self.says.insert(command, says.into());
            self
        }

        fn without(mut self, command: &str) -> Self {
            self.says.remove(command);
            self
        }

        #[cfg(target_os = "macos")]
        fn with(mut self, name: &'static str, value: &'static str) -> Self {
            self.variables.insert(name, value);
            self
        }

        fn wrapped(mut self, wrapper: &str) -> Self {
            self.wrapper = Some(wrapper.into());
            self
        }

        /// What it finds that is not good.
        fn complaints(&self) -> Vec<(Level, String)> {
            let bad = examine(self).into_iter().filter(|it| it.level != Level::Good);
            bad.map(|it| (it.level, format!("{} {}", it.text, it.advice.unwrap_or_default()))).collect()
        }

        fn complaint(&self) -> (Level, String) {
            let mut all = self.complaints();
            assert_eq!(all.len(), 1, "{all:?}");
            all.remove(0)
        }
    }

    impl Machine for Fake {
        fn ask(&self, program: &str, args: &[&str]) -> Option<String> {
            let command = [&[program], args].concat().join(" ");
            self.says.iter().find(|it| command.starts_with(it.0)).map(|it| it.1.clone())
        }
        fn variable(&self, name: &str) -> Option<String> {
            self.variables.get(name).map(|it| (*it).to_owned())
        }
        fn wrapper(&self) -> Option<PathBuf> {
            self.wrapper.clone()
        }
        fn wrong(&self) -> &[Wrong] {
            &self.wrong
        }
        fn tells_rustc(&self, words: &str) -> bool {
            self.flags.contains(words)
        }
    }

    #[test]
    fn a_cache_that_was_wrong() {
        let mut machine = Fake::healthy();
        for package in ["leaf", "mid"] {
            let report = PathBuf::from("/cache/wrong").join(package).join("0.1.0-01/report.txt");
            machine.wrong.push(Wrong { package: package.into(), version: "0.1.0".into(), report });
        }
        let (level, text) = machine.complaint();
        assert_eq!(level, Level::Problem);
        assert!(text.contains("leaf 0.1.0, mid 0.1.0") && text.contains("/cache/wrong."), "{text}");
    }

    #[test]
    fn a_healthy_machine_has_nothing_to_complain_about() {
        assert_eq!(Fake::healthy().complaints(), []);
        assert!(examine(&Fake::healthy()).iter().any(|it| it.text.contains("1.100.1")), "it says what it saw");
    }

    #[test]
    fn versions_of_rust_that_compile_wrongly() {
        let with = |version: &str, flags: &'static str| {
            let machine = Fake::healthy().but("rustc -vV", &format!("rustc {version}\nrelease: {version}\n"));
            Fake { flags, ..machine }
        };
        for (bad, why) in [("1.94.0", "158206"), ("1.95.0", "158206"), ("1.96.0", "158206"), ("1.99.0", "165528")] {
            let (level, text) = with(bad, "").complaint();
            assert_eq!(level, Level::Problem);
            assert!(text.contains(bad) && text.contains(why), "{text}");
        }
        for good in ["1.78.0", "1.93.1", "1.96.1", "1.98.1", "1.100.2"] {
            assert_eq!(with(good, "").complaints(), [], "{good}");
        }
        // Whoever does what it says has nothing to read any more, if it is about their version.
        let advice = with("1.100.1", "").complaint().1.leak();
        assert_eq!(with("1.100.1", advice).complaints(), []);
        assert_eq!(with("1.96.0", advice).complaint().0, Level::Problem);
    }

    /// What we hand out is optimised too.
    #[test]
    fn we_compile_ourselves_without_the_faults_that_we_know() {
        let toolchain = include_str!("../../../rust-toolchain.toml");
        let ours = toolchain.lines().find_map(|it| it.strip_prefix("channel = \"")?.strip_suffix('"')).unwrap();
        let told = include_str!("../../../.cargo/config.toml");
        assert!(numbers(ours).is_some() && fault(ours, |it| told.contains(it)).is_none());
    }

    #[test]
    fn versions_that_we_do_not_know() {
        for (command, says, is, so) in [
            ("rustc -vV", "release: 1.77.2\n", "older than 1.78", "every worktree compiles everything"),
            ("rustc -vV", "release: 1.101.0-nightly\n", "newer than 1.100", "every worktree compiles everything"),
            ("cargo -V", "cargo 1.99.0 (aaaa 2026-10-22)\n", "older than 1.100", "`quick` starts it for every answer"),
            ("cargo -V", "cargo 1.101.0 (aaaa 2027-01-14)\n", "newer than 1.100", "`quick` starts it for every answer"),
            ("rustup --version", "rustup 1.30.0 (aaaa)\ninfo: more\n", "newer than 1.29", "every command asks it"),
        ] {
            let (level, text) = Fake::healthy().but(command, says).complaint();
            assert!(level == Level::Warning && text.contains(is) && text.contains(so), "{text}");
        }
        assert_eq!(Fake::healthy().without("rustup --version").complaints(), []);
    }

    #[test]
    fn what_is_missing() {
        for (command, name) in [("rustc -vV", "Rust"), ("cargo -V", "Cargo"), ("git --version", "Git")] {
            let (level, text) = Fake::healthy().without(command).complaint();
            assert!(level == Level::Problem && text.contains(name), "{text}");
        }
        let missing = Fake::healthy().without("rustc -vV");
        assert!(missing.complaint().1.contains("`rustup toolchain install`"), "it may only be the one of this project");
        assert!(missing.without("rustup --version").complaint().1.contains("https://rustup.rs"));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn tools_that_are_not_from_apple() {
        let (level, text) = Fake::healthy().but("cc --version", "clang version 19.1.7\n").complaint();
        assert!(level == Level::Warning && text.contains("clang version 19.1.7"), "{text}");
        let (level, text) = Fake::healthy().with("SDKROOT", "/nix/store/abc-apple-sdk-14.4").complaint();
        assert!(level == Level::Warning && text.contains("/nix/store"), "{text}");
        assert_eq!(Fake::healthy().without("cc --version").complaint().0, Level::Problem);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_terminal_whose_programs_are_scanned() {
        let (level, text) = Fake::healthy().but("osascript", "2\n").complaint();
        assert!(level == Level::Warning && text.contains("Developer Tools"), "{text}");
        assert_eq!(Fake::healthy().without("osascript").complaints(), [], "we cannot tell, so we say nothing");
    }

    #[test]
    fn a_disk_that_is_nearly_full() {
        let with = |free: u64| {
            Fake::healthy().but("df -k .", &format!("Filesystem x\n/dev/disk3s5 971350180 1 {free} 88% /\n"))
        };
        assert_eq!(with(9 << 20).complaint().0, Level::Warning);
        assert_eq!(with(1 << 20).complaint().0, Level::Problem);
        assert!(with(9 << 20).complaint().1.contains("9 GB"));
        assert_eq!(
            Fake::healthy().but("df -k .", "something else").complaints(),
            [],
            "what we cannot read is not a problem"
        );
    }

    #[test]
    fn a_second_cache() {
        let (level, text) = Fake::healthy().wrapped("/opt/homebrew/bin/sccache").complaint();
        assert!(level == Level::Warning && text.contains("sccache"), "{text}");
        assert_eq!(Fake::healthy().wrapped("/usr/local/bin/chispa-rustc").complaints(), []);
    }

    #[test]
    fn the_worst_comes_first() {
        let found = examine(&Fake::healthy().without("git --version").wrapped("sccache"));
        let levels: Vec<_> = found.iter().map(|it| it.level).collect();
        assert_eq!(&levels[..3], [Level::Problem, Level::Warning, Level::Good]);
    }

    #[test]
    fn this_machine_can_be_asked() {
        let here = Here { dir: Path::new("/"), wrapper: None, wrong: Vec::new() };
        assert!(here.ask("rustc", &["-vV"]).unwrap().contains("host: "));
        assert_eq!(here.ask("there-is-no-such-program", &["-v"]), None);
        assert_eq!(here.ask("sh", &["-c", "echo $RUSTUP_AUTO_INSTALL"]).unwrap(), "0\n", "it only looks");
    }
}
