//! What the words of a `cargo test` mean: [those for Cargo](of_cargo), and [those for the test programs](of_programs),
//! which get what comes after `--`.
//!
//! Every option that we know is here once, for whoever has to understand a command. The tests ask Cargo and a test
//! program which ones they have, so a new Rust with another one turns them red. Until somebody has put it here nobody
//! knows what it does, and that is what we say.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

use Does::{Less, Nothing, Packages, Programs};

/// What an option does to the tests of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Does {
    /// It chooses packages.
    Packages,
    /// It chooses some of the programs of a package. None is for all of them: `--all-targets` leaves out the doc tests.
    Programs,
    /// With it some tests do not run, or none.
    Less,
    /// Nothing of that. With other features, or for another machine, there can be other tests. That is for whoever
    /// asks.
    Nothing,
}

/// An option that we know.
#[derive(Debug)]
pub struct Known {
    /// What it is called, with its dashes.
    pub name: &'static str,
    /// What it does.
    pub does: Does,
    /// Whether it only chooses what to build and what to run, and with the same files always means the same. The engine
    /// `quick` answers with no others.
    pub is_for_quick: bool,
    short: Option<u8>,
    takes_a_value: bool,
}

const fn flag(name: &'static str, does: Does) -> Known {
    Known { name, does, is_for_quick: false, short: None, takes_a_value: false }
}

const fn value(name: &'static str, does: Does) -> Known {
    Known { takes_a_value: true, ..flag(name, does) }
}

impl Known {
    const fn short(self, letter: u8) -> Self {
        Self { short: Some(letter), ..self }
    }

    const fn quick(self) -> Self {
        Self { is_for_quick: true, ..self }
    }
}

const CARGO: &[Known] = &[
    flag("--all", Packages).quick(),
    flag("--all-features", Nothing).quick(),
    flag("--all-targets", Programs).quick(),
    value("--bench", Programs).quick(),
    flag("--benches", Programs).quick(),
    value("--bin", Programs).quick(),
    flag("--bins", Programs).quick(),
    value("--color", Nothing),
    value("--config", Nothing),
    flag("--doc", Programs).quick(),
    value("--example", Programs).quick(),
    flag("--examples", Programs).quick(),
    value("--exclude", Packages).quick(),
    value("--features", Nothing).short(b'F').quick(),
    flag("--frozen", Nothing).quick(),
    flag("--future-incompat-report", Nothing),
    flag("--help", Less).short(b'h'),
    flag("--ignore-rust-version", Nothing),
    value("--jobs", Nothing).short(b'j').quick(),
    flag("--lib", Programs).quick(),
    flag("--locked", Nothing).quick(),
    // The short one is new in 1.97.
    value("--manifest-path", Nothing).short(b'm'),
    value("--message-format", Nothing),
    flag("--no-default-features", Nothing).quick(),
    flag("--no-fail-fast", Nothing).quick(),
    flag("--no-run", Less),
    flag("--offline", Nothing).quick(),
    value("--package", Packages).short(b'p').quick(),
    value("--profile", Nothing).quick(),
    flag("--quiet", Nothing).short(b'q').quick(),
    flag("--release", Nothing).short(b'r').quick(),
    value("--target", Nothing).quick(),
    value("--target-dir", Nothing),
    value("--test", Programs).quick(),
    flag("--tests", Programs).quick(),
    flag("--timings", Nothing),
    flag("--unit-graph", Less),
    flag("--verbose", Nothing).short(b'v'),
    flag("--workspace", Packages).quick(),
    // Each nightly takes other values, and with `help` nothing runs.
    value("-Z", Less).short(b'Z'),
];

const PROGRAMS: &[Known] = &[
    // Those run instead of the tests.
    flag("--bench", Less),
    value("--color", Nothing),
    flag("--ensure-time", Nothing),
    flag("--exact", Nothing),
    flag("--exclude-should-panic", Less),
    // If all of them pass, all have run.
    flag("--fail-fast", Nothing),
    flag("--force-run-in-process", Nothing),
    value("--format", Nothing),
    flag("--help", Less).short(b'h'),
    flag("--ignored", Less),
    flag("--include-ignored", Nothing),
    flag("--list", Less),
    value("--logfile", Nothing),
    flag("--no-capture", Nothing),
    // It works, and `--help` does not list it any more.
    flag("--nocapture", Nothing),
    flag("--quiet", Nothing).short(b'q'),
    flag("--report-time", Nothing),
    flag("--show-output", Nothing),
    flag("--shuffle", Nothing),
    value("--shuffle-seed", Nothing),
    value("--skip", Less),
    flag("--test", Nothing),
    value("--test-threads", Nothing),
    value("-Z", Nothing).short(b'Z'),
];

/// A word of a command, with the next one if that is its value.
#[derive(Debug)]
pub struct Word<'a> {
    /// The first of them, as somebody typed it.
    pub text: &'a OsStr,
    /// The options in it that we know, which can be several, as in `-qr`.
    pub options: Vec<&'static Known>,
    /// Whether that is all of it. If there is something else in it, nobody can tell what the command does. The name of
    /// a test is no option at all.
    pub is_known: bool,
    /// What the last option takes, if somebody has said it.
    pub value: Option<&'a OsStr>,
    /// Which word that is the end of, or this one if there is no value.
    pub at: usize,
}

impl Word<'_> {
    /// Whether this option is in it, by its long name.
    pub fn has(&self, name: &str) -> bool {
        self.options.iter().any(|it| it.name == name)
    }

    /// Whether it is no option at all. Then it is the name of a test, or a part of one.
    pub fn is_name(&self) -> bool {
        !is_option(self.text)
    }
}

/// The words of a command, from the one after `test` on, that are for Cargo.
pub fn of_cargo<W: AsRef<OsStr>>(args: &[W]) -> Vec<Word<'_>> {
    read(&args[..dashes(args)], CARGO)
}

/// Those that Cargo gives to the test programs.
pub fn of_programs<W: AsRef<OsStr>>(args: &[W]) -> Vec<Word<'_>> {
    read(args.get(dashes(args) + 1..).unwrap_or_default(), PROGRAMS)
}

/// Whether Cargo is told this option, by its long name.
pub fn has<W: AsRef<OsStr>>(args: &[W], name: &str) -> bool {
    of_cargo(args).iter().any(|it| it.has(name))
}

/// Where the `--` is, or the end.
fn dashes<W: AsRef<OsStr>>(args: &[W]) -> usize {
    args.iter().position(|it| it.as_ref() == "--").unwrap_or(args.len())
}

fn read<'a, W: AsRef<OsStr>>(args: &'a [W], all: &'static [Known]) -> Vec<Word<'a>> {
    let mut args = args.iter().map(AsRef::as_ref).enumerate().peekable();
    let mut words = Vec::new();
    while let Some((at, text)) = args.next() {
        let mut word = understand(at, text, all);
        let is_missing = word.value.is_none() && word.options.last().is_some_and(|it| it.takes_a_value);
        if let Some((at, value)) = args.next_if(|(_, it)| is_missing && is_value(it)) {
            word = Word { at, value: Some(value), ..word };
        }
        words.push(word);
    }
    words
}

/// What there is in the word at this place: `--one=value`, `-ab`, `-abvalue` or `-ab=value`.
fn understand<'a>(at: usize, text: &'a OsStr, all: &'static [Known]) -> Word<'a> {
    let bytes = text.as_bytes();
    let mut word = Word { text, options: Vec::new(), is_known: bytes.len() > 1 && is_option(text), value: None, at };
    if bytes.starts_with(b"--") {
        let end = bytes.iter().position(|it| *it == b'=').unwrap_or(bytes.len());
        word.value = bytes.get(end + 1..).map(OsStr::from_bytes);
        let is_it = |it: &&Known| it.name.as_bytes() == &bytes[..end] && (it.takes_a_value || word.value.is_none());
        word.options.extend(all.iter().find(is_it));
        word.is_known = !word.options.is_empty();
        return word;
    }
    let mut letters = bytes.strip_prefix(b"-").unwrap_or_default();
    while let [letter, rest @ ..] = letters {
        let known = all.iter().find(|it| it.short == Some(*letter));
        word.options.extend(known);
        word.is_known &= known.is_some();
        if known.is_some_and(|it| it.takes_a_value) && !rest.is_empty() {
            word.value = Some(OsStr::from_bytes(rest.strip_prefix(b"=").unwrap_or(rest)));
            return word;
        }
        letters = rest;
    }
    word
}

fn is_option(word: &OsStr) -> bool {
    word.as_bytes().starts_with(b"-")
}

/// Whether a word can be the value of the option before it. What begins with a dash is an option here, also if somebody
/// takes it for a value, so none is overlooked. But `--jobs -2` leaves two processors for others.
fn is_value(word: &OsStr) -> bool {
    !is_option(word) || word.to_str().is_some_and(|it| it.parse::<i32>().is_ok())
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    /// The options that a program lists, each with all its names, and whether it takes a value.
    fn listed(program: &mut Command) -> Vec<(Vec<String>, bool)> {
        let output = program.arg("--help").env("CARGO_TERM_COLOR", "never").output().unwrap();
        let help = String::from_utf8(output.stdout).unwrap();
        // What each one does is further to the right, or two spaces after it.
        let is_one =
            |it: &&str| it.trim_start().starts_with('-') && (1..9).contains(&(it.len() - it.trim_start().len()));
        let names_of = |line: &str| {
            let words = line.trim_start().split("  ").next().unwrap_or_default().split([' ', ',']);
            let words = words.map(|it| it.trim_end_matches("...").to_owned()).filter(|it| !it.is_empty());
            let (names, values): (Vec<_>, Vec<_>) = words.partition(|it| it.starts_with('-'));
            (names, !values.is_empty())
        };
        help.lines().filter(is_one).map(names_of).collect()
    }

    /// If this fails with a new Rust, somebody has to find out what the new option does to the tests.
    #[test]
    fn all_that_cargo_and_a_test_program_list_is_known() {
        let mut cargo = Command::new("cargo");
        // This one is a test program too.
        let mut program = Command::new(std::env::current_exe().unwrap());
        for (listed, all) in [(listed(cargo.arg("test")), CARGO), (listed(&mut program), PROGRAMS)] {
            assert!(listed.len() > 20, "is that all? {listed:?}");
            for (names, takes_a_value) in listed {
                for name in &names {
                    let known = understand(0, OsStr::new(name), all);
                    let is_it =
                        |it: &&Known| names.iter().any(|name| name == it.name) && it.takes_a_value == takes_a_value;
                    let is_one = known.is_known && known.options.len() == 1;
                    assert!(is_one && known.options.iter().all(is_it), "nobody knows {names:?} here: {known:?}");
                }
            }
        }
    }

    #[test]
    fn a_word_can_have_several_options_and_the_value_of_the_last_one() {
        let read = |args: &str| {
            let args: Vec<_> = args.split(' ').collect();
            let said = |it: &Word| {
                let options: Vec<_> = it.options.iter().map(|it| it.name).collect();
                format!("{}={}@{}", options.join(""), it.value.unwrap_or_default().display(), it.at)
            };
            of_cargo(&args).iter().map(said).collect::<Vec<_>>().join(" ")
        };
        for (args, expected) in [
            ("--package leaf --lib", "--package=leaf@1 --lib=@2"),
            ("--package=leaf -- --lib", "--package=leaf@0"),
            ("-p leaf -pleaf -p=leaf", "--package=leaf@1 --package=leaf@2 --package=leaf@3"),
            ("-vqr -vmleaf/Cargo.toml", "--verbose--quiet--release=@0 --verbose--manifest-path=leaf/Cargo.toml@1"),
            ("-pm -rm x", "--package=m@0 --release--manifest-path=x@2"),
            ("-m= -m", "--manifest-path=@0 --manifest-path=@1"),
            ("--test --lib adds", "--test=@0 --lib=@1 =@2"),
            ("--jobs -2 -j -2 -r", "--jobs=-2@1 --jobs=-2@3 --release=@4"),
            ("--new x -rXm x", "=@0 =@1 --release--manifest-path=x@3"),
        ] {
            assert_eq!(read(args), expected, "{args}");
        }
        for unknown in ["--new", "--new=value", "--lib=value", "-X", "-vX", "-Xm", "-r=value", "-2", "-", "adds"] {
            assert!(!of_cargo(&[unknown])[0].is_known, "{unknown}");
        }
        assert_eq!(of_programs(&["--lib", "--", "--skip", "a", "--"]).len(), 2);
        assert!(of_programs(&["--skip", "a"]).is_empty() && of_programs(&["--"]).is_empty());
    }
}
