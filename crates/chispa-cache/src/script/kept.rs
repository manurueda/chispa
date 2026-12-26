//! What a script left in its directory and what it said, for whoever needs it later.
//!
//! What it says to Cargo has the directories of the worktree in it, and there we can put others. In a file we cannot,
//! because something else in it can depend on them: a length, a sum, or where the rest is. The only files where we do
//! are those that describe a library for `pkg-config`, which are plain text without anything of that.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::symlink;
use std::path::Path;

use chispa_store::{Digest, Store};
use memchr::memmem;
use serde::{Deserialize, Serialize};

use super::places::{Places, TEMPORARY_FILES};
use super::real::Ran;
use crate::arguments::Reason;
use crate::beside;
use crate::inputs::Here;
use crate::roots::{Roots, TEMPORARY};

/// The end of the name of what describes a library.
const DESCRIPTION: &str = ".pc";

/// Everything that a script did. All paths are from its directory.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Kept {
    /// Those outside come first.
    folders: Vec<String>,
    files: Vec<(String, Digest)>,
    /// The files where we change the directories, with neutral names in them.
    descriptions: Vec<(String, String)>,
    links: Vec<(String, String)>,
    stdout: String,
    stderr: String,
    /// The processor time that it needed, in milliseconds.
    pub cost: u64,
}

impl Kept {
    /// Keeps what a script left and said. It is an error if somebody in another worktree cannot have the same.
    pub fn take(
        ran: &Ran,
        asked: &BTreeSet<String>,
        here: &Here,
        places: &Places,
        store: &Store,
    ) -> Result<Self, Reason> {
        let path = here.environment.get("PATH").map_or("", |it| it);
        let keeper = Keeper { places, path, knows_temporary: asked.contains("TMPDIR"), store };
        let said = |text: &[u8]| keeper.neutral("what it says", text);
        let mut kept =
            Self { stdout: said(&ran.stdout)?, stderr: said(&ran.stderr)?, cost: ran.cost, ..Self::default() };
        keeper.keep_folder(Path::new(""), &mut kept)?;
        Ok(kept)
    }

    /// What has to be in the store for this.
    pub fn blobs(&self) -> Vec<Digest> {
        self.files.iter().map(|(_, blob)| *blob).collect()
    }

    /// How much is in the files that a script left, in bytes.
    pub fn size(&self, places: &Places) -> u64 {
        self.files.iter().filter_map(|(name, _)| fs::metadata(places.own.join(name)).ok()).map(|it| it.len()).sum()
    }

    /// Leaves in the directory of a script what this one left in its own, and nothing else. False if some of it is not
    /// in the store any more.
    pub fn put_back(&self, places: &Places, store: &Store) -> io::Result<bool> {
        let own = &places.own;
        let files = self.files.iter().map(|(name, _)| name);
        let mut names =
            files.chain(self.descriptions.iter().chain(&self.links).map(|(name, _)| name)).chain(&self.folders);
        if let Some(name) = names.find(|it| !beside::is_inside(it)) {
            return Err(io::Error::other(format!("{name} is for another directory")));
        }
        places.make_empty()?;
        for folder in &self.folders {
            fs::create_dir(own.join(folder))?;
        }
        for (name, blob) in &self.files {
            if !store.restore(blob, &own.join(name))? {
                return Ok(false);
            }
        }
        for (name, text) in &self.descriptions {
            fs::write(own.join(name), places.roots.local(text))?;
        }
        for (name, to) in &self.links {
            symlink(places.roots.local(to), own.join(name))?;
        }
        Ok(true)
    }

    /// Says what the script said. If Cargo is not there any more, there is nobody to tell.
    pub fn say(&self, roots: &Roots) {
        let [stdout, stderr] = [&self.stdout, &self.stderr].map(|it| roots.local(it));
        let _ = io::stderr().write_all(stderr.as_bytes());
        let _ = io::stdout().write_all(stdout.as_bytes()).and_then(|()| io::stdout().flush());
    }
}

/// Goes through the directory of a script.
struct Keeper<'a> {
    places: &'a Places,
    /// What `PATH` was. Its value is not in any name, so nobody may see it in what comes out.
    path: &'a str,
    /// Whether the script asked where temporary files go. If not, and it names that directory all the same, it is one
    /// that it names everywhere.
    knows_temporary: bool,
    store: &'a Store,
}

impl Keeper<'_> {
    fn keep_folder(&self, folder: &Path, kept: &mut Kept) -> Result<(), Reason> {
        let cannot = |error: io::Error| format!("{} cannot be kept: {error}", folder.display());
        let entries: io::Result<Vec<_>> = fs::read_dir(self.places.own.join(folder)).and_then(Iterator::collect);
        let mut entries = entries.map_err(cannot)?;
        entries.sort_unstable_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let path = folder.join(entry.file_name());
            let name = path.to_str().ok_or_else(|| format!("odd name {}", path.display()))?.to_owned();
            let kind = entry.file_type().map_err(cannot)?;
            if kind.is_dir() {
                kept.folders.push(name);
                self.keep_folder(&path, kept)?;
            } else if kind.is_file() {
                self.keep_file(name, kept)?;
            } else if kind.is_symlink() {
                let to = fs::read_link(entry.path()).map_err(cannot)?;
                let to = self.neutral(&name, to.as_os_str().as_encoded_bytes())?;
                kept.links.push((name, to));
            } else {
                return Err(format!("{name} is not a file"));
            }
        }
        Ok(())
    }

    fn keep_file(&self, name: String, kept: &mut Kept) -> Result<(), Reason> {
        let file = self.places.own.join(&name);
        let cannot = |error: io::Error| format!("{name} cannot be kept: {error}");
        if name.ends_with(DESCRIPTION) {
            let text = self.neutral(&name, &fs::read(&file).map_err(cannot)?)?;
            kept.descriptions.push((name, text));
            return Ok(());
        }
        if let Some(directory) = self.places.named_in_file(&file).map_err(cannot)? {
            return Err(format!("{name} has {directory} inside"));
        }
        let blob = self.store.put(&file).map_err(cannot)?;
        kept.files.push((name, blob));
        Ok(())
    }

    /// A text with neutral names, from which we get exactly the same text again.
    fn neutral(&self, what: &str, text: &[u8]) -> Result<String, Reason> {
        let text = str::from_utf8(text).map_err(|_| format!("{what} is not text"))?;
        let neutral = self.places.roots.neutral(text);
        let is_unexplained = !self.knows_temporary && neutral.contains(TEMPORARY);
        let directory = self.places.named_in(neutral.as_bytes()).or(is_unexplained.then_some(TEMPORARY_FILES));
        if let Some(directory) = directory {
            return Err(format!("{what} has {directory} inside"));
        }
        if self.places.roots.local(&neutral) != text {
            return Err(format!("{what} has a name of ours inside"));
        }
        if !self.path.is_empty() && memmem::find(text.as_bytes(), self.path.as_bytes()).is_some() {
            return Err(format!("{what} has the PATH of this terminal inside"));
        }
        Ok(neutral)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    use super::super::bench::{Bench, OUT, PACKAGE, ran};
    use super::super::log::Acts;
    use super::*;

    /// What a script says and what its places are, for the test of one thing.
    struct Case<'a> {
        bench: &'a Bench,
        stdout: String,
        asked: BTreeSet<String>,
        more: Vec<(&'a str, &'a str)>,
    }

    impl<'a> Case<'a> {
        fn new(bench: &'a Bench) -> Self {
            Self { bench, stdout: String::new(), asked: BTreeSet::new(), more: Vec::new() }
        }

        fn store(&self) -> Store {
            Store::open(&self.bench.path("store")).unwrap()
        }

        /// Keeps what is in the directory of the first worktree now.
        fn take(&self) -> Result<Kept, Reason> {
            self.bench.at("one", &self.more, |places, here| {
                let ran = Ran { stdout: self.stdout.clone().into(), ..ran(Acts::default()) };
                Kept::take(&ran, &self.asked, here, places, &self.store())
            })
        }

        fn is_refused(&self, reason: &str) {
            let why = self.take().unwrap_err();
            assert!(why.contains(reason), "{why}");
        }
    }

    #[test]
    fn everything_that_a_script_left_is_there_again() {
        let bench = &Bench::new();
        let (one, two) =
            (|name: &str| format!("one/{OUT}/{name}"), |name: &str| bench.path(&format!("two/{OUT}/{name}")));
        for (name, text) in
            [("a", "1"), ("deep/er/b", "2"), ("run", "#!"), ("a.pc", &format!("p={}\n", bench.text(&one(""))))]
        {
            bench.write(&one(name), text);
        }
        fs::create_dir(bench.path(&one("empty"))).unwrap();
        fs::write(bench.path(&one("bytes")), [0, 255]).unwrap();
        fs::set_permissions(bench.path(&one("run")), Permissions::from_mode(0o755)).unwrap();
        for (to, name) in [("deep", "link"), (&*bench.text(&one("a")), "whole"), (&*bench.text(PACKAGE), "package")] {
            symlink(to, bench.path(&one(name))).unwrap();
        }
        let mut case = Case::new(bench);
        case.stdout = format!("I am in {}\n", bench.text(&one("")));
        let kept = case.take().unwrap();
        assert_eq!(kept.blobs().len(), 4);

        // There was something else there.
        bench.write(&format!("two/{OUT}/old"), "");
        bench.at("two", &[], |places, _| {
            assert!(kept.put_back(places, &case.store()).unwrap());
            assert_eq!(places.roots.local(&kept.stdout), format!("I am in {}/\n", places.own.display()));
        });
        for (name, text) in [("a", "1"), ("deep/er/b", "2"), ("link/er/b", "2"), ("run", "#!")] {
            assert_eq!(fs::read_to_string(two(name)).unwrap(), text, "{name}");
        }
        assert_eq!(fs::read(two("bytes")).unwrap(), [0, 255]);
        assert_eq!(fs::read_to_string(two("a.pc")).unwrap(), format!("p={}\n", two("").display()));
        assert_eq!(fs::read_link(two("whole")).unwrap(), two("a"));
        assert_eq!(fs::read_link(two("package")).unwrap(), bench.path(PACKAGE));
        assert_eq!(fs::metadata(two("run")).unwrap().permissions().mode() & 0o111, 0o111, "it can still run");
        assert!(two("empty").is_dir() && !two("old").exists());
        // And whoever writes in one of them changes nothing for the others.
        fs::write(two("a"), "3").unwrap();
        assert_eq!(fs::read_to_string(bench.path(&one("a"))).unwrap(), "1");
        bench.at("two", &[], |places, _| kept.put_back(places, &case.store())).unwrap();
        assert_eq!(fs::read_to_string(two("a")).unwrap(), "1");
    }

    #[test]
    fn what_is_only_good_here_is_not_kept() {
        let bench = &Bench::new();
        let own = bench.text(&format!("one/{OUT}"));
        let mut case = Case::new(bench);
        for (stdout, reason) in [
            (bench.text("one/Cargo.toml"), "its own directory"),
            (format!("x{own}"), "its own directory"),
            ("<profile>".into(), "a name of ours"),
            ("/usr/bin:/bin".into(), "PATH"),
        ] {
            case.stdout = stdout;
            case.is_refused(reason);
        }
        case.stdout.clear();
        bench.write(&format!("one/{OUT}/a.rs"), &format!("// {own}"));
        case.is_refused("a.rs has its own directory inside");
        fs::remove_file(bench.path(&format!("one/{OUT}/a.rs"))).unwrap();
        symlink(bench.path("one/Cargo.toml"), bench.path(&format!("one/{OUT}/link"))).unwrap();
        case.is_refused("link has its own directory inside");
    }

    #[test]
    fn the_directory_for_temporary_files_is_another_one_for_everybody() {
        let bench = &Bench::new();
        let [one, two] = ["temporary-1", "temporary-2"].map(|it| {
            fs::create_dir(bench.path(it)).unwrap();
            format!("{}/", bench.text(it))
        });
        let mut case = Case::new(bench);
        case.more = vec![("TMPDIR", &one)];
        case.stdout = format!("I put it in {one}x\n");
        // It has not asked, so this is how it always calls it.
        case.is_refused("the directory for temporary files inside");
        case.asked.insert("TMPDIR".into());
        let kept = case.take().unwrap();
        let there = bench.at("two", &[("TMPDIR", &two)], |places, _| places.roots.local(&kept.stdout));
        assert_eq!(there, format!("I put it in {two}x\n"));
        // Its real path does not start where the other one does.
        case.stdout = format!("/private{one}");
        case.is_refused("the directory for temporary files inside");
        case.stdout.clear();
        bench.write(&format!("one/{OUT}/a.rs"), &one);
        case.is_refused("a.rs has the directory for temporary files inside");
    }

    #[test]
    fn what_is_not_a_file_is_not_kept() {
        let bench = &Bench::new();
        let socket = bench.path(&format!("one/{OUT}/s"));
        // The path of a socket has to be short, and it stays when it is somewhere else.
        let short = tempfile::tempdir_in("/tmp").unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(short.path().join("s")).unwrap();
        fs::rename(short.path().join("s"), socket).unwrap();
        Case::new(bench).is_refused("s is not a file");
    }

    #[test]
    fn nothing_is_put_in_another_directory() {
        let bench = &Bench::new();
        bench.write("two/kept", "");
        let store = Case::new(bench).store();
        let blob = store.put(&bench.path("two/kept")).unwrap();
        bench.write(&format!("two/{OUT}/old"), "");
        let name = || "../free".to_owned();
        for kept in [
            Kept { folders: vec![name()], ..Kept::default() },
            Kept { files: vec![("a".into(), blob), (name(), blob)], ..Kept::default() },
            Kept { descriptions: vec![(name(), String::new())], ..Kept::default() },
            Kept { links: vec![(name(), String::new())], ..Kept::default() },
        ] {
            assert!(bench.at("two", &[], |places, _| kept.put_back(places, &store)).is_err(), "{kept:?}");
            assert!(bench.path(&format!("two/{OUT}/old")).exists(), "what was there stays: {kept:?}");
        }
    }

    #[test]
    fn a_file_that_is_gone_from_the_store_is_missed() {
        let bench = &Bench::new();
        bench.write(&format!("one/{OUT}/a"), "1");
        let kept = Case::new(bench).take().unwrap();
        let empty = Store::open(&bench.path("empty")).unwrap();
        assert!(!bench.at("two", &[], |places, _| kept.put_back(places, &empty)).unwrap());
    }
}
