//! How to start a program exactly as somebody else would have started it.
//!
//! That includes all the variables of the person, and some of those can be secrets. So a launch goes from one process
//! to another through a pipe, and what stays on the disk is only what is not the same as in our own process.

use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;

/// How the line starts that tells whoever reads what Cargo prints how to run some tests.
pub(super) const TESTS: &str = "chispa-launch ";
/// The same, for how to compile something.
pub(super) const COMPILE: &str = "chispa-compile ";

// How each `Change` is written.
const SET: &str = "=";
const IN_FRONT: &str = "+";
const GONE: &str = "-";

/// What rustdoc wants before each thing that it has to tell the examples.
const TEST_ARGS: &str = "--test-args";

pub(super) type Variables = BTreeMap<OsString, OsString>;

/// What a variable is for a program, if it is not the same as for whoever asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Change<'a> {
    Set(&'a OsStr),
    /// A list with this in front of what whoever asked has. rustup does that with `PATH`. It has to be said in this
    /// way, because somebody else has another one, and because it is not ours to write down.
    InFront(&'a OsStr),
    Gone,
}

impl<'a> Change<'a> {
    /// How it is written: what kind it is, and its value.
    pub(super) fn parts(self) -> (&'static str, &'a OsStr) {
        match self {
            Self::Set(value) => (SET, value),
            Self::InFront(more) => (IN_FRONT, more),
            Self::Gone => (GONE, OsStr::new("")),
        }
    }
}

/// A program with everything it gets when it starts, except its input and output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// The file.
    pub program: PathBuf,
    /// What it is told.
    pub args: Vec<OsString>,
    /// Where it starts.
    pub dir: PathBuf,
    /// All the variables that it gets.
    pub variables: BTreeMap<OsString, OsString>,
}

impl Launch {
    /// The one we would do now, with our own directory and variables.
    pub(super) fn here(program: PathBuf, args: Vec<OsString>) -> io::Result<Self> {
        Ok(Self { program, args, dir: env::current_dir()?, variables: env::vars_os().collect() })
    }

    /// A variable that it gets.
    pub(super) fn variable(&self, name: &str) -> Option<&OsStr> {
        self.variables.get(OsStr::new(name)).map(OsString::as_os_str)
    }

    /// What comes after an argument like `--crate-name`.
    pub(super) fn after(&self, arg: &str) -> impl Iterator<Item = &OsStr> {
        self.args.windows(2).filter(move |it| it[0] == arg).map(|it| it[1].as_os_str())
    }

    /// What Cargo made for it: the program itself, or the library whose documentation it tests.
    pub fn made(&self) -> &Path {
        let name = self.after("--crate-name").next().unwrap_or_default().as_bytes();
        let own = |it: &&OsStr| it.as_bytes().strip_prefix(name).is_some_and(|it| it.starts_with(b"="));
        self.after("--extern").find(own).and_then(library).unwrap_or(&self.program)
    }

    /// Whether it tests what is written in the documentation of a library.
    pub fn is_documentation(&self) -> bool {
        self.made() != self.program
    }

    /// Whether it compiles something that Cargo has downloaded, which is what it does not want warnings about.
    pub(super) fn is_download(&self) -> bool {
        self.args.iter().any(|it| it == "--cap-lints")
    }

    /// The package that it compiles, with its version: `leaf@0.1.0`.
    pub(super) fn package(&self) -> Option<String> {
        let [name, version] = ["CARGO_PKG_NAME", "CARGO_PKG_VERSION"].map(|it| self.variable(it)?.to_str());
        Some(format!("{}@{}", name?, version?))
    }

    /// The libraries that it names.
    pub(super) fn libraries(&self) -> impl Iterator<Item = &Path> {
        self.after("--extern").filter_map(library)
    }

    /// The programs that its variables tell it about, each one with its variable. Those that `ours` do not have are of
    /// its own package, and Cargo has said where they are.
    pub(super) fn programs(&self) -> impl Iterator<Item = (&OsString, &OsString)> {
        self.variables.iter().filter(|it| it.0.as_bytes().starts_with(b"CARGO_BIN_EXE_"))
    }

    /// What is not the same as in `ours`, by the names of the variables.
    pub(super) fn changes<'a>(&'a self, ours: &'a Variables) -> impl Iterator<Item = (&'a OsStr, Change<'a>)> {
        let other = self.variables.iter().filter(|(name, value)| ours.get(*name) != Some(value));
        let change = |(name, value): (&'a OsString, &'a OsString)| {
            let more = ours.get(name).and_then(|it| in_front(value, it));
            (name.as_os_str(), more.map_or(Change::Set(value), Change::InFront))
        };
        let gone = ours.keys().filter(|it| !self.variables.contains_key(*it));
        other.map(change).chain(gone.map(|it| (it.as_os_str(), Change::Gone)))
    }

    /// The same without the [words](super::asked::words) that Cargo gives to the tests, and where they were. Nothing if
    /// they are not where it puts them: before anything else, or for rustdoc before what somebody has configured.
    pub(super) fn without(&self, words: &[impl AsRef<OsStr>]) -> Option<(Self, usize)> {
        let first = || self.args.iter().position(|it| it == TEST_ARGS).unwrap_or(self.args.len());
        let at = if self.is_documentation() { first() } else { 0 };
        let (before, rest) = self.args.split_at(at);
        let args = [before, rest.strip_prefix(&*self.telling(words))?].concat();
        Some((Self { args, ..self.clone() }, at))
    }

    /// The same with others in that place. Nothing if there is no such place.
    pub(super) fn with(self, words: &[impl AsRef<OsStr>], at: usize) -> Option<Self> {
        let (before, rest) = self.args.split_at_checked(at)?;
        let args = [before, &self.telling(words), rest].concat();
        Some(Self { args, ..self })
    }

    /// How Cargo gives them to the tests.
    fn telling(&self, words: &[impl AsRef<OsStr>]) -> Vec<OsString> {
        let before = self.is_documentation().then_some(OsStr::new(TEST_ARGS));
        words.iter().flat_map(|it| before.into_iter().chain([it.as_ref()])).map(OsStr::to_owned).collect()
    }

    pub(super) fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args).current_dir(&self.dir).env_clear().envs(&self.variables);
        command
    }

    /// Tells it to whoever reads what we print. `what` is how the line starts.
    pub(super) fn say(&self, what: &str) -> io::Result<()> {
        let mut line = String::from(what);
        for byte in self.bytes(&Variables::new()) {
            _ = write!(line, "{byte:02x}");
        }
        line.push('\n');
        io::stdout().write_all(line.as_bytes())
    }

    /// The one that a line tells, if it starts with `what`. It is an error if it is damaged.
    pub(super) fn said(line: &str, what: &str) -> Option<io::Result<Self>> {
        let digits = line.strip_prefix(what)?.as_bytes();
        let byte = |it: &[u8]| u8::from_str_radix(std::str::from_utf8(it).ok()?, 16).ok();
        let bytes: Option<Vec<_>> = digits.chunks(2).map(byte).collect();
        let bytes = bytes.filter(|_| digits.len().is_multiple_of(2));
        let launch = bytes.and_then(|it| Self::read_bytes(&it, Variables::new()));
        Some(launch.ok_or_else(|| io::Error::other("what Cargo wanted to run was lost")))
    }

    /// As text, to be a part of a file. Nobody can read there what is in the variables that are like `ours`. Nothing if
    /// it has something that is not text.
    pub(super) fn written(&self, ours: &Variables) -> Option<String> {
        String::from_utf8(self.bytes(ours)).ok()
    }

    /// The one that was [written], with `ours` as they are now.
    ///
    /// [written]: Self::written
    pub(super) fn from_written(text: &str, ours: Variables) -> Option<Self> {
        Self::read_bytes(text.as_bytes(), ours)
    }

    fn bytes(&self, ours: &Variables) -> Vec<u8> {
        let changes: Vec<_> = self.changes(ours).collect();
        let mut bytes = Vec::new();
        let mut word = |it: &OsStr| {
            // Neither an argument nor a variable can contain a zero.
            bytes.extend_from_slice(it.as_bytes());
            bytes.push(0);
        };
        word(self.program.as_os_str());
        word(self.dir.as_os_str());
        word(self.args.len().to_string().as_ref());
        self.args.iter().for_each(|it| word(it));
        word(changes.len().to_string().as_ref());
        for (name, change) in changes {
            let (kind, value) = change.parts();
            [name, kind.as_ref(), value].into_iter().for_each(&mut word);
        }
        bytes
    }

    fn read_bytes(bytes: &[u8], ours: Variables) -> Option<Self> {
        let mut words = bytes.strip_suffix(&[0])?.split(|it| *it == 0);
        let mut word = || words.next().map(|it| OsString::from_vec(it.to_vec()));
        let (program, dir) = (word()?.into(), word()?.into());
        let args = (0..number(&word()?)?).map(|_| word()).collect::<Option<_>>()?;
        let mut variables = ours;
        for _ in 0..number(&word()?)? {
            let (name, kind, mut value) = (word()?, word()?, word()?);
            match kind.to_str()? {
                SET => _ = variables.insert(name, value),
                IN_FRONT => {
                    // Whoever has none gets something else, and only the one who puts it in front knows what.
                    value.push(variables.get(&name).filter(|it| !it.is_empty())?);
                    variables.insert(name, value);
                }
                GONE => _ = variables.remove(&name),
                _ => return None,
            }
        }
        words.next().is_none().then_some(Self { program, args, dir, variables })
    }
}

/// What a list has in front of another one, which cannot be empty: `/more:` in `/more:/usr/bin:/bin`.
fn in_front<'a>(whole: &'a OsStr, list: &OsStr) -> Option<&'a OsStr> {
    let more = whole.as_bytes().strip_suffix(list.as_bytes()).filter(|it| !list.is_empty() && it.ends_with(b":"))?;
    Some(OsStr::from_bytes(more))
}

/// `leaf=/target/libleaf.rlib`, `priv:leaf=…`
fn library(value: &OsStr) -> Option<&Path> {
    let at = value.as_bytes().iter().position(|it| *it == b'=')?;
    Some(Path::new(OsStr::from_bytes(&value.as_bytes()[at + 1..])))
}

fn number(word: &OsStr) -> Option<usize> {
    word.to_str()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    fn launch(program: &str, args: &[&str]) -> Launch {
        Launch {
            program: program.into(),
            args: args.iter().map(Into::into).collect(),
            dir: "/work/a dir".into(),
            variables: [("EMPTY".into(), "".into()), ("LINES".into(), "a\nb=c".into())].into(),
        }
    }

    fn line(launch: &Launch) -> String {
        launch.bytes(&Variables::new()).iter().fold(TESTS.to_owned(), |all, it| format!("{all}{it:02x}"))
    }

    #[test]
    fn what_is_said_can_be_heard() {
        let strange = OsString::from_vec(vec![b'x', 0xff, b' ', b'\n']);
        for launch in
            [launch("/bin/one", &["", "--exact", "a b"]), Launch { args: vec![strange], ..launch("two", &[]) }]
        {
            assert_eq!(Launch::said(&line(&launch), TESTS).unwrap().unwrap(), launch);
            assert!(Launch::said(&line(&launch), COMPILE).is_none());
        }
        assert!(Launch::said("     Running tests/a.rs (target/debug/deps/a-1)", TESTS).is_none());
    }

    #[test]
    fn half_of_it_is_nothing() {
        let line = line(&launch("/bin/one", &["a"]));
        for end in [line.len() - 1, line.len() - 2, line.len() - 20, TESTS.len()] {
            assert!(Launch::said(&line[..end], TESTS).unwrap().is_err(), "{end}");
        }
        assert!(Launch::said(&format!("{line}00"), TESTS).unwrap().is_err(), "and more is nothing either");
    }

    #[test]
    fn what_is_ours_is_not_written_and_is_as_it_is_now() {
        let ours = |token: &str| -> Variables {
            let all = [("TOKEN", token), ("LINES", "7"), ("ONLY_OURS", "x")];
            all.map(|(name, value)| (name.into(), value.into())).into()
        };
        let mut launch = launch("/bin/one", &["a"]);
        launch.variables.insert("TOKEN".into(), "secret".into());
        let text = launch.written(&ours("secret")).unwrap();
        assert!(!text.contains("secret"));
        assert_eq!(Launch::from_written(&text, ours("secret")), Some(launch.clone()));

        // Whoever runs it now would get the new one.
        launch.variables.insert("TOKEN".into(), "another".into());
        assert_eq!(Launch::from_written(&text, ours("another")), Some(launch.clone()));
        launch.variables.remove(OsStr::new("TOKEN"));
        assert_eq!(Launch::from_written(&text, Variables::new()), Some(launch.clone()));

        launch.args.push(OsString::from_vec(vec![0xff]));
        assert_eq!(launch.written(&Variables::new()), None, "it is not text");
    }

    #[test]
    fn what_is_in_front_of_ours_is_in_front_of_theirs_too() {
        let ours = |path: &str| -> Variables { [("PATH".into(), path.into()), ("DIGIT".into(), "1".into())].into() };
        let path = |it: &Launch| it.variable("PATH").map(OsStr::to_owned);
        let mut launch = launch("/bin/one", &[]);
        launch.variables.extend(ours("/cargo/bin:/mine/salado:/bin"));
        launch.variables.insert("DIGIT".into(), "11".into());
        let text = launch.written(&ours("/mine/salado:/bin")).unwrap();
        assert!(!text.contains("salado"), "{text:?}");
        assert_eq!(Launch::from_written(&text, ours("/mine/salado:/bin")), Some(launch.clone()));
        let now = Launch::from_written(&text, ours("/theirs")).unwrap();
        assert_eq!(path(&now).unwrap(), "/cargo/bin:/theirs");
        for nobody in [ours(""), Variables::new()] {
            assert_eq!(Launch::from_written(&text, nobody), None);
        }

        // These are not in front of anything.
        for (value, theirs) in [("/cargo/bin", "/cargo/bin"), ("/cargo/bin:/bin", ""), ("/a/bin", "bin")] {
            launch.variables.insert("PATH".into(), value.into());
            let text = launch.written(&ours(theirs)).unwrap();
            let now = Launch::from_written(&text, ours(theirs)).unwrap();
            assert_eq!((path(&now).unwrap(), now.variable("DIGIT")), (value.into(), Some("11".as_ref())));
            assert_eq!(path(&Launch::from_written(&text, ours("/more")).unwrap()).unwrap() == "/more", value == theirs);
        }
    }

    #[test]
    fn the_tests_can_be_told_something_else() {
        let words = |it: &'static str| it.split_whitespace().map(OsStr::new).collect::<Vec<_>>();
        let starts = |args: &str| launch("/bin/one", &args.split_whitespace().collect::<Vec<_>>());
        let library = "--crate-name leaf --extern leaf=/x/libleaf.rlib";
        let rustdoc = |more: &str| starts(&format!("{library} {more} --cfg a --test-args --theirs"));
        for (then, now, before, after) in [
            ("adds", "b --exact", starts("adds"), starts("b --exact")),
            ("adds --exact", "b", starts("adds --exact --quiet"), starts("b --quiet")),
            ("a", "b c", rustdoc("--test-args a"), rustdoc("--test-args b --test-args c")),
            (
                "a a",
                "b",
                rustdoc("--test-args a --test-args a --test-args --quiet"),
                rustdoc("--test-args b --test-args --quiet"),
            ),
        ] {
            let (silent, at) = before.without(&words(then)).unwrap();
            assert_eq!(silent.clone().with(&words(then), at), Some(before));
            assert_eq!(silent.clone().with(&words(now), at), Some(after));
            assert_eq!(silent.clone().with(&words(now), silent.args.len() + 1), None);
        }
        for (told, args) in [("a", starts("--quiet a")), ("a b", starts("a")), ("a", rustdoc("")), ("a", rustdoc("a"))]
        {
            assert_eq!(args.without(&words(told)), None, "{args:?}");
        }
    }

    #[test]
    fn it_starts_as_it_was_said_and_with_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = launch("/bin/sh", &["-c", "pwd; echo \"$0 $LINES\"; env | grep -c HOME", "me"]);
        launch.dir = dir.path().canonicalize().unwrap();
        let output = launch.command().output().unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap(), format!("{}\nme a\nb=c\n0\n", launch.dir.display()));
    }

    #[test]
    fn its_parts_can_be_asked_for() {
        let launch = launch("rustdoc", &["--crate-name", "leaf", "--extern", "a=1", "--extern", "b=2"]);
        assert_eq!(launch.after("--extern").collect::<Vec<_>>(), ["a=1", "b=2"]);
        assert_eq!(launch.libraries().collect::<Vec<_>>(), [Path::new("1"), Path::new("2")]);
        assert_eq!(launch.variable("EMPTY"), Some("".as_ref()));
        assert_eq!(launch.variable("NONE"), None);
    }

    #[test]
    fn it_is_about_what_cargo_made() {
        let made = |args: &str| {
            let launch = launch("/bin/x", &args.split(' ').collect::<Vec<_>>());
            (launch.made().display().to_string(), launch.is_documentation())
        };
        assert_eq!(made("--quiet leaf"), ("/bin/x".into(), false));
        let args = "--crate-name leaf --test src/lib.rs --extern leaf_more=/t/more.rlib --extern leaf=/t/leaf.rlib";
        assert_eq!(made(args), ("/t/leaf.rlib".into(), true));
    }

    #[test]
    fn a_damaged_one_is_not_there_or_is_another_one() {
        let launch = launch("/bin/one", &["--crate-name", "leaf", "--extern", "leaf=/t/leaf.rlib"]);
        let line = line(&launch);
        read_damaged(&[launch.bytes(&Variables::new()), line.into_bytes()], |text| {
            let said = Launch::said(&String::from_utf8_lossy(text), TESTS).and_then(Result::ok);
            for launch in said.into_iter().chain(Launch::read_bytes(text, Variables::new())) {
                _ = (launch.made(), launch.libraries().count());
                let again = Launch::read_bytes(&launch.bytes(&Variables::new()), Variables::new());
                assert_eq!(again, Some(launch));
            }
        });
    }
}
