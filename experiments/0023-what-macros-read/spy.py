#!/usr/bin/env python3
"""spy.py TREE: puts a spy into a copy of Chispa, for this experiment and nothing else.

What the cache does stays as it is. It only writes down, in the file of `CHISPA_SPY`, one line of JSON for each crate that it
compiles and for each build script that it runs: all that it saw, also when it gives up because it cannot see everything,
and what Cargo and rustc were told. Without that variable nothing is written.

It changes nothing if one of the texts that it looks for is not there exactly once.
"""
import sys
from pathlib import Path

WITNESS = 'crates/chispa-witness/src/'
CACHE = 'crates/chispa-cache/src/'

# (FILE, what is there, what goes in its place)
CHANGES = [
    (WITNESS + 'lib.rs', 'mod processes;\nmod story;\n', 'mod processes;\npub mod spy;\nmod story;\n'),
    # The first thing that a story does, and the only place where it keeps a reason. It keeps one, and we want them all.
    (WITNESS + 'story.rs', '    fn check(&mut self, result: Result<(), Blind>) {\n',
     '''    fn check(&mut self, result: Result<(), Blind>) {
        if let Err(blind) = &result {
            crate::spy::is_blind(&blind.why);
        }
'''),
    (WITNESS + 'story.rs', '    let mut story = Story::of(log, &[], knows);\n',
     '    crate::spy::begins();\n    let mut story = Story::of(log, &[], knows);\n'),
    (WITNESS + 'story.rs', '        if let Some(blind) = self.blind {\n            return Err(blind);\n        }\n',
     '''        let mut all = self.seen.clone();
        forget_the_obvious(&mut all);
        crate::spy::saw(all);
        if let Some(blind) = self.blind {
            return Err(blind);
        }
'''),
    (CACHE + 'lib.rs', 'mod sources;\n', 'mod sources;\nmod spy;\n'),
    (CACHE + 'macros.rs', 'fn knows(program: &Closed) -> Option<Known> {\n',
     'fn knows(program: &Closed) -> Option<Known> {\n    crate::spy::starts(program);\n'),
    (CACHE + 'unit/mod.rs', '        let seen = macros.map_or_else(|| self.unseen(), |it| it.seen());\n',
     '''        crate::spy::begins();
        let is_watched = macros.is_some();
        let seen = macros.map_or_else(|| self.unseen(), |it| it.seen());
        let list = outputs.list.as_ref().and_then(|it| fs::read_to_string(self.output(it)).ok());
        let told = DepInfo::read(&list.unwrap_or_default(), self.here.environment);
        crate::spy::compiled(&crate::spy::Compiled {
            name: &self.compile.crate_name,
            environment: self.here.environment,
            is_download: self.here.roots.is_download,
            is_watched: is_watched && seen != Err(Blind::Outside),
            may_run_macros: self.may_run_macros(),
            has_worked: compiled.status.success(),
            told: told.map(|it| (it.files, it.variables)),
        });
'''),
    (CACHE + 'script/real.rs', '    let acts = Acts::read(&watcher.take_log());\n    let included = fs::read_to_string(&report).unwrap_or_default();\n',
     '''    let log = watcher.take_log();
    let acts = Acts::read(&log);
    let included = fs::read_to_string(&report).unwrap_or_default();
    let has_worked = ended.status.success();
    crate::spy::ran(&crate::spy::Ran { environment, has_worked, log: &log, stdout: &stdout, included: &included });
'''),
]

NEW = {
    WITNESS + 'spy.rs': '''//! For experiment 0023: all that a log says of the macros of a compiler, also when nobody can know everything.

use std::cell::RefCell;

use crate::Seen;

/// What the last log said.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Told {
    /// What macros looked at, as far as anybody could see.
    pub seen: Seen,
    /// Each reason why that may not be all of it.
    pub blind: Vec<String>,
}

thread_local! {
    static LAST: RefCell<Told> = RefCell::default();
}

/// Somebody reads a log.
pub(crate) fn begins() {
    LAST.take();
}

pub(crate) fn is_blind(why: &str) {
    LAST.with_borrow_mut(|it| it.blind.push(why.into()));
}

pub(crate) fn saw(seen: Seen) {
    LAST.with_borrow_mut(|it| it.seen = seen);
}

/// What the last log that this thread has read said, once.
pub fn take() -> Told {
    LAST.take()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::Event;
    use crate::log::Log;
    use crate::story;

    /// The cache stops at the first thing that it cannot follow, and the list of this experiment is about all of them.
    #[test]
    fn it_says_everything_although_nobody_can_know_everything() {
        let mut log = Log::started();
        log.add(0, Event::Asks, "BEFORE");
        log.add(0, Event::LooksUp, "example.com");
        log.add(0, Event::Loses, "does something else");
        log.add(0, Event::AsksForTheDate, "");
        log.add(0, Event::Misses, "/not/there");
        assert!(story::tell_of_compiler(&log, &|_| None).is_err());
        let told = take();
        assert_eq!(told.blind, ["looks for example.com in the network", "does something else"]);
        assert_eq!(told.seen.variables, ["BEFORE".into()].into());
        assert_eq!(told.seen.absent, ["/not/there".into()].into());
        assert!(told.seen.clock);

        // The next one starts from nothing.
        assert!(story::tell_of_compiler(&Log::started(), &|_| None).is_ok());
        assert_eq!(take(), Told::default());
    }
}
''',
    CACHE + 'spy.rs': '''//! For experiment 0023: writes down what macros and build scripts look at, and what Cargo and rustc were told of it.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

use chispa_witness::Closed;
use serde_json::{Value, json};

use crate::arguments::Reason;
use crate::inputs::Environment;

thread_local! {
    /// The programs that macros started and nobody could look into, with their words.
    static STARTED: RefCell<BTreeSet<String>> = RefCell::default();
}

/// A crate that has just been compiled.
pub(crate) struct Compiled<'a> {
    pub name: &'a str,
    pub environment: &'a Environment,
    pub is_download: bool,
    /// Whether our library was in the compiler.
    pub is_watched: bool,
    pub may_run_macros: bool,
    pub has_worked: bool,
    /// The files and the variables that rustc names.
    pub told: Result<(Vec<String>, Vec<String>), Reason>,
}

/// A build script that has just ended.
pub(crate) struct Ran<'a> {
    pub environment: &'a Environment,
    pub has_worked: bool,
    pub log: &'a [u8],
    pub stdout: &'a [u8],
    /// The headers that C compilers say that they read.
    pub included: &'a str,
}

pub(crate) fn begins() {
    STARTED.take();
    chispa_witness::spy::take();
}

/// A macro has started a program.
pub(crate) fn starts(program: &Closed) {
    let words = [program.program.as_os_str()].into_iter().chain(program.args.iter().map(|it| it.as_os_str()));
    let words = words.map(|it| it.to_string_lossy()).collect::<Vec<_>>().join(" ");
    STARTED.with_borrow_mut(|it| it.insert(words));
}

pub(crate) fn compiled(it: &Compiled) {
    let chispa_witness::spy::Told { seen, blind } = chispa_witness::spy::take();
    let started = STARTED.take();
    let mut line = about("crate", it.environment);
    let told = it.told.as_ref();
    line["crate"] = json!(it.name);
    line["is_download"] = json!(it.is_download);
    line["is_watched"] = json!(it.is_watched);
    line["may_run_macros"] = json!(it.may_run_macros);
    line["has_worked"] = json!(it.has_worked);
    line["told"] = json!({
        "files": told.map(|it| &it.0).ok(), "variables": told.map(|it| &it.1).ok(), "trouble": told.err(),
    });
    line["seen"] = json!({
        "files": names(seen.files), "folders": names(seen.folders), "dated": names(seen.dated),
        "present": names(seen.present), "links": names(seen.links), "absent": names(seen.absent),
        "variables": seen.variables, "all_variables": !seen.all_variables.is_empty(), "clock": seen.clock,
        "place": seen.place, "machine": seen.machine, "known": names(seen.known), "written": names(seen.written),
        "started": started, "blind": blind,
    });
    write(&line);
}

pub(crate) fn ran(it: &Ran) {
    let mut line = about("script", it.environment);
    line["has_worked"] = json!(it.has_worked);
    line["log"] = json!(lines_of(it.log));
    let is_for_cargo = |line: &&str| line.starts_with("cargo:");
    line["said"] =
        json!(String::from_utf8_lossy(it.stdout).lines().map(str::trim).filter(is_for_cargo).collect::<Vec<_>>());
    line["included"] = json!(it.included.lines().collect::<BTreeSet<_>>());
    write(&line);
}

/// The log of a script (`script/log.rs`), without the values of the variables that it gives to others.
fn lines_of(log: &[u8]) -> Vec<String> {
    let lines = log.split(|it| *it == 0).filter(|it| !it.is_empty()).map(|it| String::from_utf8_lossy(it).into_owned());
    lines.map(|it| if it.starts_with('g') { it.split('=').next().unwrap_or_default().into() } else { it }).collect()
}

/// Whose line it is.
fn about(kind: &str, environment: &Environment) -> Value {
    let variable = |name: &str| environment.get(name);
    json!({
        "kind": kind, "package": variable("CARGO_PKG_NAME"), "version": variable("CARGO_PKG_VERSION"),
        "folder": variable("CARGO_MANIFEST_DIR"), "out": variable("OUT_DIR"),
        "here": std::env::current_dir().ok().map(|it| it.to_string_lossy().into_owned()),
    })
}

fn names(paths: impl IntoIterator<Item = PathBuf>) -> Vec<String> {
    paths.into_iter().map(|it| it.to_string_lossy().into_owned()).collect()
}

/// Many processes do it at once, and the system keeps each line whole.
fn write(line: &Value) {
    let Some(file) = std::env::var_os("CHISPA_SPY") else { return };
    let written = File::options().append(true).create(true).open(&file);
    let written = written.and_then(|mut it| it.write_all(format!("{line}\\n").as_bytes()));
    if let Err(error) = written {
        eprintln!("the spy cannot write in {}: {error}", file.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_values_of_variables_stay_out() {
        let log = b"w1\\0vCC\\0scc\\0n/usr/bin/cc\\0o-c\\0gTOKEN=secret\\0xasks for the time\\0";
        assert_eq!(lines_of(log), ["w1", "vCC", "scc", "n/usr/bin/cc", "o-c", "gTOKEN", "xasks for the time"]);
    }
}
''',
}


def main():
    tree = Path(sys.argv[1])
    texts = {}
    for name, old, new in CHANGES:
        text = texts.get(name) or (tree / name).read_text()
        if text.count(old) != 1:
            sys.exit(f'{name} is not as this script expects it, so nothing has changed. It looks for:\n{old}')
        texts[name] = text.replace(old, new)
    for name in NEW:
        if (tree / name).exists():
            sys.exit(f'{name} is there already, so nothing has changed')
    for name, text in {**texts, **NEW}.items():
        (tree / name).write_text(text)


if __name__ == '__main__':
    main()
