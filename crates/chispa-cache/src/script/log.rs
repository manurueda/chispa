//! Understands what our library writes down of a script (`watcher/script.rs`).

use std::collections::BTreeSet;
use std::path::Path;

use crate::arguments::Reason;
use crate::watcher::{Seen, WATCHING};

/// Everything that a script did where we could see it.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Acts {
    /// What it looked at. The programs that let us in are in here too.
    pub seen: Seen,
    /// The programs and libraries that were in memory, without those of the system.
    pub loaded: BTreeSet<String>,
    /// Where it wrote.
    pub written: BTreeSet<String>,
    /// The links that it made: where each one is, and where it leads.
    pub links: Vec<(String, String)>,
    pub starts: Vec<Start>,
    /// Whether the crate `cc` has a copy of all the variables.
    pub has_copied: bool,
    /// How many programs let us in, besides the script.
    pub open: usize,
}

/// A program that a script started.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Start {
    /// A path, or only a name.
    pub program: String,
    /// Where that program was, if there was one.
    pub found: Option<String>,
    /// Where it works, if the library had to say it.
    pub folder: Option<String>,
    /// What the script tells it, without its name.
    pub words: Vec<String>,
    /// The variables that it gets from the script and the script did not get, each one with its value.
    pub given: Vec<String>,
    /// Those that choose Apple's tools, if the program does not get them.
    pub without: Vec<String>,
    /// The words that are files in which a C compiler finds nothing but what it writes down.
    pub plain: Vec<String>,
}

/// Why we do not know what a script did.
#[derive(Debug, PartialEq)]
pub(super) enum Blind {
    /// The library did not start.
    Outside,
    /// It did something that we cannot follow.
    Lost(Reason),
}

impl Start {
    /// The names of the variables that the program gets from the script.
    pub fn names_given(&self) -> impl Iterator<Item = &str> {
        self.given.iter().filter_map(|it| it.split_once('=')).map(|it| it.0)
    }

    pub fn gives(&self, name: &str) -> bool {
        self.names_given().any(|it| it == name)
    }

    /// Where the program works, if the script works in `usual`.
    pub fn folder<'a>(&'a self, usual: &'a Path) -> &'a Path {
        self.folder.as_deref().map_or(usual, Path::new)
    }
}

impl Acts {
    /// Reads a log. Every line ends with a zero, and starts with a letter that says what it is.
    pub fn read(log: &[u8]) -> Result<Self, Blind> {
        let lost = |what: &str| Err(Blind::Lost(what.into()));
        let Some(log) = log.strip_prefix(WATCHING) else { return Err(Blind::Outside) };
        let Ok(log) = str::from_utf8(log) else { return lost("it uses names that are not text") };
        let mut acts = Self::default();
        let mut lines = log.split_terminator('\0').peekable();
        while let Some(line) = lines.next() {
            let Some((event, what)) = line.split_at_checked(1) else { return lost("its log is damaged") };
            // What belongs to a line comes right after it.
            let mut more = |event: char| lines.next_if(|it| it.starts_with(event)).map(|it| it[1..].to_owned());
            match event {
                _ if acts.seen.add(event, what) => {}
                "m" => _ = acts.loaded.insert(what.into()),
                "d" => {
                    acts.links.extend(more('i').map(|to| (what.into(), to)));
                    acts.written.insert(what.into());
                }
                "s" => acts.starts.push(Start {
                    program: what.into(),
                    found: more('n'),
                    folder: more('t'),
                    words: std::iter::from_fn(|| more('o')).collect(),
                    given: std::iter::from_fn(|| more('g')).collect(),
                    without: std::iter::from_fn(|| more('z')).collect(),
                    plain: std::iter::from_fn(|| more('y')).collect(),
                }),
                "k" => acts.has_copied = true,
                "w" => acts.open += 1,
                "x" => return lost(&format!("it {what}")),
                _ => return lost("its log is damaged"),
            }
        }
        Ok(acts)
    }
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    const LOG: &[u8] =
        b"w1\0m/w/real\0r/p/a\0vCC\0d/o/link\0i/p\0d/o/a\0scc\0n/b/cc\0t/o\0o-c\0oa.c\0gA=1\0zB\0ya.c\0sgit\0k\0w1\0a/x\0";

    #[test]
    fn a_damaged_log_breaks_nothing() {
        read_damaged(&[LOG], |bytes| {
            let Ok(acts) = Acts::read(bytes) else { return };
            assert!(acts.starts.iter().all(|it| it.names_given().count() <= it.given.len()));
        });
    }

    #[test]
    fn everything_that_a_script_does_is_understood() {
        let acts = Acts::read(LOG).unwrap();
        assert!(
            acts.seen.files.contains("/p/a") && acts.seen.variables.contains("CC") && acts.seen.absent.contains("/x")
        );
        assert!(acts.loaded.contains("/w/real") && acts.has_copied && acts.open == 1);
        assert_eq!(acts.written, ["/o/a".into(), "/o/link".into()].into());
        assert_eq!(acts.links, [("/o/link".into(), "/p".into())]);
        let cc = Start {
            program: "cc".into(),
            found: Some("/b/cc".into()),
            folder: Some("/o".into()),
            words: vec!["-c".into(), "a.c".into()],
            given: vec!["A=1".into()],
            without: vec!["B".into()],
            plain: vec!["a.c".into()],
        };
        assert_eq!(acts.starts, [cc, Start { program: "git".into(), ..Start::default() }]);
    }

    #[test]
    fn what_we_do_not_understand_is_not_forgotten() {
        for log in [&b""[..], b"w1", b"r/a\0"] {
            assert_eq!(Acts::read(log), Err(Blind::Outside));
        }
        for (log, why) in [
            (&b"w1\0xuses the network\0"[..], "it uses the network"),
            (b"w1\0p/usr/bin/git\0", "its log is damaged"),
            (b"w1\0ooops\0", "its log is damaged"),
            (b"w1\0\0", "its log is damaged"),
            (b"w1\0r/\xff\0", "it uses names that are not text"),
        ] {
            assert_eq!(Acts::read(log), Err(Blind::Lost(why.into())));
        }
    }
}
