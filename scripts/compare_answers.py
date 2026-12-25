#!/usr/bin/env python3
"""Looks for wrong answers of `chispa test`, with edits and commands by chance. Standard library only.

chispa-referee puts our shared cache in front of plain Cargo and never asks `chispa test`. hunt_answers.py does, and reads from
the disk whether everything should pass, so it is quick and looks at many more kinds of files, and at the guard. This one runs
`cargo test` with the same words. So it also sees which tests fail and how many ran, with the filters, features and profiles
that people type, and what is wrong if only a part is built first.

We put eight old mistakes back on 25 December 2026, on a machine of GitHub with Linux, and hunted each for some minutes. It
found five: a part that is built first, a module with two files, sources with older dates, an edit that puts the date back, and
what Git ignores. It did not find three in 13 minutes each: a folder with nothing in it, warnings that somebody refuses, and
Ctrl-C while we ask Git. The tests of `chispa` look at those.

    scripts/hunt.sh build                               compiles Chispa, also for what comes next
    scripts/hunt.sh compare 40 20261224                 for 40 minutes, with this seed
    scripts/compare_answers.py SEED [--minutes N] [--workers N] [--parts SHARE]
    scripts/compare_answers.py SEED --worker N --only 3,9,17                those steps of that worker, and nothing else

Each worker has a small workspace in two worktrees, and does something there in each step: some edits, and a question to
`chispa test` that plain `cargo test` gets too, with a target directory of its own. What has to be the same is how it ends,
which tests fail and how many ran. If it is not, Cargo is asked once more from nothing, because Cargo goes by dates and can be
wrong. Then only Cargo was, and that is counted and is no failure. Now and then somebody waits for stock Rust, edits while it
compiles or runs, asks two things at once, or kills a command halfway.

What a step does only depends on the seed, the worker and its number, so any of them can be repeated without the others. If
something is wrong, it looks for few steps that end in the same way, says the command that repeats them, and ends with 1.
"""
import argparse, collections, json, os, random, re, shutil, signal, subprocess, sys, tempfile, threading, time, traceback
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GIT = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]
KNOB = re.compile(r"(/\*(\w+)\*/ )(\d+)")
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; ")
MOST = 6  # reports of each kind of trouble
PATIENCE = 100  # seconds to look for fewer steps, for the first trouble of each kind
STARTED, LOCK, COUNTS, FOUND = time.time(), threading.Lock(), collections.Counter(), collections.Counter()


def package(name, more=""):
    return f'[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2024"\n{more}'


# A number after a comment is a knob: the tests want it below four, so four breaks something. Each file that is read is read
# in another way. `native` has some C code, and there are two libraries between it and the program that has it inside.
FILES = {
    ".gitignore": "/target\n*.log\nlocal.env\n",
    "Cargo.toml": '[workspace]\nmembers = ["low", "mid", "top", "native", "near", "far"]\nresolver = "3"\n',
    "shared/note.txt": "1\n",
    "low/Cargo.toml": package("low", """build = "build.rs"

[features]
default = ["usual"]
usual = []
extra = []

[dev-dependencies]
mid.path = "../mid"
"""),
    "low/data/gen.txt": "1\n",
    "low/data/run.txt": "1\n",
    "low/build.rs": """fn main() {
    println!("cargo::rerun-if-changed=data/gen.txt\\ncargo::rerun-if-env-changed=GEN");
    let made = std::env::var("GEN").unwrap_or_else(|_| std::fs::read_to_string("data/gen.txt").unwrap());
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("made.rs"), format!("pub const MADE: u32 = {};", made.trim())).unwrap();
    std::fs::write(out.join("made.txt"), made).unwrap();
}
""",
    "low/src/lib.rs": """mod inner;
include!(concat!(env!("OUT_DIR"), "/made.rs"));

/// ```
/// assert!(low::base() < 4);
/// ```
///
/// ```should_panic
/// assert!(low::base() > 100);
/// ```
pub fn base() -> u32 {
    /*base*/ 1
}

#[cfg(feature = "extra")]
pub fn extra() -> u32 {
    /*extra*/ 1
}

//MARK

#[cfg(test)]
mod tests {
    #[test]
    fn base_is_small() {
        assert!(super::base() < 4);
    }

    #[test]
    fn inner_is_small() {
        assert!(super::inner::deep() < 4);
    }

    #[test]
    fn made_is_small() {
        assert!(super::MADE < 4);
    }

    #[test]
    #[ignore = "slow"]
    fn slow_one() {
        assert!(super::base() < 3);
    }

    #[test]
    #[should_panic(expected = "assertion")]
    fn panics() {
        assert!(super::base() > 3);
    }

    #[test]
    #[cfg(feature = "extra")]
    fn extra_is_small() {
        assert!(super::extra() < 4);
    }
}
""",
    "low/src/inner.rs": "#[cfg_attr(not(test), expect(dead_code))]\npub fn deep() -> u32 {\n    /*deep*/ 2\n}\n",
    "low/tests/run.rs": """fn number(path: &str) -> u32 {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    std::fs::read_to_string(path).map_or(0, |it| it.trim().parse().unwrap())
}

#[test]
fn reads_its_data() {
    assert!(number("data/run.txt") < 4);
}

#[test]
fn reads_what_all_share() {
    assert!(number("../shared/note.txt") < 4);
}

#[test]
fn reads_what_git_ignores() {
    assert!(number("local.env") < 4);
}

#[test]
fn reads_what_the_script_left() {
    assert!(number(concat!(env!("OUT_DIR"), "/made.txt")) < 4);
}

#[test]
fn reads_what_a_link_leads_to() {
    assert!(number("data/link.txt") < 4);
}

#[test]
fn reads_what_there_is_in_a_folder() {
    assert!(std::fs::read_dir("data").unwrap().count() < 4);
}

#[test]
fn reads_variables() {
    assert_ne!(std::env::var("FLAVOUR").as_deref(), Ok("bad"));
    assert_ne!(std::env::var("CONFIGURED").as_deref(), Ok("4"));
    assert_ne!(option_env!("TASTE"), Some("bad"));
}

#[test]
fn leaves_something() {
    use std::io::Write;
    let mut log = std::fs::File::options().append(true).create(true).open("always.log").unwrap();
    writeln!(log, "again").unwrap();
    if !std::fs::exists("left.log").unwrap() {
        std::fs::write("left.log", "1").unwrap();
    }
    assert!(number("left.log") < 4);
}

#[test]
#[cfg(other)]
fn of_other_flags() {
    assert!(low::base() < 3);
}
""",
    "low/tests/above.rs": "#[test]\nfn above_is_small() {\n    assert!(mid::sum() < 8);\n}\n",
    "mid/Cargo.toml": package("mid", """
[features]
more = ["low/extra"]

[dependencies]
low.path = "../low"

[[example]]
name = "shows"
test = true
"""),
    "mid/src/lib.rs": """/// ```
/// assert!(mid::sum() < 8);
/// ```
pub fn sum() -> u32 {
    low::base() + /*mid*/ 1
}

//MARK

#[test]
fn sum_is_small() {
    assert!(sum() < 7);
}

#[test]
#[cfg(feature = "more")]
fn more_is_small() {
    assert!(low::extra() < 4);
}
""",
    "mid/tests/usual.rs": "#[test]\nfn sum_is_not_large() {\n    assert!(mid::sum() < 8);\n}\n",
    "mid/examples/shows.rs": "fn main() {}\n\n#[test]\nfn of_an_example() {\n    assert!(mid::sum() < 7);\n}\n",
    "top/Cargo.toml": package("top", '\n[dependencies]\nmid.path = "../mid"\nfar.path = "../far"\n'),
    "top/src/main.rs": """fn main() {
    println!("{}", mid::sum() + count());
}

fn count() -> u32 {
    /*count*/ 2
}

//MARK

#[test]
fn counts() {
    assert!(count() < 4);
}
""",
    "top/tests/runs.rs": """#[test]
fn the_program_says_little() {
    let said = std::process::Command::new(env!("CARGO_BIN_EXE_top")).output().unwrap();
    let said: u32 = String::from_utf8(said.stdout).unwrap().trim().parse().unwrap();
    assert!(said < 10, "{said}");
}

#[test]
fn what_c_says_is_odd() {
    assert_eq!(far::number() % 2, 1);
}
""",
    "native/Cargo.toml": package("native", 'build = "build.rs"\n'),
    "native/number.c": "unsigned number_of_c(void) { return 1; }\n",
    "native/build.rs": """use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=number.c");
    let out = std::env::var("OUT_DIR").unwrap();
    let (object, library) = (format!("{out}/number.o"), format!("{out}/libnumber.a"));
    let _ = std::fs::remove_file(&library);
    assert!(Command::new("cc").args(["-c", "number.c", "-o", &object]).status().unwrap().success());
    assert!(Command::new("ar").args(["crs", &library, &object]).status().unwrap().success());
    println!("cargo::rustc-link-search=native={out}\\ncargo::rustc-link-lib=static=number");
}
""",
    "native/src/lib.rs": """unsafe extern "C" {
    safe fn number_of_c() -> u32;
}

pub fn number() -> u32 {
    number_of_c()
}

#[test]
fn c_is_odd() {
    assert_eq!(number() % 2, 1);
}
""",
    "near/Cargo.toml": package("near", '\n[dependencies]\nnative.path = "../native"\n'),
    "near/src/lib.rs": "pub fn number() -> u32 {\n    native::number()\n}\n",
    "far/Cargo.toml": package("far", '\n[dependencies]\nnear.path = "../near"\n'),
    "far/src/lib.rs": "pub fn number() -> u32 {\n    near::number()\n}\n",
}
# What is there at times. Without a text it is a folder with nothing in it, which Git does not know.
SOMETIMES = {
    "low/tests/more.rs": "#[test]\nfn is_new() {\n    assert!(low::base() < 4);\n}\n",
    "mid/src/bin/tool.rs": "fn main() {}\n\n#[test]\nfn of_a_tool() {\n    assert!(mid::sum() < 7);\n}\n",
    "low/src/fresh.rs": "#[test]\nfn of_a_new_module() {\n    assert!(super::base() < 4);\n}\n",
    "low/data/more.txt": "", "low/data/empty": None,
}
BROKEN = 'fn broken() -> u32 { "text" }'
# Only `low` can have that file, and only at times.
MODULE = "mod fresh;"
MARKS = ["", "#[allow(dead_code)]\nfn nothing() {}", "fn unused_one() {}", "fn unused_two() {}", BROKEN, MODULE, MODULE,
         "#[test]\nfn of_a_mark() {}", '#[test]\nfn of_a_mark() { panic!("it has a mark") }',
         '#[test]\n#[ignore]\nfn of_a_mark() { panic!("nobody asked") }']
VARIABLES = {
    "FLAVOUR": ["good", "bad", None], "TASTE": ["good", "bad", None], "GEN": ["2", "4", None],
    "NOBODY_READS_IT": ["1", "2", None], "CARGO_BUILD_WARNINGS": ["deny", "allow", None, None],
    "RUSTFLAGS": ["--cfg other", None, None], "CARGO_PROFILE_TEST_OPT_LEVEL": ["1", None, None],
}
CONFIGURATIONS = ['[env]\nCONFIGURED = "1"\n', '[env]\nCONFIGURED = "4"\n', '[build]\nrustflags = ["--cfg", "other"]\n',
                  '[build]\nwarnings = "deny"\n', '[alias]\nt = "test"\n', None, None]
# In which file, what is replaced, and by what.
MANIFESTS = [
    ("low/Cargo.toml", r"default = .*", ["default = []", 'default = ["usual"]', 'default = ["usual", "extra"]']),
    ("Cargo.toml", r'(?<=resolver = "3"\n)(?s:.*)',
     ["", "\n[profile.test]\nopt-level = 1\n", "\n[profile.dev.package.low]\nopt-level = 1\n"]),
    ("mid/Cargo.toml", r"(?s)\n(\[lib\]\n.*?\n)?\n?\[features\]",
     ["\n[features]", "\n[lib]\ndoctest = false\n\n[features]", "\n[lib]\ntest = false\n\n[features]"]),
    ("top/Cargo.toml", r'edition = "\d+"', ['edition = "2021"', 'edition = "2024"']),
]
# One word of each line goes into a question, and most of the times nothing.
WHICH = ["--lib", "--bins", "--tests", "--test run", "--test usual", "--test *", "--examples", "--all-targets", "--doc",
         "--bin top", "--lib --test run"]
HOW = ["--features extra", "--features mid/more", "--all-features", "--no-default-features", "--release", "-q", "-v",
       "--locked", "-j 1"]
NAMES = ["small", "reads", "tests::base_is_small", "nothing"]
TESTS = ["--ignored", "--include-ignored", "--exact tests::base_is_small", "--skip reads", "--nocapture --test-threads=1", "-q",
         "small of_", "--show-output"]


class Said:
    """What a command has said, whoever it was."""

    def __init__(self, code, out, err):
        self.code, self.err, self.answer = code, err, None
        for line in out.split("\n"):
            if line.startswith('{"schema"'):
                try:
                    self.answer = json.loads(line)
                except ValueError:
                    pass
        self.verdict = self.answer["verdict"] if self.answer else None
        self.failed, self.ran, block = [], 0, None
        for line in out.split("\n"):
            if line == "failures:":
                block = []
            elif block is not None and line.startswith("    "):
                block.append(line.strip())
            elif it := RESULT.match(line):
                self.failed, self.ran, block = self.failed + (block or []), self.ran + int(it[1]) + int(it[2]), None
        self.failed.sort()


class Person:
    """Somebody who does things by chance in a project of their own, with a home for Chispa of their own."""

    def __init__(self, options, at, name="hunt"):
        self.options, self.at, self.env, self.step, self.commits = options, at, {}, 0, 0
        self.lines, self.wrong = [], []
        self.home = options.place / f"{name}-{at}"
        shutil.rmtree(self.home, ignore_errors=True)
        (self.home / "tmp").mkdir(parents=True)
        self.root = self.home / "project"
        for path, text in FILES.items():
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).write_text(text)
        (self.root / "low/data/link.txt").symlink_to("run.txt")
        self.git("init", "-q", "-b", "main")
        self.commit()
        self.git("worktree", "add", "-q", "-b", "other", str(self.home / "other"))
        self.places = [self.root, self.home / "other"]

    def leave(self):
        subprocess.run(["pkill", "-9", "-f", f"{self.home}/"])
        shutil.rmtree(self.home, ignore_errors=True)

    # ---- commands

    def git(self, *args):
        done = subprocess.run([*GIT, *args], cwd=self.root, capture_output=True, text=True)
        assert done.returncode == 0, f"git {args}: {done.stdout}{done.stderr}"
        return done.stdout

    def commit(self):
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "test")
        self.git("tag", f"c{self.commits}")
        self.commits += 1

    def start(self, words, cwd="", more=None):
        env = {k: v for k, v in os.environ.items() if not k.startswith(("CHISPA", "CARGO_", "RUSTC", "RUSTFLAGS", "RUSTUP_T"))}
        env |= {"CARGO_HOME": os.environ.get("CARGO_HOME") or str(Path.home() / ".cargo"), "CARGO_NET_OFFLINE": "true",
                "CARGO_TERM_COLOR": "never", "CHISPA_HOME": str(self.home / "chispa"), "CHISPA_UPDATE": "off",
                "TMPDIR": str(self.home / "tmp"), **self.env, **(more or {})}
        env = {k: v for k, v in env.items() if v is not None}
        return subprocess.Popen(words, cwd=self.root / cwd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, text=True, errors="replace", start_new_session=True)

    def end(self, process, what):
        try:
            out, err = process.communicate(timeout=600)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            out, err = process.communicate()
            self.is_wrong(f"it hangs: {what}")
        with_variables = " ".join([*(f"{k}={v!r}" for k, v in self.env.items() if v is not None), what])
        self.lines.append(f"$ {with_variables}   -> {process.returncode}\n{indent(out)}{indent(err)}")
        return Said(process.returncode, out, err)

    def ask(self, words, cwd=""):
        """`chispa` wants its own words before those for the test programs."""
        at = words.index("--") if "--" in words else len(words)
        return [str(self.options.program), *words[:at], "--json", *words[at:]], cwd

    def chispa(self, *words, cwd=""):
        return self.end(self.start(*self.ask(words, cwd)), f"chispa {' '.join(words)} (in {self.root.name}/{cwd})")

    def cargo(self, words, cwd="", place=None):
        COUNTS["questions to Cargo"] += 1
        place = place or self.home / f"stock-{self.root.name}"
        process = self.start(["cargo", *words], cwd, {"CARGO_TARGET_DIR": str(place)})
        return self.end(process, f"cargo {' '.join(words)} (in {self.root.name}/{cwd}, for {place.name})")

    def cargo_from_nothing(self, words, cwd=""):
        place = self.home / "nothing"
        shutil.rmtree(place, ignore_errors=True)
        return self.cargo(words, cwd, place)

    def forget_stock(self):
        """Cargo goes by dates, so if somebody plays with those it has to begin again."""
        shutil.rmtree(self.home / f"stock-{self.root.name}", ignore_errors=True)

    def note(self, what):
        self.lines.append(f"---- {what}")

    def is_wrong(self, what):
        self.wrong.append(what)
        self.lines.append(f"!!!! {what}")

    # ---- edits

    def number(self):
        return self.random.choice([1, 2, 3, 4, 4])

    def files(self, kind):
        found = [it for it in sorted(self.root.glob("*/*/**/*.rs")) if it.relative_to(self.root).parts[0] != "target"]
        return [it for it in found if kind in it.read_text()]

    def edit(self):
        kind = self.random.choice(["knob", "older", "ignored", "variable", "mark", "sometimes", "kept"] * 3
                                  + ["data", "module", "manifest", "configuration", "copy", "git"] * 2
                                  + ["link", "target", "commit"])
        getattr(self, f"edit_{kind}")()

    def put(self, path, text):
        """As one editor or another does."""
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        self.note(f"{path.relative_to(self.root)} is written{f': {text.strip()}' if len(text) < 100 else ''}")
        if self.random.random() < 0.4:
            path.with_name(path.name + "~").write_text(text)
            os.replace(path.with_name(path.name + "~"), path)
        else:
            path.write_text(text)

    def comes_or_goes(self, path, text):
        path = self.root / path
        if not path.exists():
            self.put(path, text) if text is not None else path.mkdir()
        elif path.is_dir():
            path.rmdir()
        else:
            path.unlink()
        self.note(f"{path.relative_to(self.root)} is {'there' if path.exists() else 'gone'}")

    def turned(self, number):
        """A file with a knob, and its text with another number there."""
        path = self.random.choice(self.files("*/ "))
        text = path.read_text()
        name = self.random.choice(KNOB.findall(text))[1]
        self.note(f"{name} = {number}")
        return path, KNOB.sub(lambda it: f"{it[1]}{number}" if it[2] == name else it[0], text)

    def edit_knob(self):
        self.put(*self.turned(self.number()))

    def edit_older(self):
        """An edit that leaves the date of before, or an older one."""
        path, text = self.turned(self.number())
        was, less = path.stat(), self.random.choice([0, 0, 10**7, 10**9, 3600 * 10**9])
        path.write_text(text)
        os.utime(path, ns=(was.st_atime_ns, was.st_mtime_ns - less))
        self.note(f"{path.relative_to(self.root)} keeps its date, less {less / 1e9} s")
        self.forget_stock()

    def edit_data(self):
        self.put(self.random.choice(["low/data/gen.txt", "low/data/run.txt", "shared/note.txt"]), f"{self.number()}\n")

    def edit_ignored(self):
        self.put(self.random.choice(["low/local.env", "low/always.log", "low/left.log"]), f"{self.number()}\n")

    def edit_variable(self):
        name, values = self.random.choice(sorted(VARIABLES.items()))
        self.env[name] = self.random.choice(values)
        self.note(f"{name} = {self.env[name]}")

    def edit_mark(self):
        path, mark = self.random.choice(self.files("//MARK")), self.random.choice(MARKS)
        new = f"//MARK\n{mark}\n\n" if mark else "//MARK\n\n"
        self.put(path, re.sub(r"//MARK\n(.+\n)*\n", lambda _: new, path.read_text()))
        self.note(f"it has the mark {mark!r}")

    def edit_sometimes(self):
        self.comes_or_goes(*self.random.choice(sorted(SOMETIMES.items())))

    def edit_manifest(self):
        path, old, new = self.random.choice(MANIFESTS)
        new = self.random.choice(new)
        self.put(path, re.sub(old, lambda _: new, (self.root / path).read_text(), count=1))
        self.note(f"it says {new!r}")

    def edit_configuration(self):
        text = self.random.choice(CONFIGURATIONS)
        if text or (self.root / ".cargo/config.toml").exists():
            self.comes_or_goes(".cargo/config.toml", None) if text is None else self.put(".cargo/config.toml", text)

    def edit_link(self):
        link, to = self.root / "low/data/link.txt", self.random.choice(["run.txt", "gen.txt", "../../shared/note.txt", "nowhere"])
        self.note(f"the link goes to {to}")
        link.unlink(missing_ok=True)
        link.symlink_to(to)

    def edit_module(self):
        """The other place where a module can be. If there is one in each, that does not compile, and Cargo does not see it."""
        places = [self.root / "low/src/inner.rs", self.root / "low/src/inner/mod.rs"]
        old, new = places if places[0].exists() else places[::-1]
        new.parent.mkdir(exist_ok=True)
        if self.random.random() < 0.5:
            self.note(f"{new.relative_to(self.root)} is there too")
            shutil.copy(old, new)
            self.forget_stock()
        else:
            self.note(f"{old.relative_to(self.root)} is {new.relative_to(self.root)} now")
            os.replace(old, new)

    def edit_kept(self):
        """A whole folder that somebody keeps, and moves back to its place. What is in it has both of its dates from before."""
        kept, away = self.home / "kept" / self.root.name, self.home / "away"
        folder = self.random.choice(["low/src", "low/tests", "low/data", "mid/src", "top/src"])
        if (kept / folder).exists():
            self.note(f"the folder {folder} is moved back")
            shutil.rmtree(away, ignore_errors=True)
            os.rename(self.root / folder, away)
            os.rename(kept / folder, self.root / folder)
            self.forget_stock()
        else:
            self.note(f"there is a copy of the folder {folder} now")
            shutil.copytree(self.root / folder, kept / folder, symlinks=True)

    def edit_copy(self):
        """This worktree gets the source of the other one, with the dates that it had there or without."""
        here, there = self.root, next(it for it in self.places if it != self.root)
        copy = self.random.choice([shutil.copy, shutil.copy2])
        self.note(f"what is in {there.name} is here too, by {copy.__name__}")
        for path in (set(self.listed(here)) | set(self.listed(there))):
            old, new = there / path, here / path
            if os.path.lexists(old) and os.path.lexists(new) and same(old, new):
                continue
            new.unlink(missing_ok=True)
            if os.path.lexists(old):
                new.parent.mkdir(parents=True, exist_ok=True)
                copy(old, new, follow_symlinks=False)
        self.forget_stock()

    def listed(self, place):
        said = self.git("-C", str(place), "ls-files", "-co", "--exclude-standard")
        return [it for it in said.split("\n") if it]

    def edit_target(self):
        what = self.random.choice(["target/chispa", "target", "target/chispa/debug/build", "target/chispa/debug/incremental"])
        self.note(f"{what} goes away")
        shutil.rmtree(self.root / what, ignore_errors=True)

    def edit_commit(self):
        self.note(f"commit c{self.commits}")
        self.commit()

    def edit_git(self):
        where = f"c{self.random.randrange(self.commits)}"
        way = self.random.choice(["checkout", "stash", "stash and pop"])
        self.note(f"git {way} {where if way == 'checkout' else ''}")
        if way == "checkout":
            return self.git("checkout", "-q", "-f", "--detach", where)
        self.git("stash", "-q", "-u")
        if way == "stash and pop" and self.git("stash", "list"):
            self.git("stash", "pop", "-q")
        else:
            self.git("stash", "clear")

    def mend(self):
        """All that breaks something. What fails already hides what should fail next, so it does not stay for long."""
        for path in self.files(""):
            text = path.read_text()
            new = text.replace(BROKEN, "").replace(MODULE, "").replace("panic!", "let _ = format!")
            new = KNOB.sub(lambda it: f"{it[1]}{min(int(it[3]), 3)}", new)
            if new != text:
                path.write_text(new)
        for path in ["low/data/gen.txt", "low/data/run.txt", "shared/note.txt", "low/local.env", "low/left.log"]:
            if (self.root / path).exists() and (self.root / path).read_text() == "4\n":
                (self.root / path).write_text("1\n")
        if (self.root / "low/src/inner.rs").exists():
            (self.root / "low/src/inner/mod.rs").unlink(missing_ok=True)
        (self.root / "low/data/more.txt").unlink(missing_ok=True)
        if (self.root / "low/data/empty").exists():
            (self.root / "low/data/empty").rmdir()
        self.env = {k: v for k, v in self.env.items() if v not in ("bad", "4", "deny")}
        self.note("everything is mended")

    # ---- questions

    def question(self, step=None):
        """The one of this step. Most of the times somebody has asked it just before."""
        step = self.step if step is None else step
        r = random.Random(f"{self.options.seed}/{self.at}/{step}/question")
        if step > 1 and r.random() < 0.6:
            words, cwd = self.question(step - 1)
            # Coding agents ask for one test after another, and nothing else is different.
            return (self.with_filter(r, words) if r.random() < 0.4 else words), cwd
        cwd, words, pick = r.choice(["", "", "", "low", "low/src", "mid", "shared"]), ["test"], r.random()
        if pick < 0.35:
            for name in r.sample(["low", "mid", "top"], k=r.choice([1, 1, 2])):
                # Now and then as `cargo metadata` calls it.
                words += ["-p", f"path+file://{self.root}/{name}#0.1.0" if r.random() < 0.1 else name]
        elif pick < 0.6:
            words += ["--workspace", *(["--exclude", r.choice(["low", "mid", "top"])] if r.random() < 0.3 else [])]
        words += r.choice(WHICH).split() if r.random() < 0.4 else []
        words += r.choice(HOW).split() if r.random() < 0.3 else []
        words += ["--no-fail-fast"] if r.random() < 0.6 else []
        return self.with_filter(r, words, 0.1, 0.3), cwd

    def with_filter(self, r, words, name=0.5, more=0.5):
        """The same words for Cargo, and how often there is a name before `--` and something after it."""
        words = [it for it in (words[:words.index("--")] if "--" in words else words) if it not in NAMES]
        words += [r.choice(NAMES)] if r.random() < name else []
        # The `-q` of Cargo reaches the test programs too, and they refuse two. Ours does not.
        tests = [it for it in TESTS if it != "-q" or "-q" not in words]
        return words + (["--", *r.choice(tests).split()] if r.random() < more else [])

    def judge(self, ours, words, cwd="", when="", theirs=None):
        """Compares with Cargo, which has answered already or is asked now."""
        COUNTS["compared"] += 1
        COUNTS[ours.verdict] += 1
        name = f"`{' '.join(words)}`{f' in {cwd}' if cwd else ''}{when}"
        if ours.answer is None:
            return self.is_wrong(f"{name}: no answer, and it ends with {ours.code}")
        COUNTS["tests"] += ours.answer["tests"]["ran"]
        for alarm in ours.answer.get("alarms") or []:
            about = " ".join(alarm["command"]["args"])
            self.is_wrong(f"{name}: an alarm: {alarm['verdict']} about `{about}`: {alarm.get('why')}")
        wrong = differences(ours, theirs or self.cargo(words, cwd), words)
        if wrong and ours.verdict != "contradicted":
            again = differences(ours, self.cargo_from_nothing(words, cwd), words)
            if not again:
                COUNTS["only plain Cargo was wrong"] += 1
                self.note(f"only plain Cargo was wrong: {wrong}")
                self.forget_stock()
            wrong = again
        for it in wrong:
            self.is_wrong(f"{name}: {it}")

    def ask_once(self):
        words, cwd = self.question()
        # What stock Rust says in front is believed in all the worktrees.
        again = self.random.choice([[]] * 17 + [["--again"]] * 2 + [["--engine", "stock"]])
        self.judge(self.chispa("test", *again, *words[1:], cwd=cwd), words, cwd)

    def wait_for_stock(self, when=""):
        said = self.chispa("wait")
        if said.verdict == "unanswered":
            # Nobody has asked since the last edit, or Cargo has refused to do that.
            return None if said.code == 2 else self.is_wrong(f"`wait` says unanswered and ends with {said.code}")
        if not (said.verdict or "").startswith("confirmed_"):
            self.is_wrong(f"`wait`{when} says {said.verdict}, and ends with {said.code}")
        if said.answer:
            # It has the worst news about this source, which can be those of a command from before. Cargo begins from nothing,
            # because this is the answer that people commit with.
            command = said.answer["command"]
            theirs = self.cargo_from_nothing(command["args"], command["dir"])
            self.judge(said, command["args"], command["dir"], f"{when} after `wait`", theirs)

    # ---- several things at once

    def edit_meanwhile(self):
        """An edit, or one there and back, at any moment while it compiles or runs."""
        r, (words, cwd) = self.random, self.question()
        process = self.start(*self.ask(["test", *(["--again"] if r.random() < 0.3 else []), *words[1:]], cwd))
        time.sleep(r.random() * r.choice([0.1, 0.4, 0.8, 2]))
        if r.random() < 0.5:
            path, text = self.turned(4)
            was, before = path.read_text(), path.stat()
            path.write_text(text)
            time.sleep(r.random() * r.choice([0.05, 0.4, 1]))
            path.write_text(was)
            if r.random() < 0.5:
                os.utime(path, ns=(before.st_atime_ns, before.st_mtime_ns))
            self.note("and back to what it was")
        else:
            r.choice([self.edit_knob, self.edit_data, self.edit_mark])()
        said = self.end(process, f"chispa {' '.join(words)} (with an edit meanwhile)")
        now = self.chispa("status", cwd=cwd).answer or {}
        is_about_now = said.answer and said.answer.get("snapshot") == now.get("snapshot") and now["verdict"] != "superseded"
        if is_about_now and said.verdict != "unanswered":
            self.judge(said, words, cwd, ", edited while it ran")
        self.judge(self.chispa(*words, cwd=cwd), words, cwd, " after an edit while it ran")

    def two_at_once(self):
        """In the same worktree, or one in each."""
        here, both = self.root, []
        for self.root, step in ((here, self.step), (self.random.choice(self.places), -self.step)):
            words, cwd = self.question(step)
            # The other one may write the lock file a moment later.
            words = [it for it in words if it != "--locked"]
            both.append((self.root, words, cwd, self.start(*self.ask(words, cwd))))
        both = [(*it[:3], self.end(it[3], f"chispa {' '.join(it[1])} (one of two, in {it[0].name})")) for it in both]
        for self.root, words, cwd, said in both:
            self.judge(said, words, cwd, " while somebody else asks")
        self.root = here

    def kill(self):
        words, cwd = self.question()
        process = self.start(*self.ask(["test", "--again", *words[1:]], cwd))
        time.sleep(self.random.random() * self.random.choice([0.1, 0.5, 2]))
        how, whom = self.random.choice([signal.SIGINT, signal.SIGTERM, signal.SIGKILL]), self.random.choice(["it", "all"])
        try:
            process.send_signal(how) if whom == "it" else os.killpg(process.pid, how)
        except (ProcessLookupError, PermissionError):
            pass  # It has ended already.
        said = self.end(process, f"chispa {' '.join(words)} (killed with {how.name}, {whom})")
        if said.code == 0 and not (said.verdict or "").endswith("_pass"):
            self.is_wrong(f"killed with {how.name}, and it ends with 0 and says {said.verdict}")
        self.judge(self.chispa(*words, cwd=cwd), words, cwd, f" after {how.name} for {whom}")

    def parts_first(self):
        """From 1.90 to 1.101 stock Rust is wrong here. A crate that shows the same as before keeps the old date of its metadata
        (rust-lang/rust#148948), and that date is all that Cargo looks at for the library above. So if only the crate with C code
        has been built after an edit in that code, the program three crates above keeps the old one. Nobody has to believe that."""
        self.mend()
        engine = self.random.choice([[], ["--engine", "stock"]])
        whole, part, when = ["test", "--workspace", "--no-fail-fast"], ["test"], f" with {' '.join(engine) or 'the usual engine'}"
        for name in ["native", "near"][:self.random.choice([1, 2])]:
            part += ["-p", name]
        # What was there before the edit is what somebody could leave there.
        self.judge(self.chispa("test", *engine, *whole[1:]), whole, when=f"{when}, before an edit in C")
        self.wait_for_stock(when)
        path = self.root / "native/number.c"
        # A number that nobody has had, because what is known of a source is not built again. The tests want an odd one.
        was_odd = int(re.search(r"return (\d+)", path.read_text())[1]) % 2
        self.put(path, f"unsigned number_of_c(void) {{ return {2 * self.step + 1 - was_odd}; }}\n")
        self.judge(self.chispa("test", *engine, *part[1:]), part, when=f"{when}, after an edit in C")
        if self.random.random() < 0.7:
            self.wait_for_stock(when)
        warm, clean = self.cargo(whole), self.cargo_from_nothing(whole)
        self.judge(self.chispa("test", *engine, *whole[1:]), whole, when=f"{when}, after a part of it", theirs=clean)
        self.wait_for_stock(when)
        COUNTS["a part first"] += 1
        if (warm.code, warm.failed) != (clean.code, clean.failed):
            # Without some of these, the step has not shown anything.
            COUNTS["a part first, and only plain Cargo was wrong"] += 1
            self.forget_stock()

    def take_a_step(self, step):
        self.step, self.random = step, random.Random(f"{self.options.seed}/{self.at}/{step}")
        r = self.random
        self.root = r.choice(self.places)
        self.lines.append(f"\n======== step {step}, in {self.root.name}")
        if r.random() < self.options.parts:
            return self.parts_first()
        if r.random() < 0.5:
            self.mend()
        for _ in range(r.choice([0, 1, 1, 1, 1, 2, 3])):
            self.edit()
        r.choices([self.ask_once, self.edit_meanwhile, self.two_at_once, self.kill], [70, 18, 6, 6])[0]()
        if r.random() < 0.1:
            self.wait_for_stock()


def differences(ours, theirs, words):
    """What our answer says and Cargo does not."""
    answer, why = ours.answer, ours.answer.get("why")
    if ours.verdict == "contradicted":
        return [f"contradicted: {why}"]
    if ours.code != theirs.code:
        return [f"it ends with {ours.code} ({ours.verdict}: {why}), and Cargo with {theirs.code}"]
    if ours.verdict == "unanswered":
        knows = "could not compile" in theirs.err or "test failed, to rerun" in theirs.err
        return [f"nobody can tell, because {why}, and Cargo knows: {theirs.err[-300:]}"] if knows else []
    wrong, failed = [], sorted(it["name"] or "*" for it in answer["tests"]["failed"])
    if (ours.code == 0) != ours.verdict.endswith("_pass"):
        wrong.append(f"it ends with {ours.code} and says {ours.verdict}")
    if failed != theirs.failed:
        wrong.append(f"these fail: {failed}, and with Cargo {theirs.failed}")
    # Cargo does not say how many if it is quiet, and what it prints with -v looks like more of them.
    before = words[:words.index("--")] if "--" in words else words
    if not {"-q", "-v"} & set(before) and answer["tests"]["ran"] != theirs.ran:
        wrong.append(f"{answer['tests']['ran']} tests, and with Cargo {theirs.ran}")
    if ours.code and not failed and not answer["errors"]:
        wrong.append("it fails and does not say what")
    return wrong


def same(one, other):
    if one.is_symlink() or other.is_symlink():
        return one.is_symlink() and other.is_symlink() and os.readlink(one) == os.readlink(other)
    return one.read_bytes() == other.read_bytes()


def indent(text, most=6000):
    text = text if len(text) < most else f"{text[:most // 2]}\n[...]\n{text[-most // 2:]}"
    return "".join(f"    {it}\n" for it in text.split("\n") if it)


def kind_of(wrong):
    """The same trouble with other names."""
    text = re.sub(r"`[^`]*`( in [\w/]+)?", "`…`", wrong)
    return re.sub(r"\d+", "N", re.sub(r"\[[^\]]*\]", "[…]", text))[:160]


def try_step(person, step):
    try:
        person.take_a_step(step)
    except Exception:
        person.is_wrong(f"this program itself failed: {traceback.format_exc()}")


def fails(options, at, steps, kind, until):
    """What these steps alone say in a new project, if they end in the same trouble."""
    person = Person(options, at, "again")
    try:
        for step in steps:
            if time.time() > until:
                return None
            try_step(person, step)
            if any(kind_of(it) == kind for it in person.wrong):
                return person.lines
    finally:
        person.leave()


def smallest(options, at, step, kind):
    """The shortest list of steps that we find, and what they say. Nothing if it does not happen again."""
    until, steps, size = time.time() + PATIENCE, list(range(1, step + 1)), 1
    while not (said := fails(options, at, steps[-size:], kind, until)):
        if size >= len(steps) or time.time() > until:
            return None
        size *= 3
    steps = steps[-size:]
    for it in steps[:-1]:
        fewer = [one for one in steps if one != it]
        if less := fails(options, at, fewer, kind, until):
            steps, said = fewer, less
    return steps, said


def tell(options, person, wrong):
    kind = kind_of(wrong)
    with LOCK:
        FOUND[kind] += 1
        count = FOUND[kind]
    if count > MOST:
        return
    lines, how = person.lines, "Nobody has repeated it."
    if count == 1 and not options.only:
        found = smallest(options, person.at, person.step, kind)
        if found:
            lines = found[1]
            how = (f"To repeat it: python3 scripts/compare_answers.py {options.seed} --worker {person.at} "
                   f"--only {','.join(map(str, found[0]))} --parts {options.parts} --rust {options.rust}")
        else:
            how = f"It did not happen again with the steps until {person.step} of the worker {person.at}."
    steps = "\n".join(lines).split("\n======== step ")
    name = f"compare-{options.seed}-{person.at}-{person.step}-{count}.txt"
    (options.out / name).write_text(f"{wrong}\n{how}\n\n" + "\n======== step ".join(steps[-9:]))
    with LOCK:
        print(f"[{time.time() - STARTED:6.0f} s] WRONG, step {person.step}: {wrong[:1500]}\n  {how}\n  All of it: {name}",
              flush=True)


def work(options, at):
    person, known, steps = Person(options, at), 0, iter(options.only or range(1, 10**9))
    while time.time() - STARTED < options.minutes * 60 and (step := next(steps, None)):
        try_step(person, step)
        COUNTS["steps"] += 1
        for wrong in person.wrong[known:]:
            tell(options, person, wrong)
        known = len(person.wrong)
        # Not everything from the beginning.
        person.lines = person.lines[-4000:]
    person.leave()


def arguments():
    ours = re.search(r'^channel = "(.*)"$', (ROOT / "rust-toolchain.toml").read_text(), re.M)[1]
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("seed", type=int)
    parser.add_argument("--minutes", type=float, default=10)
    parser.add_argument("--workers", type=int, default=3)
    parser.add_argument("--parts", type=float, default=0.05, help="how many steps ask for a part of the workspace first")
    parser.add_argument("--worker", type=int, help="only this one")
    parser.add_argument("--only", type=lambda it: [int(one) for one in it.split(",")], help="only these steps")
    parser.add_argument("--rust", default=ours, help="the version that builds the projects")
    parser.add_argument("--program", type=lambda it: Path(it).resolve(), default=ROOT / "target/release/chispa")
    parser.add_argument("--out", type=Path, default=ROOT / "reports", help="where the reports go")
    return parser.parse_args()


def main():
    # If Git starts this, as `git rebase -x` does, its variables lead every `git` of ours to the repository it works in.
    for name in [it for it in os.environ if it.startswith("GIT_")]:
        del os.environ[name]
    options = arguments()
    options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="chispa-compare-", ignore_cleanup_errors=True) as place:
        options.place = Path(place).resolve()
        (options.place / "rust-toolchain.toml").write_text(f'[toolchain]\nchannel = "{options.rust}"\nprofile = "minimal"\n')
        people = [threading.Thread(target=work, args=(options, it))
                  for it in (range(options.workers) if options.worker is None else [options.worker])]
        [it.start() for it in people]
        [it.join() for it in people]
    print(f"Seed {options.seed}, Rust {options.rust}: " + ", ".join(f"{count} {what}" for what, count in COUNTS.most_common()))
    for kind, count in FOUND.most_common():
        print(f"WRONG, {count} times: {kind}")
    if not FOUND:
        print("`chispa test` was never wrong.")
    print(f"{COUNTS['compared']} comparisons, {sum(FOUND.values())} wrong.")
    return bool(FOUND) or not COUNTS["compared"]


if __name__ == "__main__":
    sys.exit(main())
