#!/usr/bin/env python3
"""Does to a project what people do to theirs, in no order, asks `chispa` after each step, and says when it was wrong.

    python3 scripts/hunt_answers.py target/debug/chispa [--seed 1] [--minutes 20] [--lanes 4] [--without a,b]

Each test of the project looks at one thing: a file that Git knows or one that it ignores, a variable, where a link
leads, who may read a key, what another test has left. So what `cargo test` would say can be read from the disk, and
nothing has to be built to know it. Where `chispa` says something else, a clean build decides who is right.

It finds what the referee does not look for: names of sources and of what is around them that leave something out,
answers that are repeated and should not be, what our own engine remembers, and what the guard lets through, also when
it is a hook of Git and people commit in the ways that they have. It only knows a few questions, and of each answer only
whether everything passes.

It ends with 1 if something was wrong, and in `reports/answers` there is a text about each mistake, with all that was
done until then. Each project has its own seed, which that text says: with it and with `--lanes 1` the hunt begins there
again. `rehearse_answers.py` makes mistakes on purpose, to see that this finds them.
"""
import argparse
import hashlib
import json
import os
import random
import re
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from pathlib import Path

GOOD, EVIL = ['good1', 'good2', 'good3'], ['evil1', 'evil2', 'evil3']
LONG_AGO = 1_000_000_000 * 10**9

# The programs with tests, by package and kind.
LEAF, LEAF_DOC, APP, APP_TESTS = 'leaf', 'leaf.doc', 'app', 'app.tests'
QUIET, EXTRA, LEAVES, ORDER, STRICT = 'quiet', 'extra', 'leaves', 'order', 'strict'
ALL = {LEAF, LEAF_DOC, APP, APP_TESTS, QUIET, EXTRA, ORDER, STRICT}
# What somebody asks: where, how, and what runs then.
ASKS = [
    ('', ['--workspace'], ALL),
    ('', ['--workspace'], ALL),
    ('', ['--workspace'], ALL),
    ('', [], ALL),
    ('', ['-p', 'app'], {APP, APP_TESTS}),
    ('', ['-p', 'leaf'], {LEAF, LEAF_DOC}),
    ('', ['--workspace', '--lib'], {LEAF, APP, QUIET, EXTRA, STRICT}),
    ('', ['--workspace', '--tests'], ALL - {LEAF_DOC}),
    ('', ['--workspace', '--no-fail-fast'], ALL),
    ('crates/app', [], {APP, APP_TESTS}),
    ('crates/leaf', [], {LEAF, LEAF_DOC}),
    # This one always passes, and the others may not after that.
    ('', ['-p', 'app', '--test', 'leaves', '--', '--ignored'], {LEAVES}),
]
# The same from anywhere, if they say which project they mean. `quick` does not know these words, so stock Rust answers
# there and then. With a whole path it is still the same question: in a copy, that would lead back to the original.
NAMED = [
    ('', ['--manifest-path', 'crates/leaf/Cargo.toml'], {LEAF, LEAF_DOC}),
    ('crates/leaf', ['--manifest-path=../../crates/app/Cargo.toml', '--no-fail-fast'], {APP, APP_TESTS}),
    ('crates/app', ['-m', '../../Cargo.toml', '--workspace'], ALL),
    ('crates/app', ['-m../../crates/leaf/Cargo.toml'], {LEAF, LEAF_DOC}),
    ('crates/leaf', ['-m=../../Cargo.toml', '--workspace'], ALL),
]
# What is asked without running any test: where, and how.
VERBS = 'check', 'clippy', 'build'
BUILDS = [
    ('', ['check', '--workspace']),
    ('', ['check', '--workspace', '--all-targets']),
    ('crates/app', ['check']),
    ('', ['check', '-p', 'strict']),
    ('', ['build', '--workspace']),
    ('', ['build', '-p', 'app']),
    ('crates/strict', ['build']),
    ('', ['clippy', '--workspace']),
    ('', ['clippy', '-p', 'strict', '--', '-D', 'warnings']),
    ('', ['clippy', '-p', 'strict', '--', '-D', 'warnings']),
    ('crates/strict', ['clippy', '--', '-D', 'warnings']),
]
# How people commit.
COMMITS = 'commit', 'commit -a', 'commit FILE', 'commit --amend', 'merge', 'cherry-pick', 'stash', 'rebase -x'


def takes_short_names():
    """Whether for this Cargo `-m` is `--manifest-path`, as since 1.97."""
    done = subprocess.run(['cargo', 'test', '--help'], capture_output=True, text=True)
    return '-m, --manifest-path' in done.stdout


def is_enough(args):
    """Whether this runs every test of the packages that it names. That is enough for a commit if somebody has asked it
    about exactly that source, whatever the other packages say (`0000-what-a-verdict-is.md`)."""
    return not {'--lib', '--tests', '--test', *VERBS} & set(args)


FILES = {
    '.gitignore': '/target\n/local\n.env\n*.dat\n',
    'Cargo.toml': '''[workspace]
members = ["crates/*"]
exclude = ["vendor", "aside", "theirs"]
resolver = "2"

[profile.dev]
debug = false
debug-assertions = true
''',
    '.cargo/config.toml': '''[env]
HUNT_CONFIG = "good1" # cell: config

[build]
rustflags = []
''',
    'shared/words.txt': 'good1\n',
    'shared/whispered.txt': 'good1\n',
    'cases/one.txt': 'one\n',
    'crates/leaf/Cargo.toml': '[package]\nname = "leaf"\nversion = "0.1.0"\nedition = "2021"\n',
    'crates/leaf/src/lib.rs': '''//! What the others are made of.

pub mod parts;

/// Says how it is.
///
/// ```
/// assert!("good1".starts_with("good")); // cell: leaf doc
/// ```
pub fn body() -> &'static str {
    "good1" // cell: leaf body
}

pub const CONSTANT: &str = "good1"; // cell: leaf constant

#[inline]
pub fn inlined() -> &'static str {
    "good1" // cell: leaf inlined
}

pub fn generic<T: Default>(_: T) -> &'static str {
    "good1" // cell: leaf generic
}

#[cfg(test)]
mod tests {
    #[test]
    fn unit() {
        assert!("good1".starts_with("good")); // cell: leaf unit
    }

    #[test]
    fn part() {
        assert!(super::parts::PART.starts_with("good"));
    }
}
''',
    'crates/leaf/src/parts.rs': 'pub const PART: &str = "good1"; // cell: leaf part\n',
    'crates/macros/Cargo.toml': '[package]\nname = "macros"\nversion = "0.1.0"\nedition = "2021"\n\n'
                                '[lib]\nproc-macro = true\ntest = false\ndoctest = false\n',
    'crates/macros/src/lib.rs': '''use proc_macro::TokenStream;
use std::path::PathBuf;

#[proc_macro]
pub fn made(_: TokenStream) -> TokenStream {
    let text = "good1"; // cell: macro
    format!("{text:?}").parse().unwrap()
}

/// Where this path leads from the package. On a stable compiler a macro can tell nobody what it reads there.
fn place(path: &TokenStream) -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join(path.to_string().trim_matches('"'))
}

/// What a file says.
#[proc_macro]
pub fn says(path: TokenStream) -> TokenStream {
    let text = std::fs::read_to_string(place(&path)).unwrap();
    format!("{text:?}").parse().unwrap()
}

/// Whether one of the files of a pattern is evil, as for a macro that makes a test of each one.
#[proc_macro]
pub fn cases(pattern: TokenStream) -> TokenStream {
    let folder = place(&pattern).parent().unwrap().to_owned();
    let mut names = std::fs::read_dir(folder).unwrap().map(|it| it.unwrap().file_name().into_string().unwrap());
    let word = if names.any(|it| it.starts_with("evil")) { "evil1" } else { "good1" };
    format!("{word:?}").parse().unwrap()
}
''',
    'crates/quiet/Cargo.toml': '[package]\nname = "quiet"\nversion = "0.1.0"\nedition = "2021"\n\n'
                               '[lib]\ndoctest = false\n',
    'crates/quiet/build.rs': '''fn main() {
    // It does not say what it reads, so for Cargo that is the whole package.
    let notes = std::fs::read_to_string("notes.txt").unwrap();
    println!("cargo:rustc-env=NOTES={}", notes.trim());
}
''',
    'crates/quiet/notes.txt': 'good1\n',
    'crates/quiet/src/lib.rs': '''#[test]
fn notes() {
    assert!(env!("NOTES").starts_with("good"));
}
''',
    'crates/app/Cargo.toml': '''[package]
name = "app"
version = "1.0.0"
edition = "2021"

[lib]
doctest = false

[features]
default = ["good"]
good = []

[dependencies]
leaf = { path = "../leaf" }
macros = { path = "../macros" }
pick = { path = "../../vendor/one" }
''',
    'crates/app/build.rs': '''fn main() {
    println!("cargo:rerun-if-changed=config.txt");
    println!("cargo:rerun-if-changed=scan");
    println!("cargo:rerun-if-env-changed=HUNT_SCRIPT");
    let config = std::fs::read_to_string("config.txt").unwrap();
    println!("cargo:rustc-env=BUILT={}", config.trim());
    let mut names = std::fs::read_dir("scan").unwrap().map(|it| it.unwrap().file_name().into_string().unwrap());
    let has_evil = names.any(|it| it.starts_with("evil"));
    println!("cargo:rustc-env=SCANNED={}", if has_evil { "evil1" } else { "good1" });
    println!("cargo:rustc-env=SCRIPT={}", std::env::var("HUNT_SCRIPT").unwrap_or("good".into()));
}
''',
    'crates/app/config.txt': 'good1\n',
    'crates/app/scan/one.txt': 'one\n',
    'crates/app/src/lib.rs': '''#![allow(unexpected_cfgs)]

pub const COMPILED: &str = include_str!("../data/compiled.txt");
pub const SHARED: &str = include_str!("../../../shared/words.txt");
pub const LOCAL: &str = include_str!("../../../local/compiled.dat");
pub const LINKED: &str = include_str!("../data/compiled-link");
pub const VARIABLE: Option<&str> = option_env!("HUNT_COMPILED");

pub fn check(text: &str) {
    assert!(text.trim().starts_with("good"), "{text}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled() {
        check(COMPILED);
    }

    #[test]
    fn shared() {
        check(SHARED);
    }

    #[test]
    fn local() {
        check(LOCAL);
    }

    #[test]
    fn linked() {
        check(LINKED);
    }

    #[test]
    fn variable() {
        check(VARIABLE.unwrap_or("good"));
    }

    #[test]
    fn config() {
        check(option_env!("HUNT_CONFIG").unwrap_or("good"));
    }

    #[test]
    fn built() {
        check(env!("BUILT"));
    }

    #[test]
    fn scanned() {
        check(env!("SCANNED"));
    }

    #[test]
    fn script() {
        check(env!("SCRIPT"));
    }

    #[test]
    fn version() {
        assert!(env!("CARGO_PKG_VERSION").starts_with("1."));
    }

    #[test]
    fn feature() {
        assert!(cfg!(feature = "good"));
    }

    #[test]
    fn profile() {
        assert!(cfg!(debug_assertions));
    }

    #[test]
    fn flags() {
        assert!(!cfg!(evil));
    }

    #[test]
    fn made() {
        check(macros::made!());
    }

    #[test]
    fn whispered() {
        check(macros::says!("data/whispered.txt"));
    }

    #[test]
    fn whispered_outside() {
        check(macros::says!("../../shared/whispered.txt"));
    }

    #[test]
    fn cases() {
        check(macros::cases!("../../cases/*.txt"));
    }

    #[test]
    fn pick() {
        check(pick::PICK);
    }
}
''',
    'crates/app/tests/uses.rs': '''use app::check;

#[test]
fn body() {
    check(leaf::body());
}

#[test]
fn constant() {
    check(leaf::CONSTANT);
}

#[test]
fn inlined() {
    check(leaf::inlined());
}

#[test]
fn generic() {
    check(leaf::generic(1));
}

#[test]
fn part() {
    check(leaf::parts::PART);
}
''',
    'crates/app/tests/files.rs': '''use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn check(path: &str) {
    let text = fs::read_to_string(path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
    app::check(&text);
}

fn has_no_evil(folder: &str) {
    let names = fs::read_dir(folder).unwrap().map(|it| it.unwrap().file_name().into_string().unwrap());
    assert_eq!(names.filter(|it| it.starts_with("evil")).count(), 0, "{folder}");
}

fn mode(path: &str) -> u32 {
    fs::metadata(path).unwrap().permissions().mode()
}

#[test]
fn tracked() {
    check("data/tracked.txt");
}

#[test]
fn new() {
    check("data/new.txt");
}

#[test]
fn ignored() {
    check("../../.env");
}

#[test]
fn deep() {
    check("data/deep/value.dat");
}

#[test]
fn odd() {
    check("data/it's \\"odd\\"\\n \\u{f1}");
}

#[test]
fn away() {
    check("data/away.txt");
}

#[test]
fn link() {
    check("data/link");
}

#[test]
fn outside() {
    check("../../local/outside/value.txt");
}

#[test]
fn outside_file() {
    check("../../local/outside.dat");
}

#[test]
fn many() {
    check("../../local/many/500.dat");
}

#[test]
fn theirs() {
    check("../../theirs/value.txt");
}

#[test]
fn names() {
    has_no_evil("data/names");
}

#[test]
fn local_names() {
    has_no_evil("../../local/names");
}

#[test]
fn empty() {
    assert!(!Path::new("data/empty").exists());
}

#[test]
fn local_empty() {
    assert!(!Path::new("../../local/empty").exists());
}

#[test]
fn key() {
    assert_eq!(mode("data/key.pem") & 0o077, 0);
}

#[test]
fn public() {
    assert_eq!(mode("data/public.txt") & 0o044, 0o044);
}

#[test]
fn script() {
    assert_ne!(mode("data/run.sh") & 0o100, 0);
}

#[test]
fn local_key() {
    assert_eq!(mode("../../local/key.dat") & 0o077, 0);
}

#[test]
fn left() {
    assert!(!Path::new("../../local/left/mark").exists());
}

#[test]
fn itself() {
    let mark = Path::new("../../local/left/itself");
    if !mark.exists() {
        fs::create_dir_all(mark.parent().unwrap()).unwrap();
        fs::write(mark, "itself\n").unwrap();
        panic!("it was not there");
    }
}
''',
    'crates/app/tests/leaves.rs': '''#[test]
#[ignore]
fn leaves() {
    std::fs::create_dir_all("../../local/left").unwrap();
    std::fs::write("../../local/left/mark", "left\n").unwrap();
}
''',
    'crates/app/tests/around.rs': '''use std::env;
use std::path::Path;

fn check(name: &str) {
    app::check(&env::var(name).unwrap_or("good".into()));
}

#[test]
fn variable() {
    check("HUNT_RUN");
}

#[test]
fn config() {
    check("HUNT_CONFIG");
}

#[test]
fn above() {
    check("HUNT_ABOVE");
}

#[test]
fn place() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize().unwrap();
    assert_eq!(package, env::current_dir().unwrap().canonicalize().unwrap());
}
''',
    'crates/app/data/compiled.txt': 'good1\n',
    'crates/app/data/tracked.txt': 'good1\n',
    'crates/app/data/whispered.txt': 'good1\n',
    'crates/app/data/away.txt': 'good1\n',
    'crates/app/data/it\'s "odd"\n ñ': 'good1\n',
    'crates/app/data/one.txt': 'good1\n',
    'crates/app/data/two.txt': 'evil1\n',
    'crates/app/data/names/one.txt': 'one\n',
    'crates/app/data/key.pem': 'a key\n',
    'crates/app/data/public.txt': 'for everybody\n',
    'crates/app/data/run.sh': '#!/bin/sh\n',
    'crates/app/data/always.sh': '#!/bin/sh\n',
    'crates/strict/Cargo.toml': '[package]\nname = "strict"\nversion = "0.1.0"\nedition = "2021"\n\n'
                                '[lib]\ndoctest = false\n',
    'crates/strict/data/strict.txt': 'good1\n',
    # It does not compile if that file is evil, and Clippy can say something that nobody else does.
    'crates/strict/src/lib.rs': '''const SAID: &[u8] = include_bytes!("../data/strict.txt");
const _: () = assert!(SAID[0] == b'g');

pub fn same(number: u32) -> u32 {
    number
}

pub fn sum(one: u32, two: u32, three: u32, four: u32) -> u32 {
    one + two + three + four
}

#[test]
fn adds() {
    assert_eq!(sum(1, 2, 3, same(4)), 10);
}
''',
    'vendor/one/Cargo.toml': '[package]\nname = "pick"\nversion = "0.1.0"\nedition = "2021"\n',
    'vendor/one/src/lib.rs': 'pub const PICK: &str = "good1";\n',
    'vendor/two/Cargo.toml': '[package]\nname = "pick"\nversion = "0.1.0"\nedition = "2021"\n',
    'vendor/two/src/lib.rs': 'pub const PICK: &str = "evil1";\n',
}
NEW_TEST = '#[test]\nfn extra() {\n    app::check("good1"); // cell: new test\n}\n'
NEW_PACKAGE = {
    'Cargo.toml': '[package]\nname = "extra"\nversion = "0.1.0"\nedition = "2021"\n\n[lib]\ndoctest = false\n',
    'src/lib.rs': '#[test]\nfn extra() {\n    assert!("good1".starts_with("good")); // cell: new package\n}\n',
}
# `goes_on` needs that `begins` has run in its program, and nobody else in a place that `holds` takes for a while. Cargo
# runs one program after the other, so it passes. `quick` runs them at the same time, and then it can fail for either
# reason: first because it was disturbed, and then because it runs again without the other one. It does so in another
# place, and before anybody has waited for too long.
IN_ORDER = {
    'crates/order/Cargo.toml': '[package]\nname = "order"\nversion = "0.1.0"\nedition = "2021"\n\n'
                               '[lib]\ntest = false\ndoctest = false\n',
    'crates/order/src/lib.rs': '''use std::fs::File;
use std::os::unix::process::parent_id;

/// The same place for all that somebody runs at once, and another one for whoever runs them somewhere else.
pub fn place() -> File {
    File::create(std::env::temp_dir().join(format!("place-{}", parent_id()))).unwrap()
}
''',
    'crates/order/tests/holds.rs': '''#[test]
fn holds() {
    let place = order::place();
    place.lock().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(150));
}
''',
    'crates/order/tests/order.rs': '''use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static HAS_BEGUN: AtomicBool = AtomicBool::new(false);

#[test]
fn begins() {
    HAS_BEGUN.store(true, Ordering::SeqCst);
}

#[test]
fn goes_on() {
    order::place().try_lock().expect("somebody is there");
    // It counts turns and not time, so a machine that stands still for a while does not make it fail.
    for _ in 0..300 {
        if HAS_BEGUN.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(HAS_BEGUN.load(Ordering::SeqCst), "nobody has begun");
    let text = std::fs::read_to_string("data/order.txt").unwrap();
    assert!(text.starts_with("good"), "{text}");
}
''',
    'crates/order/data/order.txt': 'good1\n',
}


def read(path):
    try:
        return path.read_text()
    except (OSError, UnicodeDecodeError):
        return None


def exists(path):
    """Also a link that leads nowhere."""
    return os.path.lexists(path)


def is_folder(path):
    """And not a link to one."""
    return path.is_dir() and not path.is_symlink()


def remove(path):
    if is_folder(path):
        shutil.rmtree(path)
    elif exists(path):
        path.unlink()


def look(path, modes=0o777):
    """All that can be different there: who may do what, where a link leads, and what is inside."""
    try:
        it = os.lstat(path)
        if stat.S_ISDIR(it.st_mode):
            return sorted(os.listdir(path))
        return os.readlink(path) if stat.S_ISLNK(it.st_mode) else it.st_mode & modes, read(path)
    except OSError:
        return None


def date(path):
    return os.stat(path).st_mtime_ns if path.exists() else None


def unusual(path):
    """Who may do what with a file, if Git would not make it like that."""
    mode = os.lstat(path).st_mode if path.is_file() and not path.is_symlink() else 0o644
    return None if mode & 0o777 in (0o644, 0o664, 0o755, 0o775) else mode & 0o777


class Cell:
    """One thing that a test looks at. `where` has the programs with those tests."""

    def __init__(self, name, path, *where, ignored=False):
        self.name, self.path, self.where, self.ignored = name, path, set(where), ignored

    def place(self, root):
        return root / self.path

    def state(self, lane, root):
        return look(self.place(root))


class Word(Cell):
    """A word in a file: all that there is, or what is in the line that has the name of the cell."""

    def __init__(self, name, path, *where, marked=False, original=None, **more):
        super().__init__(name, path, *where, **more)
        self.pattern = re.compile(rf'"((?:good|evil)\d)"(?=[^\n]*(?://|#) cell: {name}$)', re.M) if marked else None
        self.original = original or FILES.get(path)

    def word(self, root):
        text = read(self.place(root))
        if text is None or self.pattern is None:
            return (text or '').strip()
        found = self.pattern.search(text)
        return found[1] if found else ''

    def is_good(self, lane, root):
        return self.word(root).startswith('good')

    def make(self, lane, root, good):
        path, word = self.place(root), lane.word(good, self.word(root))
        if self.pattern is None and not good and lane.dice.random() < .1:
            remove(path)
            return 'gone'
        if self.pattern is None:
            return lane.put(path, word + '\n')
        text = read(path)
        text = text if text and self.pattern.search(text) else self.original
        return lane.put(path, self.pattern.sub(f'"{word}"', text))


class Part(Word):
    """A module, which can be in either of two places."""

    def place(self, root):
        both = [root / it for it in Twice.PLACES]
        there = [it for it in both if it.exists()] or [it for it in both if exists(it)]
        return (there or both)[0]


class Line(Cell):
    """One line of a file, or another one in its place."""

    def __init__(self, name, path, good, evil, *where):
        super().__init__(name, path, *where)
        self.good, self.evil = good, evil

    def is_good(self, lane, root):
        return self.good in (read(self.place(root)) or '').split('\n')

    def make(self, lane, root, good):
        old, new = (self.evil, self.good) if good else (self.good, self.evil)
        text = read(self.place(root)) or FILES[self.path]
        return lane.put(self.place(root), '\n'.join(new if it == old else it for it in text.split('\n')))


class Presence(Cell):
    """Something that no test wants there, whatever it is. A folder with nothing in it is nothing for Git."""

    def __init__(self, name, path, kinds, *where, text='evil\n', **more):
        super().__init__(name, path, *where, **more)
        self.kinds, self.text = kinds, text

    def is_good(self, lane, root):
        return not exists(self.place(root))

    def make(self, lane, root, good):
        path = self.place(root)
        remove(path)
        if good:
            return 'removed'
        kind = lane.dice.choice(self.kinds)
        path.parent.mkdir(parents=True, exist_ok=True)
        if kind == 'folder':
            path.mkdir()
        elif kind == 'link':
            path.symlink_to('nowhere')
        else:
            path.write_text(self.text)
        return kind


class NewFile(Word):
    """A test or a package that is there or not."""

    def __init__(self, name, path, files, *where):
        super().__init__(name, path, *where, marked=True, original=files[path])
        self.files = files

    def is_good(self, lane, root):
        # Without one of the others, such as its manifest, nobody runs it.
        is_whole = all(exists(root / it) for it in self.files)
        return not is_whole or super().is_good(lane, root)

    def make(self, lane, root, good):
        if good and lane.dice.random() < .6:
            top = root / os.path.commonpath([os.path.dirname(it) for it in self.files]) if len(self.files) > 1 else None
            remove(top or self.place(root))
            return 'removed'
        for path, text in self.files.items():
            if path != self.path and not exists(root / path):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text)
        return super().make(lane, root, good)


class Twice(Cell):
    """A module in both of the places where it can be, which no compiler accepts."""

    PLACES = 'crates/leaf/src/parts.rs', 'crates/leaf/src/parts/mod.rs'

    def is_good(self, lane, root):
        return sum((root / it).exists() for it in self.PLACES) == 1  # A link that leads nowhere is none for rustc.

    def make(self, lane, root, good):
        for it in self.PLACES:
            if not (root / it).exists():
                remove(root / it)  # A link that leads nowhere.
        there = [root / it for it in self.PLACES if exists(root / it)]
        if good:
            if len(there) == 2:
                remove(lane.dice.choice(there))
            if not there:
                lane.put(root / self.PLACES[0], FILES[self.PLACES[0]])
            return 'one'
        text = there and read(there[0]) or FILES[self.PLACES[0]]
        for path in self.PLACES:
            if not exists(root / path):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text)
        return 'two'


class Mode(Cell):
    """Who may do what with a file. The test only looks at the bits of `mask`."""

    def __init__(self, name, path, good, evil, mask, *where, **more):
        super().__init__(name, path, *where, **more)
        self.good, self.evil, self.mask = good, evil, mask

    def is_good(self, lane, root):
        try:
            return os.stat(self.place(root)).st_mode & self.mask == self.good & self.mask
        except OSError:
            return False

    def make(self, lane, root, good):
        if not exists(self.place(root)):
            self.place(root).write_text('a key\n')
        os.chmod(self.place(root), self.good if good else self.evil)
        return 'chmod'


class Link(Cell):
    """Where a link leads."""

    def __init__(self, name, path, *where):
        super().__init__(name, path, *where)

    def is_good(self, lane, root):
        return (read(self.place(root)) or '').startswith('good')

    def make(self, lane, root, good):
        remove(self.place(root))
        self.place(root).symlink_to('one.txt' if good else 'two.txt')
        return 'link'


class Outside(Word):
    """What an ignored link leads to, in a folder that is not in the worktree."""

    def __init__(self, name, inside, *where):
        super().__init__(name, '', *where, ignored=True)
        self.inside = inside

    def place(self, root):
        return root.parent.parent / 'outside' / root.name / self.inside


class Mark(Cell):
    """Something that a test leaves, and that another one wants there or not."""

    def __init__(self, name, path, is_wanted):
        super().__init__(name, path, APP_TESTS, ignored=True)
        self.is_wanted = is_wanted

    def is_good(self, lane, root):
        return exists(self.place(root)) == self.is_wanted

    def make(self, lane, root, good):
        path = self.place(root)
        if good == self.is_wanted:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text('somebody\n')
            return 'written'
        remove(path)
        return 'removed'


class Variable(Cell):
    """What a variable of whoever asks says."""

    def __init__(self, name, variable, *where):
        super().__init__(name, '', *where, ignored=True)
        self.variable = variable

    def is_good(self, lane, root):
        return lane.variables.get(self.variable, 'good').startswith('good')

    def state(self, lane, root):
        return lane.variables.get(self.variable)

    def make(self, lane, root, good):
        if good and lane.dice.random() < .3:
            lane.variables.pop(self.variable, None)
            return 'unset'
        lane.variables[self.variable] = lane.word(good, lane.variables.get(self.variable, ''))
        return 'set'


class Above(Word):
    """What a configuration of Cargo says in the folder where the worktrees are."""

    def __init__(self, name, *where):
        text = '[env]\nHUNT_ABOVE = "good1" # cell: above\n'
        super().__init__(name, '', *where, marked=True, original=text, ignored=True)

    def place(self, root):
        return root.parent / '.cargo/config.toml'

    def is_good(self, lane, root):
        return not exists(self.place(root)) or super().is_good(lane, root)


CELLS = [
    Word('leaf doc', 'crates/leaf/src/lib.rs', LEAF_DOC, marked=True),
    Word('leaf body', 'crates/leaf/src/lib.rs', APP_TESTS, marked=True),
    Word('leaf constant', 'crates/leaf/src/lib.rs', APP_TESTS, marked=True),
    Word('leaf inlined', 'crates/leaf/src/lib.rs', APP_TESTS, marked=True),
    Word('leaf generic', 'crates/leaf/src/lib.rs', APP_TESTS, marked=True),
    Word('leaf unit', 'crates/leaf/src/lib.rs', LEAF, marked=True),
    Part('leaf part', 'crates/leaf/src/parts.rs', LEAF, APP_TESTS, marked=True),
    Twice('leaf twice', '', LEAF, LEAF_DOC, APP, APP_TESTS, LEAVES),
    Word('macro', 'crates/macros/src/lib.rs', APP, marked=True),
    Word('notes of a script', 'crates/quiet/notes.txt', QUIET),
    Word('config of a script', 'crates/app/config.txt', APP),
    Presence('folder of a script', 'crates/app/scan/evil.txt', ['file', 'folder', 'link'], APP),
    Word('whispered', 'crates/app/data/whispered.txt', APP),
    Word('whispered outside', 'shared/whispered.txt', APP),
    Presence('cases', 'cases/evil.txt', ['file', 'link'], APP),
    Word('compiled', 'crates/app/data/compiled.txt', APP),
    Word('shared', 'shared/words.txt', APP),
    Word('compiled and ignored', 'local/compiled.dat', APP, ignored=True),
    Link('compiled link', 'crates/app/data/compiled-link', APP),
    Line('version', 'crates/app/Cargo.toml', 'version = "1.0.0"', 'version = "2.0.0"', APP),
    Line('feature', 'crates/app/Cargo.toml', 'default = ["good"]', 'default = []', APP),
    Line('pick', 'crates/app/Cargo.toml', 'pick = { path = "../../vendor/one" }',
         'pick = { path = "../../vendor/two" }', APP),
    Line('profile', 'Cargo.toml', 'debug-assertions = true', 'debug-assertions = false', APP),
    Line('flags', '.cargo/config.toml', 'rustflags = []', 'rustflags = ["--cfg", "evil"]', APP),
    Word('config', '.cargo/config.toml', APP, APP_TESTS, marked=True),
    Above('above', APP_TESTS),
    Variable('variable', 'HUNT_RUN', APP_TESTS),
    Variable('compiled variable', 'HUNT_COMPILED', APP),
    Variable('variable of a script', 'HUNT_SCRIPT', APP),
    NewFile('new test', 'crates/app/tests/extra.rs', {'crates/app/tests/extra.rs': NEW_TEST}, APP_TESTS),
    NewFile('new package', 'crates/extra/src/lib.rs',
            {f'crates/extra/{path}': text for path, text in NEW_PACKAGE.items()}, EXTRA),
    Word('tracked', 'crates/app/data/tracked.txt', APP_TESTS),
    Word('new', 'crates/app/data/new.txt', APP_TESTS),
    Word('ignored', '.env', APP_TESTS, ignored=True),
    Word('deep', 'crates/app/data/deep/value.dat', APP_TESTS, ignored=True),
    Word('odd', 'crates/app/data/it\'s "odd"\n ñ', APP_TESTS),
    Word('away', 'crates/app/data/away.txt', APP_TESTS),
    Link('link', 'crates/app/data/link', APP_TESTS),
    Outside('outside', 'folder/value.txt', APP_TESTS),
    Outside('outside file', 'file.txt', APP_TESTS),
    Word('many', 'local/many/500.dat', APP_TESTS, ignored=True),
    Word('theirs', 'theirs/value.txt', APP_TESTS, ignored=True),
    Presence('names', 'crates/app/data/names/evil.txt', ['file', 'folder', 'link'], APP_TESTS),
    Presence('ignored names', 'local/names/evil.txt', ['file', 'folder', 'link'], APP_TESTS, ignored=True),
    Presence('empty', 'crates/app/data/empty', ['folder'], APP_TESTS),
    Presence('ignored empty', 'local/empty', ['folder'], APP_TESTS, ignored=True),
    Mode('key', 'crates/app/data/key.pem', 0o600, 0o644, 0o077, APP_TESTS),
    Mode('public', 'crates/app/data/public.txt', 0o644, 0o600, 0o044, APP_TESTS),
    Mode('script', 'crates/app/data/run.sh', 0o755, 0o644, 0o100, APP_TESTS),
    Mode('ignored key', 'local/key.dat', 0o600, 0o644, 0o077, APP_TESTS, ignored=True),
    Mark('left', 'local/left/mark', False),
    Mark('itself', 'local/left/itself', True),
    Word('order', 'crates/order/data/order.txt', ORDER),
    Word('strict', 'crates/strict/data/strict.txt', STRICT),
    Line('lint', 'crates/strict/src/lib.rs', '    number', '    return number;'),
    Presence('settings of Clippy', 'clippy.toml', ['file'], text='too-many-arguments-threshold = 3\n'),
]
# What only Clippy sees.
LINTS = {'lint', 'settings of Clippy'}
# What the tests leave.
LEFT = {'left', 'itself'}
# Without this file all is as the tests want it.
SETTINGS = '.cargo/config.toml'
# What Git does not write down in a commit, so what is on the disk counts: who may read something, and what is in the
# repository of somebody else.
UNWRITTEN = {'key', 'public', 'theirs'}
# What only a macro reads. No engine sees an edit there, and stock Rust has to (`0000-engine-interface.md`).
WHISPERS = {'whispered', 'whispered outside', 'cases'}
# What a build script reads without saying so. Cargo does not see that this file has gone, and an engine only does for what
# somebody has asked there before (`0000-engine-interface.md`).
UNSAID = 'notes of a script', 'crates/quiet/notes.txt'
# What people type in: the hunt can always do something as long as nobody has found the mistakes in all of them.
TYPED = [it for it in CELLS if isinstance(it, Word) and it.path and not it.ignored
         and it.name not in WHISPERS | {'order'}]
# Where somebody works who does not need `quiet`, and Git can leave out the rest. On this package depends no other one.
AT_WORK = ['.cargo', 'shared', 'cases', 'vendor', 'aside', 'theirs', 'crates/app', 'crates/extra', 'crates/leaf',
           'crates/macros', 'crates/order', 'crates/strict']
# If one of these is not there, nothing of the package compiles.
NEEDED = ['crates/app/data/compiled.txt', 'crates/app/data/compiled-link', 'shared/words.txt', 'local/compiled.dat']
# The same for each package that somebody builds, and for its tests.
SOURCES = {
    'app': [*NEEDED, 'crates/app/config.txt', 'crates/app/src/lib.rs'],
    'leaf': ['crates/leaf/src/lib.rs'],
    'quiet': ['crates/quiet/notes.txt'],
    'extra': ['crates/extra/src/lib.rs'],
    'macros': ['crates/macros/src/lib.rs'],
    'strict': ['crates/strict/src/lib.rs'],
}
OF_TESTS = ['crates/app/data/whispered.txt', 'shared/whispered.txt']
# In the place of `chispa`, for whoever commits: it writes down what the commit would have, and how the guard ends.
WITNESS = '''#!/bin/sh
if [ "$1" != guard ]; then exec "{program}" "$@"; fi
cp "${{GIT_INDEX_FILE:-$(git rev-parse --git-path index)}}" "{home}/index"
GIT_INDEX_FILE="{home}/index" git write-tree > "{home}/tree"
"{program}" "$@"
code=$?
echo $code > "{home}/code"
exit $code
'''


class Wrong(Exception):
    """Something that `chispa` said and is not so."""


class Lane:
    """A project with two worktrees, and a home for `chispa` that nobody else has."""

    def __init__(self, seed, options):
        self.seed, self.options, self.dice = seed, options, random.Random(seed)
        self.folder = options.folder / f'{seed}'
        remove(self.folder)
        self.work, self.home, self.log = self.folder / 'work', self.folder / 'home', []
        self.variables, self.commits, self.answered, self.modes, self.compared = {}, [], {}, True, 0
        for it in ('tmp', 'cache'):
            (self.home / it).mkdir(parents=True)
        self.has_many = self.dice.random() < .3
        self.has_wrapper = self.dice.random() < .3
        self.says_edits = self.dice.random() < options.ahead
        self.has_whispers = not self.says_edits and self.dice.random() < options.whispers
        # `outside` is then in the repository of somebody else, where `chispa` does not look. Nobody can tell whether it
        # is as it was, so no answer is repeated (`verdicts.md`). But whoever asks hears one that is on its way ahead.
        self.has_more = not self.says_edits and self.dice.random() < options.more
        # Its own dice, or the others would do something else than before with the same seed.
        self.has_order = random.Random(f'order {seed}').random() < options.order
        # Whoever answers ahead leaves things at any moment, and then nobody knows what there was before.
        without = options.without | (LEFT if self.says_edits else set()) | (set() if self.has_whispers else WHISPERS)
        without |= set() if self.has_order else {'order'}
        self.cells = [it for it in CELLS if it.name not in without]
        self.without = options.without | (set() if self.has_whispers else {'build with an edit'})
        # By worktree: which marks are there, how it is with what somebody has changed while tests ran, and the names of
        # what has come or changed like that. If something does it in two runs, one after the other, `chispa` does not
        # look at it any more (`verdicts.md`), so here it does it once.
        self.marks, self.others, self.came, self.is_over = {}, {}, set(), False
        # By worktree: how often something that tests have left has come or gone.
        self.moves = {}
        # By worktree and source: what somebody has asked about it, and how many moves there were by then. Or nothing in
        # place of that, if nobody knows whether they were told anything.
        self.told = {}
        # By worktree: the files that `chispa ahead` may have seen.
        self.ahead = set()
        # By worktree and files: what has failed there when somebody asked.
        self.failed = set()
        main, other = self.work / 'main', self.work / 'other'
        for path, text in {**FILES, **(IN_ORDER if self.has_order else {})}.items():
            (main / path).parent.mkdir(parents=True, exist_ok=True)
            (main / path).write_text(text)
        # Nobody changes the second one: a disk that says the same of every file does not know who can execute what.
        for it in ('run.sh', 'always.sh'):
            os.chmod(main / 'crates/app/data' / it, 0o755)
        for it in ('link', 'compiled-link'):
            (main / 'crates/app/data' / it).symlink_to('one.txt')
        if self.dice.random() < .5:
            (main / '.gitignore').write_text(FILES['.gitignore'] + '/theirs\n')
        self.git(main, 'init', '-q')
        for name, value in [('core.checkStat', 'minimal'), ('core.trustctime', 'false'), ('core.splitIndex', 'true'),
                            ('core.untrackedCache', 'true'), ('core.fileMode', 'false'), ('core.autocrlf', 'input')]:
            if self.dice.random() < .15:
                self.say(f'git config {name} {value}')
                if name != 'core.fileMode':
                    self.git(main, 'config', name, value)
                    continue
                self.modes = False
        # Who can execute a file, Git can be told not to believe. A new one is then for nobody, and what it has written
        # down before stays, so with every other seed it hears that before the first commit.
        if not self.modes and self.seed % 2:
            self.git(main, 'config', 'core.fileMode', 'false')
        self.git(main, 'add', '-A')
        self.commit(main)
        if not self.modes:
            self.git(main, 'config', 'core.fileMode', 'false')
        self.git(main, 'worktree', 'add', '-q', '--detach', other)
        self.trees = [main, other]
        for root in self.trees:
            self.furnish(root)
            self.marks[root], self.others[root], self.moves[root] = self.marks_in(root), {}, 0
        self.kinds = [it for it in COMMITS if it not in options.without]
        self.install_guard()
        self.say(f'many: {self.has_many}, a wrapper: {self.has_wrapper}, chispa ahead: {self.says_edits}, '
                 f'whispers: {self.has_whispers}, more: {self.has_more}')

    def install_guard(self):
        """In front of what people commit from here on. The hunt itself goes past it."""
        program = self.home / 'bin/chispa'
        program.parent.mkdir()
        program.write_text(WITNESS.format(program=self.program(), home=self.home))
        program.chmod(0o755)
        code, _, err = self.finish(self.start([self.options.chispa, 'guard', 'install'], self.trees[0]))
        if code != 0:
            raise RuntimeError(f'the guard is not there: {err}')

    def program(self):
        """What the hooks start."""
        return self.options.chispa

    def furnish(self, root):
        """What Git does not have, if it is not there."""
        usual = {'local/compiled.dat': 'good1\n', '.env': 'good1\n', 'crates/app/data/deep/value.dat': 'good1\n',
                 'crates/app/data/new.txt': 'good1\n', 'local/many/500.dat': 'good1\n', 'local/names/one.txt': 'one\n',
                 'local/key.dat': 'a key\n', 'local/left/itself': 'itself\n'}
        for path, text in usual.items():
            if not exists(root / path):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text)
                os.chmod(root / path, 0o600 if path.endswith('key.dat') else 0o644)
        os.chmod(root / 'crates/app/data/key.pem', 0o600)
        if self.has_many:
            for number in range(1200):
                (root / f'local/many/{number}.dat').write_text('good1\n')
        elsewhere = self.folder / 'outside' / root.name
        (elsewhere / 'folder').mkdir(parents=True, exist_ok=True)
        for path, link in [('folder/value.txt', 'local/outside'), ('file.txt', 'local/outside.dat')]:
            (elsewhere / path).write_text('good1\n')
            remove(root / link)
            (root / link).symlink_to(elsewhere / path.split('/')[0])
        if self.has_more:
            self.git(elsewhere / 'folder', 'init', '-q')
        theirs = root / 'theirs'
        if not exists(theirs / 'value.txt'):
            theirs.mkdir(exist_ok=True)
            (theirs / 'value.txt').write_text('good1\n')
            self.git(theirs, 'init', '-q')
            self.git(theirs, 'add', '-A')
            self.git(theirs, 'commit', '-q', '-m', 'theirs')

    def say(self, text):
        self.log.append(f'{time.strftime("%H:%M:%S")} {text}')
        with open(self.options.out / f'lane-{self.seed}.txt', 'a') as file:
            print(self.log[-1], file=file)

    # How things are done.

    def environment(self, more=None):
        env = {name: value for name, value in os.environ.items()
               if not name.startswith(('CHISPA_', 'GIT_', 'RUSTC', 'CARGO_')) or name == 'CARGO_HOME'}
        for name in ('CI', 'HUNT_RUN', 'HUNT_COMPILED', 'HUNT_SCRIPT'):
            env.pop(name, None)
        env.update(CHISPA_HOME=str(self.home / 'chispa'), CHISPA_CACHE_DIR=str(self.home / 'cache'),
                   CHISPA_UPDATE='off', TMPDIR=str(self.home / 'tmp'), GIT_CONFIG_GLOBAL='/dev/null',
                   GIT_CONFIG_SYSTEM='/dev/null',
                   # If there is no repository there, nothing happens to the one of whoever hunts. For everybody,
                   # because a hook with one variable more would be about something that nobody has asked.
                   GIT_CEILING_DIRECTORIES=str(self.work),
                   GIT_AUTHOR_NAME='a', GIT_AUTHOR_EMAIL='a@example.com', GIT_COMMITTER_NAME='a',
                   GIT_COMMITTER_EMAIL='a@example.com')
        if self.has_wrapper:
            env['RUSTC_WRAPPER'] = str(self.options.chispa)
        env.update(self.variables)
        env.update(more or {})
        return env

    def git(self, root, *args, index=None):
        command = ['git', *map(str, args)]
        more = {'GIT_EDITOR': 'true'}
        env = self.environment({**more, 'GIT_INDEX_FILE': str(index)} if index else more)
        done = subprocess.run(command, cwd=root, env=env, capture_output=True, text=True)
        return done.returncode == 0, done.stdout

    def commit(self, root):
        self.git(root, 'commit', '-q', '--no-verify', '--allow-empty', '-m', f'number {len(self.commits)}')
        self.commits.append(self.head(root))
        return self.commits[-1]

    def head(self, root, of='HEAD'):
        return self.git(root, 'rev-parse', of)[1].strip()

    def start(self, args, dir, more=None):
        # Files and not pipes: whoever works behind may hold a pipe for longer than the command.
        out, err = (tempfile.TemporaryFile('w+', dir=self.home, errors='replace') for _ in range(2))
        child = subprocess.Popen([str(it) for it in args], cwd=dir, env=self.environment(more), start_new_session=True,
                                 stdin=subprocess.DEVNULL, stdout=out, stderr=err)
        child.files = out, err
        return child

    def finish(self, child, limit=600):
        try:
            code = child.wait(limit)
        except subprocess.TimeoutExpired:
            os.killpg(child.pid, signal.SIGKILL)
            child.wait()
            code = 'it hangs'
        texts = []
        for file in child.files:
            file.seek(0)
            texts.append(file.read())
            file.close()
        return code, *texts

    def word(self, good, besides=''):
        return self.dice.choice([it for it in (GOOD if good else EVIL) if it != besides])

    def put(self, path, text):
        """Writes a file in one of the ways in which programs do it, and says which."""
        dice, aside = self.dice, None
        ways = ['write', 'write', 'replace', 'replace', 'same date', 'replace, same date', 'older', 'remove first',
                'later', 'link inside', 'hard link']
        if path.name == 'away.txt':
            ways.append('link outside')
        if self.counts_by_date(path):
            ways = [it for it in ways if 'same date' not in it]
        way = dice.choice([it for it in ways if it not in self.without])
        path.parent.mkdir(parents=True, exist_ok=True)
        before = os.stat(path) if path.exists() else None
        # If a script does not say what it reads, Cargo only knows the newest date of its package. While that one is yet
        # to come, no engine sees an edit there (`0000-engine-interface.md`), so here it does not stay.
        dates = before if before and not (path.name == 'notes.txt' and before.st_mtime > time.time()) else None
        root = next((it for it in self.trees_all() if path.is_relative_to(it)), None)
        # What a macro reads behind a link counts if that is in a package.
        if way == 'link inside' and (root is None or path.suffix == '.toml' or path == root / 'shared/whispered.txt'):
            way = 'replace'
        if way in ('write', 'same date', 'later'):
            if exists(path) and not path.exists():
                path.unlink()
            path.write_text(text)
        elif way == 'remove first':
            remove(path)
            path.write_text(text)
        elif way.startswith('link'):
            folder = root / 'aside' if way == 'link inside' else self.folder / 'outside'
            folder.mkdir(exist_ok=True)
            aside = folder / f'{dice.randrange(10**6)}{path.suffix}'
            aside.write_text(text)
            remove(path)
            path.symlink_to(os.path.relpath(aside, path.parent) if way == 'link inside' else aside)
        else:
            other = self.folder / 'elsewhere'
            remove(other)
            other.write_text(text)
            if before and path.exists():
                os.chmod(other, before.st_mode & 0o777)
            if way == 'older':
                os.utime(other, ns=(LONG_AGO, LONG_AGO + dice.randrange(10**9)))
            if way == 'replace, same date' and dates:
                os.utime(other, ns=(dates.st_atime_ns, dates.st_mtime_ns))
            if way == 'hard link':
                remove(path)
                os.link(other, path)
                remove(other)
            else:
                os.replace(other, path)
        if way == 'same date' and dates:
            os.utime(path, ns=(dates.st_atime_ns, dates.st_mtime_ns))
        if way == 'later':
            os.utime(path, (time.time() + 86400, time.time() + 86400))
        return way

    def trees_all(self):
        return self.trees

    def counts_by_date(self, path):
        """Whether nobody reads this file each time to know its name: there are too many, or a link leads there."""
        ignored = [it for it in CELLS if it.ignored and (it.path or isinstance(it, Outside))]
        is_ignored = any(path == it.place(root) for it in ignored for root in self.trees)
        return self.has_many and is_ignored or path.parent.name == 'folder'

    def files(self, root, added=None):
        """Each file that a commit of all that is there would have, and what is in it. Or only what was `added`."""
        if added:
            names = [os.path.relpath(Path(folder) / it, added) for folder, _, files in os.walk(added) for it in files]
        else:
            names = self.git(root, 'ls-files', '-z', '--cached', '--others', '--exclude-standard')[1].split('\0')
        found = {it: look((added or root) / it, 0o100) for it in names if it}
        return frozenset((it, there) for it, there in found.items() if isinstance(there, tuple))

    def around(self, root, added=None, left=None):
        """What else the tests see, but for what they have `left`: what Git ignores, variables, folders with nothing in
        them, and who may read a file, if that is not what Git gives."""
        states, ignores_theirs = [], self.ignores_theirs(root)
        for cell in CELLS:
            place = cell.place(root)
            if cell.name == 'outside' and self.has_more:
                continue
            if cell.name == 'theirs' and not ignores_theirs and (added or read(place) == 'good1\n'):
                # It has only one commit, and from the first `git add` on Git writes down which one it is.
                is_known = self.has_theirs(root, added) if added else self.git(root, 'ls-files', 'theirs')[1]
                states.append('as in its commit' if is_known else f'not in it, {bool(added)}')
            elif cell.ignored and cell.name not in LEFT:
                states.append(repr((cell.state(self, root), self.counts_by_date(place) and date(place))))
            elif isinstance(cell, Presence):
                states.append(is_folder(place))
            elif isinstance(cell, Mode):
                states.append(unusual(place))
        marks = self.marks_in(root) - (self.left_in(root) if left is None else left)
        return *states, *sorted((it.name, it.state(self, root)) for it in CELLS if it.name in marks)

    def source(self, root, added=None, left=None):
        """All that an answer is about, as whoever reads `verdicts.md` understands it. If two moments have the same one,
        an answer from one of them is good for the other."""
        return self.files(root, added), self.around(root, added, left)

    def marks_in(self, root):
        """What there is of what the tests leave."""
        return {it.name for it in CELLS if it.name in LEFT and exists(it.place(root))}

    def notice(self, root, have_run=True):
        """Something may have come or gone there of what tests leave. If they `have_run`, what is new is from them."""
        now, before = self.marks_in(root), self.marks[root]
        if have_run:
            self.came |= {(root, it) for it in now - before}
        others = {it.name: it.state(self, root) for it in CELLS if it.name in self.left_in(root) - LEFT}
        self.moves[root] += bool((now ^ before) & self.left_in(root)) or others != self.others[root]
        self.marks[root], self.others[root] = now, others

    def left_in(self, root):
        """What tests have left there, and what somebody has changed around the files while they ran, because nobody can
        tell one from the other. Until then a mark is a file like any other one that Git ignores."""
        return {it for where, it in self.came if where == root}

    def rest(self, root):
        """What counts for `chispa` and none of the tests looks at, so it is not in `source`: folders with nothing in
        them, where the links of ignored files have led, and what Git writes in the repository inside. When nobody reads
        so many files, their dates count too."""
        found = []
        for folder, inside, files in os.walk(root):
            here = Path(folder)
            if here == root:
                inside[:] = [it for it in inside if it not in ('.git', 'target')]
            found += [str(here)] * (not inside and not files)
            is_ignored = here.is_relative_to(root / 'local') or here.is_relative_to(root / 'theirs')
            for path in (here / it for it in files if is_ignored or it.endswith('.dat')):
                it = os.lstat(path)
                is_read = not self.has_many and stat.S_ISREG(it.st_mode)
                what = hashlib.sha256(path.read_bytes()).hexdigest() if is_read else (it.st_size, it.st_mtime_ns)
                found.append((str(path), what))
        return hash(tuple(sorted(found, key=str)))

    def tell(self, root, source, question, is_known=True):
        """Somebody asks this there."""
        self.told.setdefault((root, source), {})[question] = (self.moves[root] if is_known else None, self.rest(root))

    def told_now(self, root, source):
        """What somebody has asked there when all was as it is, with the moves of then."""
        rest = self.rest(root)
        return {it: moves for it, (moves, then) in self.told.get((root, source), {}).items() if then == rest}

    def goes_by_now(self, root, source, question):
        """Whether what somebody was told there counts for how it is now. If tests have left something since then, or
        somebody has taken that away, they go by what they were told until they ask again (`verdicts.md`). By then stock
        Rust may have looked at any moment in between."""
        then, _ = self.told.get((root, source), {}).get(question, (None, None))
        return not self.left_in(root) or then == self.moves[root]

    def may_be_the_one_of_before(self, root, added):
        """Whether somebody has asked about this with a mark that a person had made, and tests have made it again since.
        If it says the same, it is the same file for `chispa`, and here it is another one."""
        marks = self.marks_in(root) & self.left_in(root)
        some = [marks - {it} for it in marks] + [set()] * bool(marks)
        return any((root, self.source(root, added, left)) in self.told for left in some)

    # What people do.

    def disturb(self, root):
        dice = self.dice
        cells = [it for it in self.cells if it.name != 'itself' or (root, it.name) not in self.came]
        cells = [it for it in cells if self.is_here(it, root)]
        if self.has_more and dice.random() < .2:
            cells = [it for it in cells if it.name == 'outside'] or cells
        bad = [it for it in cells if not it.is_good(self, root)]
        roll = dice.random()
        if bad and roll < .55:
            some = bad if dice.random() < .5 else [dice.choice(bad)]
            for cell in some:
                self.change(cell, root, True)
        elif not bad and roll < .6:
            self.change(dice.choice(cells), root, False)
        elif roll < .72:
            cell = dice.choice(cells)
            self.change(cell, root, cell.is_good(self, root))
        else:
            self.go_on(root)

    def comes_around(self, cell, root, change):
        """Makes a change, and says how. And whether now there is something around the files that was not there. While
        tests run, `chispa` takes that for something that they leave (`verdicts.md`)."""
        def is_there():
            return unusual(place) if isinstance(cell, Mode) else exists(place)

        place = cell.place(root)
        was_there, way = is_there(), change()
        is_around = cell.ignored or isinstance(cell, Mode) or isinstance(cell, Presence) and is_folder(place)
        return way, bool(is_around and not was_there and is_there())

    def change(self, cell, root, good):
        way, has_come = self.comes_around(cell, root, lambda: cell.make(self, root, good))
        if has_come and self.says_edits:
            self.came.add((root, cell.name))  # Somebody may be answering ahead.
        self.say(f'{root.name}: {cell.name} is {"good" if good else "evil"} ({way})')
        if cell.is_good(self, root) != good:
            raise RuntimeError(f'{cell.name} is not {"good" if good else "evil"} after {way}')
        self.notice(root, have_run=False)
        self.say_that_it_was_edited(root)

    def say_that_it_was_edited(self, root):
        """As the hook of an agent does. Then somebody answers the last question again, before anybody asks it."""
        if self.says_edits:
            self.ahead.add((root, self.files(root)))
            self.finish(self.start([self.options.chispa, 'ahead'], root))
            time.sleep(self.dice.choice([0, 0, .2, 1, 3]))

    def go_on(self, root):
        """What changes nothing of what the tests see, or brings something back from before."""
        dice = self.dice
        tracked = [it.place(root) for it in self.cells if not it.ignored and it.path and exists(it.place(root))]
        some = os.path.relpath(dice.choice(tracked), root) if tracked else 'Cargo.toml'

        def stash():
            if self.git(root, 'stash', 'push', '-q', *dice.choice([[], ['-u']]))[0]:
                if not self.git(root, 'stash', dice.choice(['pop', 'pop', 'drop']), '-q')[0]:
                    self.forget_the_stash(root)

        def go_to_a_commit():
            self.git(root, 'add', '-A')
            self.commit(root)
            self.git(root, 'checkout', '-q', '-f', '--detach', dice.choice(self.commits))

        def touch():
            when = time.time() if dice.random() < .5 else 1_000_000_000 + dice.randrange(10**8)
            if (root / some).exists():  # A link may lead nowhere.
                os.utime(root / some, (when, when))

        def move_module():
            one, two = (root / it for it in Twice.PLACES)
            if exists(one) != exists(two):
                here, there = (one, two) if exists(one) else (two, one)
                there.parent.mkdir(exist_ok=True)
                os.rename(here, there)
                if there == one:
                    remove(two.parent)

        def move_folder():
            folder = root / dice.choice(['crates/app/data', 'crates/leaf', 'shared', 'cases'])
            os.rename(folder, self.folder / 'moved')
            os.rename(self.folder / 'moved', folder)

        def lose_what_was_built():
            target = root / 'target'
            there = [it for it in (target, *target.glob('*'), *target.glob('chispa/*/*')) if it.is_dir()]
            # Somebody may work there behind.
            shutil.rmtree(dice.choice(there or [target]), ignore_errors=True)

        def leave_out():
            if self.git(root, 'sparse-checkout', 'list')[0]:
                return self.git(root, 'sparse-checkout', 'disable')
            notes = next((it for it in self.cells if it.where == {QUIET}), None)
            if notes and dice.random() < .3:
                self.change(notes, root, False)  # From then on only the guard can see that.
            self.git(root, 'add', '-A')
            self.commit(root)
            index = dice.choice(['--sparse-index', '--no-sparse-index'])
            if self.git(root, 'config', 'core.splitIndex')[1].strip() == 'true':
                index = '--no-sparse-index'  # With both, Git itself stops with "BUG: unpack-trees.c".
            self.git(root, 'sparse-checkout', 'set', '--cone', index, *AT_WORK)
            if exists(root / 'crates/quiet'):
                # Git leaves what it does not know there, and without the manifest that is no package.
                self.git(root, 'sparse-checkout', 'disable')

        def plain_cargo():
            self.finish(self.start(['cargo', 'test', '--workspace', '--no-fail-fast'], root))

        def build_with_an_edit():
            """As an editor does all the time. Then somebody takes the edit back, and each file says what it said. What
            was built with it must not count any more (`0000-engine-interface.md`)."""
            cell = dice.choice([it for it in self.cells if it.name in WHISPERS])
            place, source = cell.place(root), root / 'crates/app/src/lib.rs'
            before = read(place)
            self.change(cell, root, not cell.is_good(self, root))
            if source.exists():
                os.utime(source)  # Nobody tells Cargo about the edit, so it needs another reason to compile that.
            self.finish(self.start(['cargo', 'test', '--workspace', '--no-run'], root))
            way = remove(place) if before is None else self.put(place, before)
            self.say(f'{root.name}: {cell.name} is as it was before ({way or "removed"})')

        def stock():
            # What fails only the first time would go on failing: what tests leave is no reason to ask again.
            if 'itself' in self.marks_in(root):
                self.judge(root, ['test', '--json', '--engine', 'stock', '--workspace'], programs=ALL)

        steps = {
            'git add': lambda: self.git(root, 'add', '-A'),
            'git commit': lambda: (self.git(root, 'add', '-A'), self.commit(root)),
            'git stash': stash,
            'git checkout': go_to_a_commit,
            'git restore': lambda: self.git(root, 'checkout', '-q', '-f', '--', '.'),
            'git reset': lambda: self.git(root, 'reset', '-q', '--hard'),
            'git update-index': lambda: self.git(root, 'update-index', dice.choice(
                ['--assume-unchanged', '--skip-worktree', '--no-assume-unchanged', '--no-skip-worktree']), some),
            'git rm --cached': lambda: self.git(root, 'rm', '-q', '-f', '--cached', some),
            'git status': lambda: self.git(root, 'status'),
            'git gc': lambda: self.git(root, 'gc', '-q'),
            'git sparse-checkout': leave_out,
            'touch': touch,
            'move a module': move_module,
            'move a folder and back': move_folder,
            'lose what was built': lose_what_was_built,
            'cargo test': plain_cargo,
            'build with an edit': build_with_an_edit,
            'stock': stock,
            # After it was wrong, nobody asks it any more until somebody says this.
            'trust quick': lambda: self.finish(self.start([self.options.chispa, 'engines', 'trust', 'quick'], root)),
        }
        name = dice.choice([it for it in steps if it not in self.without])
        self.say(f'{root.name}: {name} {some if name in ("touch", "git update-index", "git rm --cached") else ""}')
        steps[name]()
        self.notice(root)
        self.mend_what_git_took(root)

    def mend_what_git_took(self, root):
        """Git may take away what no test can be without, or a file that it did not know. And it may bring back
        something that is left out by now."""
        for path in ['crates/app/scan', 'crates/app/data/names', 'local/names', 'cases']:
            (root / path).mkdir(parents=True, exist_ok=True)
        for cell in CELLS:
            if cell not in self.cells and self.is_here(cell, root) and not cell.is_good(self, root):
                self.change(cell, root, True)

    # What should be so.

    def expected(self, root, programs, added=None):
        """The cells that fail what these programs test. If this is about a commit, `added` is where all that is in it
        was written, and the rest is in the worktree."""
        bad = [it.name for it in CELLS if it.where & programs and self.is_here(it, added or root)
               and not self.is_good(it, root, added)]
        needed = [(root if it.startswith('local/') else added or root) / it for it in NEEDED]
        if programs & {APP, APP_TESTS, LEAVES} and not all(it.exists() for it in needed):
            bad.append('it does not compile')
        if self.has_half_a_package(added or root):
            bad.append('half a package')
        return bad

    def has_half_a_package(self, top):
        """Whether there is a package without its manifest or without its sources, as when somebody commits only some of
        its files, or a link and not what it leads to. Then Cargo does nothing."""
        packages = [it for it in (top / 'crates').iterdir() if any(files for _, _, files in os.walk(it))]
        return any(not (it / path).exists() for it in packages for path in ('Cargo.toml', 'src/lib.rs'))

    def what_fails(self, root, dir, words, added=None):
        """What makes a question fail, or nothing if nobody knows this question. The words are those after `test`, or
        all of them for what runs no test."""
        if words and words[0] in VERBS:
            return self.does_not_build(root, dir, words, added)
        programs = self.programs(dir, words)
        return self.expected(root, programs, added) if programs else None

    def does_not_build(self, root, dir, words, added=None):
        """Why this does not compile, or why Clippy refuses it. A test that would fail is no reason."""
        top = added or root
        package = words[words.index('-p') + 1] if '-p' in words else Path(dir).name
        packages = {'app': ['app', 'leaf', 'macros'], '': list(SOURCES)}.get(package, [package])
        packages = [it for it in packages if exists(top / f'crates/{it}/Cargo.toml')]
        files = [file for it in packages for file in SOURCES[it]]
        if '--all-targets' in words:
            files += OF_TESTS + [it for it in ['crates/app/tests/extra.rs'] if exists(top / it)]
        bad = [it for it in files if not ((root if it.startswith('local/') else top) / it).exists()]
        cells = {it.name: it for it in CELLS}
        names = ['leaf twice'] * ('leaf' in packages) + ['strict'] * ('strict' in packages)
        if 'strict' in packages and 'warnings' in words:
            names += sorted(LINTS)
        bad += [it for it in names if not cells[it].is_good(self, top)]
        if 'leaf' in packages and not cells['leaf part'].place(top).exists():
            bad.append('leaf part')
        return bad + ['half a package'] * self.has_half_a_package(top)

    def is_here(self, cell, root):
        """Whether its package is there. Without it nobody runs that test."""
        own = {QUIET, ORDER} & cell.where
        return all(exists(root / f'crates/{it}/Cargo.toml') for it in own)

    def is_good(self, cell, root, added=None):
        if cell.path == SETTINGS and not exists((added or root) / SETTINGS):
            return True
        if cell.name == 'theirs' and not self.has_theirs(root, added):
            return False
        if not added or not (cell.ignored or cell.name in UNWRITTEN):
            return cell.is_good(self, added or root)
        here, there = cell.place(root), cell.place(added)
        if isinstance(cell, Mode) and not cell.ignored:
            # Without the file on the disk nobody has said who may read it, and Git lets everybody.
            mode = os.stat(here).st_mode if here.exists() else 0o644
            return exists(there) and mode & cell.mask == cell.good & cell.mask
        aside = Path(os.path.normpath(here.parent / os.readlink(here))) if here.is_symlink() else here
        if aside.is_relative_to(root / 'aside') and aside.suffix != '.dat':
            # Git does not know the link, and it does know where that leads.
            return (read(added / os.path.relpath(aside, root)) or '').startswith('good')
        return cell.is_good(self, root)

    def ignores_theirs(self, root):
        return '/theirs' in (read(root / '.gitignore') or '')

    def has_theirs(self, root, added):
        """Whether the repository inside is there. A commit only has it if somebody has added it, unless Git ignores it,
        and then the one on the disk counts."""
        return not added or self.ignores_theirs(root) or exists(added / 'theirs')

    def lacks_files(self, root):
        """Whether a commit goes on having something that is not here, because Git was told not to look at it, or not to
        believe who can execute a file."""
        def says(path):
            return os.readlink(path) if path.is_symlink() else read(path)

        if not self.modes:
            listing = self.git(root, 'ls-files', '-z', '--stage')[1].split('\0')
            runs = {it.split('\t', 1)[1] for it in listing if it.startswith('100755 ')}
            if any(it[0] in (0, 0o100) and (it[0] == 0o100) != (path in runs) for path, it in self.files(root)):
                return True
        # `S` is for what need not be on the disk, and a small letter for what nobody changes.
        listing = self.git(root, 'ls-files', '-z', '-v')[1].split('\0')
        unseen = [it[2:] for it in listing if it[:1] == 'S' or it[:1].islower()]
        added = self.added(root) if unseen else None
        return bool(added) and any(says(root / it) != says(added / it) for it in unseen)

    def added(self, root, index=None, place='added'):
        """Writes in another folder what a commit would have now, if Git lets anybody commit. Or what is in this
        index."""
        if self.git(root, 'ls-files', '--unmerged', index=index)[1]:
            return None
        folder = self.folder / place / root.name
        remove(folder)
        folder.mkdir(parents=True)
        words = '-q', '-a', '-f', '--ignore-skip-worktree-bits', f'--prefix={folder}/'
        done = self.git(root, 'checkout-index', *words, index=index)
        if not done[0]:
            raise RuntimeError('Git does not write what was added')
        return folder

    def leave_what_was_added(self, root, added):
        """Takes the rest out of the worktree, but for what Git ignores. Then a clean build is about the commit."""
        places = [it.place(root) for it in CELLS if isinstance(it, Mode) and it.name in UNWRITTEN]
        modes = {it: os.stat(it).st_mode for it in places if it.exists()}
        self.git(root, 'clean', '-q', '-f', '-d')
        for path in filter(None, self.git(root, 'ls-files', '-z')[1].split('\0')):
            if not (root / path / '.git').exists():  # The repository of somebody else.
                remove(root / path)
        shutil.copytree(added, root, symlinks=True, dirs_exist_ok=True)
        for path, mode in modes.items():
            if path.exists():
                os.chmod(path, mode)

    def leads_out(self, root):
        """Whether a file of the source is in another place of the disk. Then plain Cargo answers."""
        return not (root / 'crates/app/data/away.txt').resolve().is_relative_to(root.resolve())

    def programs(self, dir, args):
        return next((it[2] for it in [*ASKS, *NAMED] if (it[0], it[1]) == (dir, list(args))), None)

    # What is asked.

    def question(self, root):
        """What somebody may ask there: where, how, and what runs then."""
        if self.dice.random() < .1 and 'named' not in self.without:
            return self.dice.choice(self.options.named)
        may_leave = 'left' in {it.name for it in self.cells} and (root, 'left') not in self.came
        may_leave = may_leave and 'left' not in self.marks_in(root)
        return self.dice.choice([it for it in ASKS if it[2] != {LEAVES} or may_leave])

    def typed(self, root, dir, args):
        """The words for a question. A path may be the whole one, and somebody may ask stock Rust where they work. What
        fails there only the first time would go on failing, so that has been before."""
        if self.dice.random() < .5:
            files = [re.fullmatch(r'(-m=?|--manifest-path=|)(.*Cargo\.toml)', it) for it in args]
            args = [it[1] + os.path.normpath(root / dir / it[2]) if it else word for it, word in zip(files, args)]
        is_for_stock = self.dice.random() < (.3 if self.has_whispers or self.has_more else .05)
        is_for_stock = is_for_stock and 'itself' in self.marks_in(root)
        return ['--engine', 'stock', *args] if is_for_stock else args

    def ask(self, root):
        dir, args, programs = self.question(root)
        args, there, other = self.typed(root, dir, args), None, None
        if self.dice.random() < .1 and 'together' not in self.without:
            # Somebody else asks at the same time, here or in the other worktree.
            there = self.dice.choice(self.trees)
            their_dir, their_args, theirs = self.question(there)
            if there == root and {LEAVES} in (programs, theirs):
                there = None  # What one leaves would count as if the other one had left it (`verdicts.md`).
            else:
                their_args = self.typed(there, their_dir, their_args)
                before = self.expected(there, theirs), self.marks_in(there), self.source(there)
                other = self.start([self.options.chispa, 'test', '--json', *their_args], there / their_dir)
        try:
            self.judge(root, ['test', '--json', *args], dir, programs, is_alone=there != root)
        finally:
            said = self.finish(other) if other else None
        if other:
            self.judge(there, ['test', '--json', *their_args], their_dir, theirs, said, before, is_alone=there != root)

    def ask_meanwhile(self, root):
        """Somebody asks, edits something while that runs, and asks the same again without waiting for the end. What
        they hear the second time is about the files with the edit, whatever the first one has seen."""
        dice, before = self.dice, self.source(root)
        cells = [it for it in self.cells if it.name not in LEFT | self.left_in(root) and self.is_here(it, root)]
        if self.has_more and dice.random() < .3:
            cells = [it for it in cells if it.name == 'outside']
        if not cells:
            return
        cell, (dir, words, programs) = dice.choice(cells), self.question(root)
        args = self.typed(root, dir, words)
        self.say(f'{root.name}{"/" + dir if dir else ""}: test {" ".join(args)} begins')
        first = self.start([self.options.chispa, 'test', *args], root / dir)
        try:
            time.sleep(dice.random() ** 2 * 3)
            good = not cell.is_good(self, root)
            way, has_come = self.comes_around(cell, root, lambda: cell.make(self, root, good))
            self.say(f'{root.name}: meanwhile {cell.name} is {"good" if good else "evil"} ({way})')
            self.say_that_it_was_edited(root)
            now = self.expected(root, programs), self.marks_in(root), self.source(root)
            said = self.finish(self.start([self.options.chispa, 'test', '--json', *args], root / dir))
            if has_come and first.poll() is not None:
                self.say(f'{root.name}: they ask again when the first one has ended: {said[0]}')
            else:
                self.judge(root, ['test', '--json', *args], dir, programs, said, now, is_alone=False)
        finally:
            code, _, _ = self.finish(first)
        if (cell.ignored or isinstance(cell, (Mode, Presence))) and not (self.has_more and cell.name == 'outside'):
            self.came.add((root, cell.name))
        self.notice(root)
        self.say(f'{root.name}: the first one ends with {code}')
        # Nobody knows which of the two they go by from then on.
        for it in (before, self.source(root)):
            self.tell(root, it, (dir, tuple(words)), is_known=False)

    def judge(self, root, args, dir='', programs=None, answer=None, before=None, is_alone=True):
        """Whether what it says is so. `answer` if it has said it already, and `before` how it was then."""
        started = time.time()
        # A test may leave what it needs the next time, so this is about the moment before.
        before = before or (self.expected(root, programs or ALL), self.marks_in(root), self.source(root))
        before, marks, source = before
        code, out, err = answer or self.finish(self.start([self.options.chispa, *args], root / dir))
        self.notice(root)
        try:
            said = json.loads(out.strip().split('\n')[0]) if out.strip() else {}
        except json.JSONDecodeError:
            said = {'verdict': 'no JSON'}
        word = said.get('verdict') or ('error' if 'error' in said else 'nothing')
        is_reused = 'Reused the answer' in err
        question = self.question_in(said)
        if args[0] in VERBS:
            question = dir, self.for_cargo(root, dir, args)
        self.answered[args[0], word] = self.answered.get((args[0], word), 0) + 1
        self.answered['reused'] = self.answered.get('reused', 0) + is_reused
        bad = self.expected(root, programs) if args[0] == 'test' else self.what_fails(root, *question)
        bad = self.sure(bad, root, args, dir, said, before, marks, source, is_alone)
        again, truth = ', again the same' if is_reused else '', 'nobody knows' if bad is None else bad or 'all is good'
        self.say(f'{root.name}{"/" + dir if dir else ""}: {" ".join(args)}: {word}{again}, {code}, '
                 f'{time.time() - started:.1f} s; {truth}')
        # What was not there has made it fail, and now it is there. That is no reason for `chispa` to ask again.
        self.is_over = self.is_over or args[0] == 'test' and before == ['itself'] and not bad and code == 101
        why, is_known = None, True
        if (args[0], word, code) in [('status', 'error', 2), ('wait', 'error', 2)] and self.leads_out(root):
            pass
        elif code == 'it hangs' or word in ('error', 'nothing', 'no JSON'):
            why = f'{word}, {code}'
        elif word not in ('unanswered', 'confirmed_fail') and code not in (0, 2, 101):
            why = f'{word}, {code}'  # Those end as plain Cargo, which has more codes: rustdoc has 1.
        elif bad is None or args[0] in ('test', *VERBS) and word == 'unanswered':
            is_known = False  # Nobody knows, or plain Cargo has answered, with all that it does not see.
        elif bad and (word.endswith('_pass') if args[0] == 'status' else code == 0):
            why = f'{word}, {code}, and it should fail: {bad}'
        elif not bad and (word.endswith('_fail') if args[0] == 'status' else code not in (0, 2)):
            why = f'{word}, {code}, and it should pass'
        if said.get('may_commit') and self.lacks_files(root):
            why = why or 'they may commit it, and a commit has something else'
        if said.get('may_commit') and args[0] in VERBS:
            why = why or 'they may commit it, and no test has run'
        if word == 'unanswered' and code != 0:
            self.tell_why(said.get('why') or '')
        self.compared += is_known
        if why:
            self.report(root, args, dir, why, bad, said, err)
        return code, word

    def question_in(self, said):
        """Which question an answer is about: where, and the words as `what_fails` wants them."""
        command = said.get('command') or {}
        args = command.get('args') or []
        return command.get('dir', ''), args if args[:1] and args[0] in VERBS else args[1:]

    def ask_to_build(self, root):
        """Asks Cargo's other questions. Stock Rust answers them there and then."""
        dir, (verb, *words) = self.dice.choice(BUILDS)
        self.judge(root, [verb, '--json', *words], dir)

    def commit_it(self, root):
        """Asks whether all that there is may be committed. Whoever hears no edits something and tries again."""
        dice = self.dice
        self.forget_itself(root)
        if self.guard(root) == 1 and dice.random() < .5:
            cell = next(it for it in CELLS if it.name == 'tracked')
            self.change(cell, root, cell.is_good(self, root))
            self.guard(root)

    def forget_itself(self, root):
        """Sometimes what one of the tests has to have left is not there."""
        itself = next((it for it in self.cells if it.name == 'itself'), None)
        if itself and (root, 'itself') not in self.came and itself.is_good(self, root) and self.dice.random() < .3:
            self.change(itself, root, False)

    def unwritten(self, root):
        """What the tests see and is not in a commit, so nobody can say what the guard has to make of it."""
        folders = {it.name for it in CELLS if isinstance(it, Presence) and not it.ignored and is_folder(it.place(root))}
        return folders | {'theirs'} | ({'outside'} if self.has_more else set())

    def guard(self, root):
        """How the guard ends, or nothing if nobody knows what is right."""
        if self.dice.random() < .3:
            self.disturb(root)  # Nobody asks about this.
        self.git(root, 'add', '-A')
        if self.dice.random() < .3:
            self.disturb(root)  # Somebody goes on working, and that is not in the commit.
        added, args = self.added(root), ['guard', '--json']
        ruling = self.ruling(root, added)
        if ruling is None:
            return None
        said = self.finish(self.start([self.options.chispa, *args], root))
        if self.asks_for_another(root):
            return self.judge_another(root, added, args, said)
        return self.judge_guard(root, added, ruling, said, args)

    def ruling(self, root, added):
        """What the guard has to say about a commit with what is in `added`: what fails, whether somebody has asked for
        enough tests of exactly that, and whether what fails is in none of those. Nothing if nobody knows."""
        if not added or self.leads_out(root) or self.leads_out(added):
            return None
        source = self.source(root, added)
        asked = self.told.get((root, source), {})
        if not all(self.goes_by_now(root, source, it) for it in asked) or self.may_be_the_one_of_before(root, added):
            return None
        is_nothing = self.unwritten(root)
        bad = self.expected(root, ALL, added)
        bad += [it.name for it in CELLS if it.name in is_nothing - set(bad) and not it.is_good(self, root)]
        if bad and set(bad) <= self.left_in(root) | is_nothing:
            return None
        # What stock Rust has refused stays, also if it is only for Clippy.
        lints = {where: [name for (there, it), asked in self.told.items() if it == source and (there == root) == where
                         for dir, words in asked if words and words[0] in VERBS
                         for name in self.what_fails(root, dir, words, added)] for where in (True, False)}
        if lints[False] and not bad + lints[True]:
            return None  # Somebody has heard that in the other worktree.
        # Whoever has asked about some packages of exactly this has said that their tests are enough. Without that, the
        # guard asks about all of them.
        def rule(asked):
            fails = any(set(self.what_fails(root, *it, added)) - is_nothing for it in asked)
            is_settled = any(is_enough(args) for _, args in asked)
            return bad + lints[True], is_settled, bool(bad and is_settled and not fails)

        if self.says_edits and not bad and any(it[:2] == (root, source[0]) for it in self.failed):
            return None  # As in `sure`: what came while somebody answered ahead may be what failed.
        if self.says_edits and not bad + lints[True]:
            # Somebody repeats the last question after each edit, and what stock Rust refuses then stays too.
            asked_here = {it for (there, _), them in self.told.items() if there == root for it in them}
            if any(self.what_fails(root, *it, added) for it in asked_here if it[1] and it[1][0] in VERBS):
                return None
        # Nobody knows what they were told who did not wait for the end, nor whether something that no test looks at
        # makes this another source.
        heard = [it for it, moves in self.told_now(root, source).items() if moves is not None]
        # What somebody has changed around the files while tests ran counts as something that those have left. So what
        # they were told about the same files with it, or without it, counts too.
        same_files = {it for (there, (files, _)), them in self.told.items() if (there, files) == (root, source[0])
                      for it in them}
        maybe = same_files if self.left_in(root) - LEFT else asked
        return rule(asked) if rule(asked) == rule(heard) == rule(maybe) else None

    def judge_guard(self, root, added, ruling, said, args):
        """Whether the guard has said what it has to say."""
        (bad, is_settled, may_pass), (code, out, err) = ruling, said
        is_answered = code == 0 or 'stock Rust says' in out + err
        if not is_settled:
            self.tell(root, self.source(root, added), ('', ('--workspace',)), is_known=is_answered)
        self.answered[args[0], str(code)] = self.answered.get((args[0], str(code)), 0) + 1
        self.say(f'{root.name}: {" ".join(args)}: {code}; {bad or "all is good"}'
                 f'{", but not what they asked" if may_pass else ""}'
                 f'{"" if is_answered else ", and nobody has answered: " + (out + err)[-300:].strip()}')
        only_here = re.search(r'passes in the copy: (.+?)\. ', out + err)
        names = {it.split('::')[-1].replace('_', ' ') for it in only_here[1].split(', ')} if only_here else {''}
        if not bad and names <= WHISPERS:
            # `quick` has not seen an edit, and what it has built goes on failing here. Then the copy cannot tell, until
            # somebody asks stock Rust where they work, and has the same files there (`0000-what-a-verdict-is.md`).
            return None
        if self.has_more and code == 1 and not bad:
            # It goes by what stock Rust said before, because that repository is not in the commit (`verdicts.md`).
            return None
        self.compared += 1
        right = 1 if bad else 0
        if code != right and not (code == 0 and may_pass):
            self.blame_guard(root, added, args, f'{code}, and it should be {right}: {bad}', bad, said)
        return code

    def blame_guard(self, root, added, args, why, bad, said):
        self.leave_what_was_added(root, added)
        self.report(root, args, '', why, bad, {'guard': said[1][-3000:]}, said[2])

    # How people commit, with the guard in front.

    def commit_for_real(self, root):
        """Commits in one of the ways that people have, and looks at what went in, or at what was refused."""
        kind = self.dice.choice(self.kinds)
        self.say(f'{root.name}: somebody commits: {kind}')
        self.forget_itself(root)
        ways = {'merge': self.solve, 'cherry-pick': self.solve, 'stash': self.commit_around_a_stash,
                'rebase -x': self.rebase}
        ways.get(kind, self.commit_plainly)(root, kind)
        self.notice(root)
        self.mend_what_git_took(root)

    def commit_plainly(self, root, kind):
        dice = self.dice
        if kind == 'commit' or dice.random() < .5:
            self.git(root, 'add', '-A')
        if dice.random() < (.3 if kind == 'commit' else .8):
            self.disturb(root)  # Of this Git has not heard, but for `-a` and for whoever names the file.
        more = ['-a'] if kind == 'commit -a' else []
        if kind == 'commit --amend':
            more = ['--amend', *dice.choice([[], ['-a']])]
        if kind == 'commit FILE':
            changed = [it for it in self.git(root, 'diff', '--name-only', '-z', 'HEAD')[1].split('\0') if it]
            if not changed:
                self.change(next(it for it in CELLS if it.name == 'tracked'), root, dice.random() < .5)
                changed = ['crates/app/data/tracked.txt']
            files = dice.sample(changed, dice.randint(1, min(3, len(changed))))
            more = [*dice.choice([[], ['--only'], ['--include']]), '--', *files]
        self.commit_with_guard(root, kind, 'commit', '-q', '--allow-empty', '-m', 'by somebody', *more)

    def commit_around_a_stash(self, root, kind):
        """What is staged and nothing else is there while they commit. Then the rest comes back."""
        self.git(root, 'add', '-A')
        self.disturb(root)
        has_rest = self.git(root, 'stash', 'push', '-q', '--keep-index', *self.dice.choice([[], ['-u']]))[0]
        has_rest = has_rest and self.git(root, 'rev-parse', '-q', '--verify', 'refs/stash')[0]
        self.commit_with_guard(root, kind, 'commit', '-q', '--allow-empty', '-m', 'without the rest')
        if has_rest and not self.git(root, 'stash', 'pop', '-q')[0]:
            self.forget_the_stash(root)

    def forget_the_stash(self, root):
        """After it did not come back, because two have changed the same line."""
        self.git(root, 'reset', '-q', '--hard')
        self.git(root, 'stash', 'drop', '-q')

    def solve(self, root, kind):
        """Two have changed the same line, and somebody chooses one of them, or writes something else."""
        dice = self.dice
        self.git(root, 'add', '-A')
        base = self.commit(root)
        cell = dice.choice([it for it in self.cells if it in TYPED and self.is_here(it, root)])
        self.change(cell, root, dice.random() < .5)
        theirs = cell.word(root)
        self.git(root, 'add', '-A')
        side = self.commit(root)
        self.git(root, 'checkout', '-q', '-f', '--detach', base)
        self.mend_what_git_took(root)
        for _ in range(9):
            self.change(cell, root, dice.random() < .5)
            if cell.word(root) != theirs:
                break
        if dice.random() < .5:
            self.disturb(root)
        self.git(root, 'add', '-A')
        self.commit(root)
        words = ['merge', '-q', '--no-ff', '--no-commit', side] if kind == 'merge' else ['cherry-pick', side]
        self.git(root, *words)
        for path in {it.split('\t')[1] for it in self.git(root, 'ls-files', '-z', '-u')[1].split('\0') if it}:
            if not self.git(root, 'checkout', '-q', dice.choice(['--ours', '--theirs']), '--', path)[0]:
                self.git(root, 'rm', '-q', '-f', '--', path)  # One of the two has none.
        self.mend_what_git_took(root)
        if dice.random() < .4:
            self.disturb(root)
        self.git(root, 'add', '-A')
        ends = [['commit', '-q', '--allow-empty', '--no-edit']]
        if kind == 'cherry-pick' and exists(Path(self.head(root, '--absolute-git-dir')) / 'CHERRY_PICK_HEAD'):
            ends.append(['cherry-pick', '--continue'])
        if self.commit_with_guard(root, kind, *dice.choice(ends)) and dice.random() < .5:
            self.commit(root)  # Whoever is refused can go past it.
        self.git(root, kind, '--abort')

    def rebase(self, root, kind):
        """Git makes the last commit again, and has something asked about it."""
        self.git(root, 'add', '-A')
        self.commit(root)
        asks = self.dice.choice(['chispa guard', 'git commit -q --amend --allow-empty --no-edit', 'false'])
        words = 'rebase', '-q', '--force-rebase', '-x', asks, 'HEAD~1'
        if asks == 'false':
            # It stops there, and somebody asks before they go on.
            self.git(root, *words)
            self.mend_what_git_took(root)
            self.ask(root)
            self.git(root, 'add', '-A')
            if not self.git(root, 'rebase', '--continue')[0]:
                self.git(root, 'rebase', '--abort')
        elif self.commit_with_guard(root, kind, *words) is not None:
            self.git(root, 'rebase', '--abort')

    def commit_with_guard(self, root, kind, *words):
        """How the guard has ended when Git did this, or nothing if nobody asked it or nobody knows what is right."""
        for it in ('index', 'tree', 'code'):
            remove(self.home / it)
        before = self.head(root)
        path = f'{self.home / "bin"}:{os.environ["PATH"]}'
        more = {'PATH': path, 'GIT_EDITOR': 'true'}
        ended, out, err = said = self.finish(self.start(['git', *words], root, more))
        tree, code = ((read(self.home / it) or '').strip() for it in ('tree', 'code'))
        now, args = self.head(root), ['guard', f'(git {kind})']
        self.say(f'{root.name}: git {" ".join(words)}: {ended}, the guard: {code or "nobody asked it"}')
        count = 'commit', kind, root.name, code or 'not asked'
        self.answered[count] = self.answered.get(count, 0) + 1
        if now != before:
            self.commits.append(now)
        if ended == 'it hangs':
            self.report(root, args, '', 'it hangs', None, {}, err)
        if not code or not tree:
            return None
        remove(self.home / 'index')
        self.git(root, 'read-tree', tree, index=self.home / 'index')
        added = self.added(root, self.home / 'index')
        if self.asks_for_another(root, self.home / 'index'):
            return self.judge_another(root, added, args, (int(code), out, err))
        ruling = self.ruling(root, added)
        # In a rebase there is a new commit before anybody asks.
        if kind != 'rebase -x' and code != '0' and now != before:
            self.blame_guard(root, added, args, 'it refused, and there is a commit', None, said)
        if now != before and code == '0' and self.head(root, 'HEAD^{tree}') != tree:
            self.blame_guard(root, added, args, 'the commit has something that nobody asked about', None, said)
        if ruling is None:
            if not self.leads_out(added):
                self.tell(root, self.source(root, added), ('', ('--workspace',)), is_known=False)
            return int(code)
        if code == '0' and now != before and 'has not confirmed' in err and not self.says_edits:
            self.blame_guard(root, added, args, 'it lets it through, and then nobody has confirmed it', None, said)
        self.judge_guard(root, added, ruling, (int(code), out, err), args)
        return int(code)

    def asks_for_another(self, root, index=None):
        """Whether a commit has a version of the repository inside that is only in the one of another worktree."""
        mode, version = (*self.git(root, 'ls-files', '--stage', 'theirs', index=index)[1].split(), '', '')[:2]
        is_there = exists(root / 'theirs/.git') and mode == '160000'
        return is_there and not self.git(root / 'theirs', 'cat-file', '-e', version)[0]

    def judge_another(self, root, added, args, said):
        """Then nobody can test it, and the guard has to say how to bring that version."""
        if said[0] != 2 or 'git submodule update' not in said[2]:
            self.blame_guard(root, added, args, f'{said[0]}, and not all of this commit is here', None, said)
        return said[0]

    def sure(self, bad, root, args, dir, said, before, marks, source, is_alone):
        """What has to fail, or nothing if that depends on what the tests have left, or on who was told what."""
        now = self.marks_in(root)
        is_provisional = str(said.get('verdict')).startswith('provisional')
        if args[0] in ('test', *VERBS):
            # Plain Cargo does not say to anybody what it has answered. And before anything runs, Cargo may write other
            # versions in its `Cargo.lock`. Then this is about what there is after that.
            is_known = said.get('verdict') != 'unanswered'
            question = dir, tuple(self.for_cargo(root, dir, args))
            for it in (source, self.source(root)):
                self.tell(root, it, question, is_known)
                if str(said.get('verdict')).endswith('_fail'):
                    self.failed.add((root, it[0], question))
        if args[0] in VERBS:
            return bad  # What tests leave is nothing for these.
        if bad is None or self.has_whispers and is_provisional and set(bad) <= WHISPERS:
            return None
        if is_provisional and set(bad) == {UNSAID[0]} and not exists(root / UNSAID[1]):
            return None
        if self.has_more and (args[0] == 'status' or not is_alone) and is_provisional and set(bad) <= {'outside'}:
            # That is what an engine found the last time, or what it is saying to somebody else who has asked before.
            # Nobody says that it is sure.
            return None
        if self.says_edits and bad and set(bad) <= self.left_in(root):
            return None
        if args[0] == 'test':
            if now == marks or set(bad) & set(before) or is_alone and not set(before) & LEFT:
                return bad
            # What was not there has made one fail. Then it was, and `quick` tries again what fails next to others.
        else:
            # Cargo may write other versions in its `Cargo.lock` as soon as it runs.
            seen = [*self.ahead, *((where, it[0]) for where, it in self.told)]
            is_seen = any(there == root and {it for it, _ in files ^ source[0]} <= {'Cargo.lock'}
                          for there, files in seen)
            is_new = is_seen and all(it is None for it in self.told_now(root, source).values())
            if args[0] == 'status' and is_new and said.get('verdict') != 'confirmed_pass':
                # While an answer waits, it says what was known when somebody asked, or when it was answered ahead,
                # although something around the files has changed since. But never that they can commit
                # (`0000-command-line.md`).
                return None
            dir, words = self.question_in(said)
            question = dir, tuple(words)
            if self.says_edits and not bad and (root, source[0], question) in self.failed:
                # What comes while somebody answers ahead counts as what tests leave, also if a person has made it. When
                # it goes, they go by what they were told until they ask again (`verdicts.md`).
                return None
            if self.goes_by_now(root, source, question):
                return bad
        return None if set(bad) <= (LEFT if args[0] == 'test' else LEFT | self.left_in(root)) else bad

    def for_cargo(self, root, dir, args):
        """What Cargo hears of a question, with the paths from where they are."""
        ours = '--json', '--again'
        words = [it.replace(f'{root}/', '../' * len(Path(dir).parts)) for it in args[1:] if it not in ours]
        words = words[2:] if '--engine' in words[:1] else words
        return [args[0], *words] if args[0] in VERBS else words

    def tell_why(self, why):
        name = re.sub(r'[\w./"\'-]*/[\w./"\' -]*|\d+', '…', why)[:150]
        self.answered['why', name] = self.answered.get(('why', name), 0) + 1

    def report(self, root, args, dir, why, bad, said, err):
        """Asks a clean build who is right, and writes down all that helps to understand it."""
        is_asked = args[0] in ('test', *VERBS)
        in_it, asked = (dir, self.for_cargo(root, dir, args)) if is_asked else self.question_in(said)
        if args[0] == 'guard' and bad and set(bad) <= LINTS:
            in_it, asked = '', ['clippy', '-p', 'strict', '--', '-D', 'warnings']
        where = root / in_it
        self.keep(root)
        if asked and asked[0] in VERBS:
            verb, asked = asked[0], asked[1:]
            plain = ['cargo', verb, *asked]
        else:
            # What is for Cargo goes before what is for the tests, and once.
            verb, asked = 'test', asked or ['--workspace']
            plain = ['cargo', 'test', '--no-fail-fast', *(it for it in asked if it != '--no-fail-fast')]
        target = self.folder / 'control'
        remove(target)
        for cell in CELLS:
            if cell.name in LEFT & set(bad or []) and cell.is_good(self, root):
                cell.make(self, root, False)  # As it was before our tests.
        more = {'CARGO_TARGET_DIR': str(target), 'RUSTC_WRAPPER': ''}
        clean, clean_out, clean_err = self.finish(self.start(plain, where, more))
        is_ours = bad is None or (clean == 0) == (not bad)
        who = 'it is right, and chispa is not' if is_ours else 'THE HUNT IS WRONG'
        text = [f'seed {self.seed}, step {self.steps}: {root.name}: chispa {" ".join(args)}: {why}',
                f'a clean build ends with {clean}: {who}',
                '', 'what chispa said:', json.dumps(said, indent=1), err[-3000:], '', 'a clean build:',
                *[it for it in clean_out.split('\n') if 'FAILED' in it or 'panicked' in it][:20], clean_err[-1500:]]
        if is_ours and bad is not None:
            for name, command in [
                    ('status', ['status', '--json']), ('explain', ['explain']), ('wait', ['wait', '--json']),
                    ('once more', [verb, '--json', *asked]), ('again', [verb, '--again', '--json', *asked])]:
                code, out, err = self.finish(self.start([self.options.chispa, *command], where))
                text += ['', f'then {name} ends with {code}:', out[-1500:], err[-1500:]]
        # The first ones say how this project is.
        text += ['', 'steps:', *(self.log if len(self.log) < 90 else [*self.log[:8], '…', *self.log[-80:]])]
        number = len(list(self.options.out.glob('finding-*')))
        kind = 'finding' if is_ours else 'mistake-of-the-hunt'
        (self.options.out / f'{kind}-{self.seed}-{number}.txt').write_text('\n'.join(text))
        print(f'{kind}: ' + '\n'.join(text[:2]), flush=True)
        raise Wrong(f'{"" if is_ours else "hunt: "}{args[0]}: {bad or why}')

    def keep(self, root):
        """Keeps what there is in a worktree and in our folders, before the next command changes it. Whoever looks for
        the cause finds there which program is the wrong one, and who made it."""
        places = [os.path.relpath(it, self.folder) for it in (root, self.home)]
        words = '--exclude=target/debug', '--exclude=shadow*', '--exclude=*.o'
        file = self.options.out / f'state-{self.seed}-{self.steps}.tar.gz'
        subprocess.run(['tar', '-czf', file, *words, '-C', self.folder, *places], capture_output=True)

    def stop_halfway(self, root):
        """Somebody ends the command, or edits while it runs. Only what comes later matters."""
        dice = self.dice
        dir, args, _ = self.question(root)
        source = self.source(root)
        child = self.start([self.options.chispa, 'test', *self.typed(root, dir, args)], root / dir)
        time.sleep(dice.random() ** 2 * 3)
        what = dice.choice(['kill', 'interrupt', 'come and go', 'come and go', 'change'])
        cell = dice.choice([it for it in self.cells if it in TYPED or it.name in WHISPERS])
        around = [it for it in self.cells if isinstance(it, Word) and it.path and it.ignored
                  and it.name not in self.left_in(root)]
        if what in ('kill', 'interrupt'):
            try:
                if what == 'kill':
                    os.kill(child.pid, signal.SIGKILL)
                else:
                    os.killpg(child.pid, signal.SIGINT)
            except (ProcessLookupError, PermissionError):
                pass  # It has ended already.
        elif what == 'change':
            if around:
                cell = dice.choice(around)
                self.came.add((root, cell.name))
                good = dice.random() < .5
                what = f'{cell.name} is {"good" if good else "evil"} from then on ({cell.make(self, root, good)})'
        elif exists(cell.place(root)):
            good = cell.is_good(self, root)
            ways = [cell.make(self, root, not good)]
            time.sleep(dice.random() ** 2)
            ways.append(cell.make(self, root, good))
            what = f'{cell.name} is {"evil" if good else "good"} for a moment ({", ".join(ways)})'
        code, _, _ = self.finish(child)
        self.notice(root)
        # Nobody knows whether they were told anything, or about which of the two.
        for it in (source, self.source(root)):
            self.tell(root, it, (dir, tuple(args)), is_known=False)
        self.say(f'{root.name}{"/" + dir if dir else ""}: test {" ".join(args)}: {what}: {code}')

    def hunt(self, until, most):
        for self.steps in range(most):
            if time.time() > until or self.is_over:
                break
            root = self.dice.choice(self.trees)
            for _ in range(self.dice.choice([1, 1, 1, 2, 3])):
                self.disturb(root)
            if self.dice.random() < .5:
                self.judge(root, ['status', '--json'])
            if self.dice.random() < self.options.halfway and 'halfway' not in self.without:
                self.stop_halfway(root)
            if self.dice.random() < .08 and 'meanwhile' not in self.without:
                self.ask_meanwhile(root)
            else:
                self.ask(root)
            if self.dice.random() < .3:
                self.judge(root, ['wait', '--json'])
            if self.dice.random() < .15 and 'guard' not in self.without:
                self.commit_it(root)
            if self.dice.random() < self.options.builds and 'builds' not in self.without:
                self.ask_to_build(root)
            if self.dice.random() < self.options.commits and self.kinds:
                self.commit_for_real(root)


def work(number, options, until, found, totals, lock):
    """One lane after another, each with a seed of its own."""
    seed = options.seed + number
    while time.time() < until:
        lane = None
        try:
            with lock:
                known = {name for name, times in found.items() if times >= 2}
            if all(it.name in options.without | known for it in TYPED):
                break
            own = argparse.Namespace(**{**vars(options), 'without': options.without | known})
            lane = Lane(seed, own)
            lane.steps = 0
            lane.hunt(until, options.steps)
        except Wrong as wrong:
            with lock:
                totals['wrong'] += not str(wrong).startswith('hunt: ')
                for name in re.findall(r"'([^']*)'", str(wrong)) or [str(wrong)]:
                    found[name] = found.get(name, 0) + 1
        except Exception as error:
            print(f'seed {seed}: the hunt fails: {type(error).__name__}: {error}', flush=True)
            (options.out / f'hunt-{seed}.txt').write_text(traceback.format_exc())
            with lock:
                found[f'hunt: {type(error).__name__}'] = found.get(f'hunt: {type(error).__name__}', 0) + 1
        if lane:
            with lock:
                for name, times in lane.answered.items():
                    totals[name] = totals.get(name, 0) + times
                totals['steps'] = totals.get('steps', 0) + lane.steps
                totals['compared'] += lane.compared
            # Whoever works behind for it sees that its home is gone, and ends.
            shutil.rmtree(lane.folder, ignore_errors=True)
            shutil.rmtree(lane.folder, ignore_errors=True)
        seed += options.lanes


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('chispa', type=lambda it: Path(it).resolve())
    parser.add_argument('--seed', type=int, default=1)
    parser.add_argument('--minutes', type=float, default=20)
    parser.add_argument('--lanes', type=int, default=4)
    parser.add_argument('--steps', type=int, default=150, help='in each project')
    parser.add_argument('--without', type=lambda it: set(filter(None, it.split(','))), default=set())
    parser.add_argument('--ahead', type=float, default=.25, help='in how many projects `chispa ahead` runs, of 1')
    parser.add_argument('--whispers', type=float, default=.3,
                        help='in how many of the others there are files that only a macro reads, of 1')
    parser.add_argument('--more', type=float, default=.1,
                        help='in how many of those without `chispa ahead` nobody can look at all that is there, of 1')
    parser.add_argument('--order', type=float, default=.1,
                        help='in how many projects a test needs another one, and those of others disturb it, of 1')
    parser.add_argument('--commits', type=float, default=.15,
                        help='after how many of the steps somebody commits with the guard as a hook, of 1')
    parser.add_argument('--halfway', type=float, default=.08,
                        help='in how many of the steps somebody ends a command, or edits while it runs, of 1')
    parser.add_argument('--builds', type=float, default=.15,
                        help='after how many of the steps somebody asks for a build, a check or Clippy, of 1')
    parser.add_argument('--folder', type=lambda it: Path(it).resolve(), help='where the projects are, for a while')
    parser.add_argument('--out', type=lambda it: Path(it).resolve(), default=Path('reports/answers').resolve())
    options = parser.parse_args()
    options.out.mkdir(parents=True, exist_ok=True)
    # Not in this repository: Cargo would find our configuration there.
    options.folder = options.folder or Path(tempfile.mkdtemp(prefix='hunt-')).resolve()
    options.folder.mkdir(parents=True, exist_ok=True)
    options.named = NAMED if takes_short_names() else [it for it in NAMED if not it[1][0].startswith('-m')]
    until, found, totals, lock = time.time() + options.minutes * 60, {}, {'compared': 0, 'wrong': 0}, threading.Lock()
    shared = options, until, found, totals, lock
    lanes = [threading.Thread(target=work, args=(it, *shared)) for it in range(options.lanes)]
    for lane in lanes:
        lane.start()
    for lane in lanes:
        lane.join()
    for name, times in sorted(totals.items(), key=str):
        print(f'{times:6} {name if isinstance(name, str) else ": ".join(name)}')
    print(f"{totals['compared']} comparisons, {totals['wrong']} wrong.")
    print('wrong:', json.dumps(found, indent=1, ensure_ascii=False) if found else 'nothing')
    sys.exit(1 if found else 0)


if __name__ == '__main__':
    main()
