//! Where a script runs, where it may write, and what belongs to its worktree.

use std::cell::{Cell, OnceCell};
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use memchr::memmem;

use super::unasked::Unasked;
use crate::arguments::Reason;
use crate::inputs::Environment;
use crate::roots::{HOST, PROFILE, Roots, TEMPORARY, is_in_file, is_near, profile, without_dots};
use crate::shared::Shared;
use crate::sys;

/// The directories of a script.
pub(super) struct Places {
    /// Where it runs: the directory of its package, which every worktree shares.
    pub package: PathBuf,
    /// The one that Cargo gives it to write in, `OUT_DIR`.
    pub own: PathBuf,
    /// Where Cargo puts everything that it builds in the same way.
    profile: PathBuf,
    /// All that is only of this worktree, or more. We do not know where it starts, only that it is not above the
    /// package.
    worktree: PathBuf,
    shared: Shared,
    /// Where temporary files go, if that can be another place in another worktree.
    temporary: Option<String>,
    pub roots: Roots,
    /// The variables that nobody could ask for, once somebody has looked for them. Until then there are none.
    pub unasked: OnceCell<Unasked>,
    /// What only a text about this worktree has.
    traces: [String; 4],
}

/// Where everybody can put temporary files. A script can name them without asking.
const FOR_EVERYBODY: [&str; 4] = ["/tmp", "/private/tmp", "/private/var/tmp", "/var/tmp"];

/// What a path leads to.
#[derive(Debug, PartialEq)]
pub(super) enum Place {
    /// The directory of the script or something inside.
    Own,
    /// A directory of the worktree in which that one is.
    Above,
    /// Where nothing stays.
    Nowhere,
    /// Anything else, with the name that it has in every worktree.
    Other(String),
}

impl Places {
    /// Those of the script that Cargo runs in `package`. It is an error if they are not where they usually are.
    pub fn new(package: &Path, program: &Path, environment: &Environment) -> Result<Self, Reason> {
        let own = PathBuf::from(environment.get("OUT_DIR").ok_or("Cargo does not say OUT_DIR")?);
        // The script can ask for the real path, and we would not know it when we see it.
        if fs::canonicalize(&own).ok().as_ref() != Some(&own) {
            return Err(format!("{} is not a real path", own.display()));
        }
        let unknown = || format!("unknown layout of {}", own.display());
        let profile = profile(&own).filter(|_| own.ends_with("out")).ok_or_else(unknown)?.to_owned();
        // The script itself is there. Cargo tells it where the libraries of this machine are.
        let host = crate::roots::profile(program.parent().unwrap_or(program)).ok_or_else(unknown)?;
        let above = package.ancestors().find(|it| profile.starts_with(it)).ok_or_else(unknown)?;
        let first = profile.strip_prefix(above).ok().and_then(|it| it.components().next()).ok_or_else(unknown)?;
        let worktree = above.join(first);
        if !program.starts_with(&worktree) {
            return Err(format!("{} is somewhere else", program.display()));
        }
        let text = |path: &Path| path.to_str().map(str::to_owned).ok_or_else(|| format!("odd path {}", path.display()));
        let below = |path: &Path, above: &Path| path.strip_prefix(above).map(Path::to_owned).unwrap_or_default();
        let temporary = environment.get("TMPDIR").and_then(|it| of_its_own(it, &[package, &worktree]));
        let names = temporary.iter().map(|it| (TEMPORARY, it.clone()));
        let roots = Roots::of_script(package, names.chain([(PROFILE, text(&profile)?), (HOST, text(host)?)]));
        // Some leave out the beginning. For the debugger, a C compiler does so with what a path has in common with the
        // folder where it works.
        let end = |path: &Path| text(&below(path, path.ancestors().nth(2).ok_or_else(unknown)?));
        let traces = [
            text(&worktree)?,
            end(&profile)?,
            end(host)?,
            // From here to somewhere else.
            "../".repeat(below(&own, above).components().count()),
        ];
        let shared = Shared::new(environment);
        Ok(Self {
            package: package.into(),
            own,
            profile,
            worktree,
            shared,
            temporary,
            roots,
            unasked: OnceCell::new(),
            traces,
        })
    }

    /// Makes sure that nobody else works in the directory of the script, from now on and for as long as we or anything
    /// that we start have this file. Cargo never runs two at once there. But if somebody kills it, what it had started
    /// goes on.
    pub fn hold(&self, patience: Duration) -> Result<File, Reason> {
        const A_MOMENT: Duration = Duration::from_millis(10);
        let cannot = |error: io::Error| format!("its directory cannot be locked: {error}");
        let started = Instant::now();
        let folder = File::open(self.own.parent().unwrap_or(&self.own)).map_err(cannot)?;
        loop {
            match folder.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(error)) => return Err(cannot(error)),
                Err(TryLockError::WouldBlock) if started.elapsed() < patience => thread::sleep(A_MOMENT),
                Err(TryLockError::WouldBlock) => return Err("somebody else works in its directory".into()),
            }
        }
        sys::hand_down(&folder).map_err(cannot)?;
        Ok(folder)
    }

    /// What a path leads to, as somebody wrote it who works in a folder. It is an error if that is something of this
    /// worktree which is not of its build, or something temporary.
    pub fn find(&self, path: &str, folder: &Path) -> Result<Place, Reason> {
        let whole = folder.join(path);
        let clean = without_dots(&whole);
        // After a link, two dots are not where they seem to be.
        if clean != whole && fs::canonicalize(&clean).ok() != fs::canonicalize(&whole).ok() {
            return Err(format!("it goes through a link to {}", whole.display()));
        }
        if clean == Path::new("/dev/null") {
            return Ok(Place::Nowhere);
        }
        if clean.starts_with(&self.own) {
            return Ok(Place::Own);
        }
        if clean.starts_with(&self.worktree) && !clean.starts_with(&self.profile) {
            let is_above = self.own.starts_with(&clean);
            return is_above.then_some(Place::Above).ok_or_else(|| format!("it looks at {}", clean.display()));
        }
        let text = clean.to_str().ok_or_else(|| format!("odd path {}", clean.display()))?;
        // Also if somebody has asked for its real path, in which there can be more before it.
        if self.temporary.as_ref().is_some_and(|it| text.contains(it)) {
            return Err(format!("it looks at {text}, which is temporary"));
        }
        Ok(Place::Other(self.roots.neutral(text)))
    }

    /// Whether something [is near](is_near) the worktree, given its name.
    pub fn is_near(&self, name: &str) -> bool {
        is_near(Path::new(name), &self.worktree, &self.shared)
    }

    /// The way from the directory of the script to the first folder that is not only of this worktree. Where it is the
    /// same, whoever goes up gets to the same places.
    pub fn way_up(&self) -> String {
        let [.., up] = &self.traces;
        format!("{up}{}", self.worktree.parent().unwrap_or(&self.worktree).display())
    }

    /// Whether a file belongs to the package.
    pub fn is_in_package(&self, name: &str) -> bool {
        Path::new(name).starts_with(&self.package)
    }

    /// Which directory some bytes name that is another one in another worktree.
    pub fn named_in(&self, bytes: &[u8]) -> Option<&'static str> {
        let is_in = |it: &String| memmem::find(bytes, it.as_bytes()).is_some();
        let is_temporary = || self.temporary.iter().any(is_in).then_some(TEMPORARY_FILES);
        self.traces.iter().any(is_in).then_some("its own directory").or_else(is_temporary)
    }

    /// The same for a whole file.
    pub fn named_in_file(&self, file: &Path) -> io::Result<Option<&'static str>> {
        let file = File::open(file)?;
        let longest = self.traces.iter().chain(&self.temporary).map(String::len).max().unwrap_or(1);
        let whole = 0..file.metadata()?.len();
        let found = Cell::new(None);
        is_in_file(&file, std::slice::from_ref(&whole), longest, |piece| {
            found.set(self.named_in(piece));
            found.get().is_some()
        })?;
        Ok(found.get())
    }

    /// Whether there is nothing in the directory of the script.
    pub fn is_empty(&self) -> bool {
        fs::read_dir(&self.own).is_ok_and(|mut it| it.next().is_none())
    }

    /// Leaves the directory of the script as Cargo does for the first run.
    pub fn make_empty(&self) -> io::Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        fs::remove_dir_all(&self.own)?;
        fs::create_dir(&self.own)
    }
}

/// How the journal calls the directory where temporary files go.
pub(super) const TEMPORARY_FILES: &str = "the directory for temporary files";

/// The directory for temporary files without the slash at its end, if it can be another one in another worktree and
/// says nothing else. If the package or the worktree are inside, or if everybody has it, it is a path like any other.
fn of_its_own(directory: &str, others: &[&Path]) -> Option<String> {
    let directory = directory.trim_end_matches('/');
    let real = fs::canonicalize(directory).ok()?;
    let is_above = |other: &&Path| other.starts_with(directory) || other.starts_with(&real);
    let is_usual = FOR_EVERYBODY.contains(&directory) || others.iter().any(is_above);
    (directory.starts_with('/') && !is_usual).then(|| directory.to_owned())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::process::Command;

    use super::super::bench::{Bench, OTHER, OUT, PACKAGE};
    use super::*;

    #[test]
    fn a_path_says_whose_it_is() {
        let bench = Bench::new();
        bench.at("one", &[], |places, _| {
            let find = |path: &str| places.find(path, &places.package);
            let own = bench.text(&format!("one/{OUT}"));
            assert_eq!(find(&own), Ok(Place::Own));
            assert_eq!(find(&format!("{own}/deep/a.o")), Ok(Place::Own));
            assert_eq!(places.find("a.o", &places.own), Ok(Place::Own));
            assert_eq!(find("/dev/null"), Ok(Place::Nowhere));
            for above in ["one", "one/target"] {
                assert_eq!(find(&bench.text(above)), Ok(Place::Above), "{above}");
            }
            // The same names in every worktree.
            let header = bench.text(&format!("{PACKAGE}/include/a.h"));
            assert_eq!(find("include/a.h"), Ok(Place::Other(header.clone())));
            assert_eq!(find("src/../include/./a.h"), Ok(Place::Other(header)));
            let other = find(&bench.text(&format!("one/{OTHER}/include")));
            assert_eq!(other, Ok(Place::Other("<profile>/build/other/0123456789abcdef/out/include".into())));
            assert_eq!(find("/usr/include"), Ok(Place::Other("/usr/include".into())));
            // Nobody else has these.
            for near in ["one/Cargo.toml", "one/target/other/x"] {
                assert_eq!(find(&bench.text(near)), Err(format!("it looks at {}", bench.text(near))));
            }
        });
    }

    #[test]
    fn nobody_else_works_there_for_as_long_as_anything_that_we_start() {
        let bench = Bench::new();
        bench.at("one", &[], |places, _| {
            let hold = |patience: u64| places.hold(Duration::from_millis(patience));
            let held = hold(0).unwrap();
            assert_eq!(hold(20).unwrap_err(), "somebody else works in its directory");
            let mut left = Command::new("/bin/sleep").arg("60").spawn().unwrap();
            drop(held);
            assert!(hold(0).is_err(), "what we started has it");
            left.kill().unwrap();
            left.wait().unwrap();
            assert!(hold(10_000).is_ok());
        });
    }

    #[test]
    fn whoever_goes_up_from_the_worktree_finds_what_is_near_it() {
        let bench = Bench::new();
        bench.at("one", &[], |places, _| {
            let is_near = |path: &str| places.is_near(path);
            for near in [bench.text("VERSION"), bench.text("shared/words.txt")] {
                assert!(is_near(&near), "{near}");
            }
            let other = bench.text("cargo/registry/src/index/other-1.0.0/include");
            // In every worktree this one is in its own directory, whatever comes after the name.
            let named = format!("<profile>{}", bench.text("VERSION"));
            for far in ["/usr/include", "/VERSION", &named, &other, &bench.text(PACKAGE)] {
                assert!(!is_near(far), "{far}");
            }
        });
        // From here on it is where the worktree is that counts, and not what it is called.
        let way_up = |worktree: &str| bench.at(worktree, &[], |places, _| places.way_up());
        assert_eq!(way_up("one"), way_up("two"));
        // One is deeper. The other is as deep, but what it shares with the package is another folder.
        for elsewhere in ["group/three", "cargo/four"] {
            fs::create_dir_all(bench.path(&format!("{elsewhere}/{OUT}"))).unwrap();
            assert_ne!(way_up("one"), way_up(elsewhere));
        }
    }

    #[test]
    fn two_dots_after_a_link_are_somewhere_else() {
        let bench = Bench::new();
        symlink(bench.path("two"), bench.path(&format!("{PACKAGE}/link"))).unwrap();
        symlink(bench.path("nowhere"), bench.path(&format!("{PACKAGE}/broken"))).unwrap();
        bench.at("one", &[], |places, _| {
            let find = |path: &str| places.find(path, &places.package);
            assert!(find("link/../src/a.c").unwrap_err().contains("link"));
            assert_eq!(find("src/../src/a.c"), find("src/a.c"));
        });
    }

    #[test]
    fn only_what_nobody_else_has_is_temporary() {
        let bench = Bench::new();
        fs::create_dir(bench.path("temporary")).unwrap();
        symlink(bench.path(""), bench.path("cargo/round")).unwrap();
        let temporary =
            |directory: &str| bench.at("one", &[("TMPDIR", directory)], |places, _| places.temporary.clone());
        let mine = bench.text("temporary");
        for directory in [&mine, &format!("{mine}/"), &format!("{mine}//")] {
            assert_eq!(temporary(directory), Some(mine.clone()));
        }
        // Everybody has it, or it says where other things are, or nothing at all.
        let above = [bench.text(""), bench.text("one"), bench.text("cargo/round"), bench.text(PACKAGE)];
        for directory in ["/tmp", "/tmp/", "/var/tmp", "/", "", "relative", "/nowhere/at/all"] {
            assert_eq!(temporary(directory), None, "{directory}");
        }
        for directory in above {
            assert_eq!(temporary(&directory), None, "{directory}");
        }
    }

    #[test]
    fn nobody_answers_for_what_is_temporary() {
        let bench = Bench::new();
        fs::create_dir(bench.path("temporary")).unwrap();
        bench.at("one", &[("TMPDIR", &bench.text("temporary/"))], |places, _| {
            for path in
                [bench.text("temporary"), bench.text("temporary/a"), format!("/private{}", bench.text("temporary/a"))]
            {
                assert!(places.find(&path, &places.package).unwrap_err().contains("temporary"), "{path}");
            }
        });
    }

    #[test]
    fn every_trace_of_a_worktree_is_found() {
        let bench = Bench::new();
        fs::create_dir(bench.path("temporary")).unwrap();
        bench.at("one", &[("TMPDIR", &bench.text("temporary/"))], |places, _| {
            let own = Some("its own directory");
            let up = "../".repeat(7);
            for (text, found) in [
                (bench.text("one"), own),
                (format!("\0{}\0", bench.text(&format!("one/{OUT}/a.o"))), own),
                (format!("../../../../../one/{OUT}"), own),
                (format!("\0one/{OUT}/include/a.h\0"), own),
                (format!("~/{OUT}"), own),
                (format!("{up}cargo/registry"), own),
                (format!("rm {}/x", bench.text("temporary")), Some(TEMPORARY_FILES)),
                (bench.text("two"), None),
                (bench.text(PACKAGE), None),
                ("debug/build and ../../src".into(), None),
            ] {
                assert_eq!(places.named_in(text.as_bytes()), found, "{text}");
                let in_file = |content: String| {
                    bench.write("file", &content);
                    places.named_in_file(&bench.path("file")).unwrap()
                };
                let piece = 64 * 1024;
                assert_eq!(in_file(text.clone() + &" ".repeat(2 * piece)), found, "{text}, and then a lot more");
                for cut in 1..text.len() {
                    let before = " ".repeat(piece - cut);
                    assert_eq!(in_file(before + &text), found, "{text}, of which {cut} are in the first piece");
                }
            }
        });
    }

    #[test]
    fn what_is_for_this_machine_can_be_in_another_profile() {
        let bench = Bench::new();
        let own = "one/target/arm64/debug/build/dep/0123456789abcdef/out";
        fs::create_dir_all(bench.path(own)).unwrap();
        let program = bench.path("one/target/debug/build/dep/fedcba9876543210/out/real-build-script");
        let environment = [("OUT_DIR".to_owned(), bench.text(own))].into();
        let places = Places::new(&bench.path(PACKAGE), &program, &environment).unwrap();

        let text = [own, "one/target/debug/deps"].map(|it| bench.text(it)).join(":");
        let neutral = places.roots.neutral(&text);
        assert_eq!(neutral, "<profile>/build/dep/0123456789abcdef/out:<host>/deps");
        assert_eq!(places.roots.local(&neutral), text);
        for text in ["~/arm64/debug/deps", "~/target/debug/deps"] {
            assert!(places.named_in(text.as_bytes()).is_some(), "{text}");
        }
    }

    #[test]
    fn a_layout_that_we_do_not_know_is_not_ours() {
        let bench = Bench::new();
        let new = |own: &str, program: &str| {
            fs::create_dir_all(bench.path(own)).unwrap();
            let environment = [("OUT_DIR".to_owned(), bench.text(own))].into();
            Places::new(&bench.path(PACKAGE), &bench.path(program), &environment).err()
        };
        let program = "one/target/debug/build/dep/fedcba9876543210/out/real-build-script";
        assert_eq!(new(&format!("one/{OUT}"), program), None);
        // With the layout of Cargo until 1.99, and for another machine.
        assert_eq!(new("one/target/debug/build/dep-0123456789abcdef/out", program), None);
        assert_eq!(new("one/target/arm64/debug/build/dep/0123456789abcdef/out", program), None);
        assert!(new("one/somewhere/out", program).unwrap().contains("unknown layout"));
        assert!(new("one/target/debug/build/dep/0123456789abcdef/in", program).unwrap().contains("unknown layout"));
        assert!(new(&format!("one/{OUT}"), "one/real-build-script").unwrap().contains("unknown layout"));
        assert!(new(&format!("one/{OUT}"), &program.replace("one", "two")).unwrap().contains("somewhere else"));
        symlink(bench.path("one"), bench.path("three")).unwrap();
        assert!(new(&format!("three/{OUT}"), program).unwrap().contains("not a real path"));
    }

    #[test]
    fn a_directory_that_is_made_empty_has_nothing_of_before() {
        let bench = Bench::new();
        bench.at("one", &[], |places, _| {
            assert!(places.is_empty());
            fs::create_dir(places.own.join("deep")).unwrap();
            fs::write(places.own.join("deep/a"), "").unwrap();
            assert!(!places.is_empty());
            places.make_empty().unwrap();
            assert!(places.is_empty());
        });
    }
}
