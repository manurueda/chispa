//! The files that a test may read while it runs, and whether any of them has changed.

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::ffi::OsString;
use std::fs::{self, DirEntry, Metadata};
use std::hash::Hash;
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{mem, process, thread};

use blake3::Hasher;
use chispa_process::files::is_called_as_by_emacs;
use serde::{Deserialize, Serialize};

use super::many;

/// What tells whether a file has changed without reading it: size, time (two numbers) and identity.
pub(super) type Stamp = [i64; 4];

/// How a file is now, or where it leads if it is a link. Nothing if it is not there.
pub(super) fn stamp(path: &Path) -> Option<Stamp> {
    fs::metadata(path).ok().map(|it| stamp_of(&it))
}

fn stamp_of(it: &Metadata) -> Stamp {
    [it.size().cast_signed(), it.mtime(), it.mtime_nsec(), it.ino().cast_signed()]
}

/// The same for what a test may read. A program can put back the date of a file that it changes, and then the test
/// would find something else that looks the same. Nobody can put back when the system saw the last change.
fn stamp_to_read(it: &Metadata) -> Stamp {
    let [size, seconds, nanoseconds, identity] = stamp_of(it);
    let last = it.ctime().wrapping_mul(1_000_000_000).wrapping_add(it.ctime_nsec());
    [size, seconds, nanoseconds, identity ^ last]
}

/// Whether it came to its place after somebody had written it, as `mv` and `rsync` leave it.
fn came_later(it: &Metadata) -> bool {
    (it.mtime(), it.mtime_nsec()) < (it.ctime(), it.ctime_nsec())
}

/// How a file is now, or where it leads if it is a link. A date that somebody has put back hides nothing.
pub(super) fn full_stamp(path: &Path) -> Option<Stamp> {
    fs::metadata(path).ok().map(|it| stamp_to_read(&it))
}

/// When a file was written.
pub(super) fn time([_, seconds, nanoseconds, _]: Stamp) -> (i64, i64) {
    (seconds, nanoseconds)
}

/// How some files were at some moment. Nothing for one that was not there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Still(BTreeMap<PathBuf, Option<Stamp>>);

impl Still {
    /// How these are now, if they are something that Cargo has built. It copies some of them again every time, with the
    /// time of the original, so who they are does not count.
    pub fn built(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        paths.into_iter().map(|it| (it.clone(), stamp_of_built(&it))).collect()
    }

    /// The first one that Cargo had built and is not like that any more.
    pub fn touched(&self) -> Option<PathBuf> {
        self.0.iter().find(|(path, then)| stamp_of_built(path) != **then).map(|it| it.0.clone())
    }

    /// The first one that was different then, or that is only in one of the two.
    pub fn difference<'a>(&'a self, then: &'a Self) -> Option<&'a Path> {
        let paths = self.0.keys().chain(then.0.keys());
        paths.map(PathBuf::as_path).find(|it| self.0.get(*it) != then.0.get(*it))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Path, Option<Stamp>)> {
        self.0.iter().map(|(path, stamp)| (path.as_path(), *stamp))
    }

    /// How one of them was.
    pub fn get(&self, path: &Path) -> Option<Stamp> {
        self.0.get(path).copied().flatten()
    }

    /// Makes a hash depend on all of this.
    pub fn add_to(&self, key: &mut Hasher) {
        for (path, stamp) in &self.0 {
            key.update(path.as_os_str().as_bytes()).update(&[0, u8::from(stamp.is_some())]);
            stamp.iter().flatten().for_each(|it| _ = key.update(&it.to_le_bytes()));
        }
    }
}

fn stamp_of_built(path: &Path) -> Option<Stamp> {
    stamp(path).map(|[size, seconds, nanoseconds, _]| [size, seconds, nanoseconds, 0])
}

impl FromIterator<(PathBuf, Option<Stamp>)> for Still {
    fn from_iter<T: IntoIterator<Item = (PathBuf, Option<Stamp>)>>(all: T) -> Self {
        Self(all.into_iter().collect())
    }
}

/// Puts several together.
impl<'a> FromIterator<&'a Still> for Still {
    fn from_iter<T: IntoIterator<Item = &'a Still>>(all: T) -> Self {
        Self(all.into_iter().flat_map(|it| it.0.clone()).collect())
    }
}

/// What is in a directory. If it is there and nobody can look into it now, as when there are too many files open, that
/// is not the same as nothing.
fn entries(dir: &Path) -> io::Result<Vec<DirEntry>> {
    match fs::read_dir(dir) {
        // The tests do not see anything there either.
        Err(error) if error.kind() == ErrorKind::PermissionDenied || !dir.is_dir() => Ok(Vec::new()),
        entries => entries?.collect(),
    }
}

/// The stamp of something that nobody knows how it is. It is another one each time.
fn never_again() -> Stamp {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    [-1, now.as_secs().cast_signed(), now.subsec_nanos().into(), process::id().into()]
}

/// Where Git keeps what all the worktrees of a repository share, if there is one of them here.
fn repository(dir: &Path) -> Option<PathBuf> {
    // In a submodule and in a linked worktree, a file says where it is.
    let text = fs::read_to_string(dir.join(".git")).unwrap_or_default();
    let git = dir.join(text.strip_prefix("gitdir: ").map_or(".git", str::trim_end));
    let shared = fs::read_to_string(git.join("commondir")).unwrap_or_default();
    git.join(shared.trim_end()).canonicalize().ok()
}

/// Whether these are two worktrees of the same repository. Then somebody does something else in the other one, as
/// agents do in `.claude/worktrees`.
fn are_both_worktrees(one: &Path, other: &Path) -> bool {
    one != other && repository(one).is_some_and(|it| repository(other) == Some(it))
}

/// From so many directories on, several threads look into them. Before that they would have nothing to share.
const MANY: usize = 64;

/// A directory where nobody has looked yet.
struct Folder {
    path: PathBuf,
    /// Whether somebody has moved it. What is in it came with it, and keeps its own dates.
    has_moved: bool,
}

/// Every file of a worktree with its stamp, except what tools build or download, what is in another worktree of the
/// same repository, and what Emacs leaves next to a file that nobody has saved.
#[derive(Default)]
pub(super) struct Files {
    /// In the order of their bytes. To compare two paths folder by folder takes much longer, and there can be
    /// thousands.
    all: BTreeMap<OsString, Stamp>,
    /// Those that are links. Their stamps are their own, and not of what they lead to.
    links: BTreeSet<PathBuf>,
    /// Those that may look older than they are here.
    older: Vec<PathBuf>,
    /// Every directory where we have looked.
    directories: BTreeSet<PathBuf>,
    /// What we have not looked at and is not from Cargo or Git.
    hidden: BTreeSet<PathBuf>,
    /// The manifests and lock files above, if it is a part of a larger workspace. Those of another worktree of the same
    /// repository, with this one inside of it, are not here.
    above: Still,
}

impl Files {
    pub fn read(root: &Path) -> Self {
        let top = Folder { path: root.to_owned(), has_moved: false };
        let (mut it, mut pending) = (Self::default(), VecDeque::from([top]));
        while let Some(dir) = pending.pop_front() {
            pending.extend(it.look_into(dir, root));
            if pending.len() >= MANY {
                it.look_below(mem::take(&mut pending).into(), root);
            }
        }
        let above = root.ancestors().skip(1).filter(|it| !are_both_worktrees(it, root));
        let above = above.flat_map(|it| ["Cargo.toml", "Cargo.lock"].map(|name| it.join(name)));
        it.above = above.map(|it| (it.clone(), full_stamp(&it))).collect();
        it
    }

    /// Adds what is in a directory of the worktree in `root`, and gives those in it where there is more to look at.
    fn look_into(&mut self, folder: Folder, root: &Path) -> Vec<Folder> {
        let Folder { path: dir, has_moved } = folder;
        let mut below = Vec::new();
        // If somebody created this one before Cargo did, it has no mark.
        let target = dir.join("Cargo.toml").exists().then(|| dir.join("target"));
        let entries = entries(&dir).unwrap_or_else(|_| {
            self.all.insert(dir.clone().into(), never_again());
            Vec::new()
        });
        if entries.iter().any(|it| it.file_name() == ".git") && are_both_worktrees(&dir, root) {
            return below;
        }
        for entry in entries {
            let (path, name) = (entry.path(), entry.file_name());
            let Ok(data) = entry.metadata() else { continue };
            let is_of_emacs = || data.is_symlink() && is_called_as_by_emacs(&path) && !path.exists();
            if Some(&path) == target.as_ref() || name == ".git" && data.is_dir() || is_of_emacs() {
                // Nobody reads this.
            } else if !data.is_dir() {
                if data.is_symlink() {
                    self.links.insert(path.clone());
                }
                if has_moved || data.is_symlink() || came_later(&data) {
                    self.older.push(path.clone());
                }
                self.all.insert(path.into(), stamp_to_read(&data));
            } else if name == "node_modules" || path.join("CACHEDIR.TAG").exists() {
                // `cargo` and others leave this mark in what can be made again.
                self.hidden.insert(path);
            } else {
                below.push(Folder { path, has_moved: has_moved || came_later(&data) });
            }
        }
        self.directories.insert(dir);
        below
    }

    /// Adds all that is below these directories, with several threads. Nearly all of the time goes in asking the system
    /// about each file.
    fn look_below(&mut self, tops: Vec<Folder>, root: &Path) {
        let tops = Mutex::new(tops);
        let next = || tops.lock().unwrap_or_else(PoisonError::into_inner).pop();
        let look = || {
            let mut it = Self::default();
            while let Some(top) = next() {
                let mut pending = vec![top];
                while let Some(dir) = pending.pop() {
                    pending.extend(it.look_into(dir, root));
                }
            }
            it
        };
        thread::scope(|scope| {
            let others: Vec<_> = (1..many::threads()).map(|_| scope.spawn(look)).collect();
            self.add(look());
            others.into_iter().for_each(|it| self.add(it.join().unwrap_or_else(|panic| resume_unwind(panic))));
        });
    }

    /// Adds what somebody has found in other directories.
    fn add(&mut self, mut other: Self) {
        self.all.append(&mut other.all);
        self.links.append(&mut other.links);
        self.older.append(&mut other.older);
        self.directories.append(&mut other.directories);
        self.hidden.append(&mut other.hidden);
    }

    /// How a file was, if it was there and is not a link.
    pub fn get(&self, path: &Path) -> Option<Stamp> {
        self.all.get(path.as_os_str()).filter(|_| !self.is_link(path)).copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Path, Stamp)> {
        self.all.iter().map(|(path, stamp)| (Path::new(path), *stamp))
    }

    /// The directories with a manifest of Cargo.
    pub fn packages(&self) -> impl Iterator<Item = PathBuf> {
        self.iter().filter(|it| it.0.ends_with("Cargo.toml")).filter_map(|it| it.0.parent()).map(Path::to_owned)
    }

    /// Those that came to their place after somebody had written them, alone or with their directory, and the links,
    /// which can lead to one from any time.
    pub fn older(&self) -> &[PathBuf] {
        &self.older
    }

    /// Whether nobody has changed one of them since we looked.
    pub fn is_still(&self, path: &Path) -> bool {
        self.all.get(path.as_os_str()).copied() == fs::symlink_metadata(path).ok().map(|it| stamp_to_read(&it))
    }

    /// Those in a directory and in all that are in it, and the directory if it is a link or nobody could look into it.
    pub fn below(&self, directory: &Path) -> impl Iterator<Item = (&Path, Stamp)> {
        let itself = self.all.get_key_value(directory.as_os_str());
        // With the slash at the end, because `a-b` comes between `a` and what is in it.
        let inside = directory.join("").into_os_string();
        let after = self.all.range(inside.clone()..);
        let below = after.take_while(move |it| it.0.as_bytes().starts_with(inside.as_bytes()));
        itself.into_iter().chain(below).map(|(path, stamp)| (Path::new(path), *stamp))
    }

    pub fn links(&self) -> impl Iterator<Item = &Path> {
        self.links.iter().map(PathBuf::as_path)
    }

    pub fn is_link(&self, path: &Path) -> bool {
        self.links.contains(path)
    }

    pub fn directories(&self) -> &BTreeSet<PathBuf> {
        &self.directories
    }

    pub fn above(&self) -> &Still {
        &self.above
    }

    /// Every file that somebody finds in a directory who goes where the links lead, if we have looked at all of them.
    /// What is `apart` in it does not count, unless a link leads there.
    pub fn reached(&self, directory: &Path, apart: &BTreeSet<PathBuf>) -> Option<Still> {
        let (mut found, mut seen, mut pending) = (Still::default(), HashSet::new(), vec![directory.to_owned()]);
        while let Some(place) = pending.pop() {
            let counts = |it: &Path| place != directory || !apart.iter().any(|apart| it.starts_with(apart));
            let hides = self.hidden.iter().any(|it| it.starts_with(&place) && counts(it));
            if hides || !self.directories.contains(&place) {
                return None;
            }
            for path in self.below(&place).map(|it| it.0).filter(|it| counts(it)) {
                let there = self.links.get(path).and_then(|it| it.canonicalize().ok()).filter(|it| it.is_dir());
                let now = there.is_none().then(|| self.get(path).or_else(|| full_stamp(path))).flatten();
                found.0.insert(path.to_owned(), now);
                pending.extend(there.filter(|it| !seen.contains(it)));
            }
            seen.insert(place);
        }
        Some(found)
    }

    /// Adds the names of a directory and of some of those below it to `key`, because one can be there with nothing in
    /// it.
    fn add_directories(&self, key: &mut Hasher, top: &Path, is_readable: impl Fn(&Path) -> bool) {
        let below = self.directories.range(top.to_owned()..).take_while(|it| it.starts_with(top));
        below.filter(|it| is_readable(it)).for_each(|it| add(key, it, Stamp::default()));
    }

    /// Adds some of these to `key`, with what is behind their links. Nothing if there can be more than we have seen.
    fn add_to<'a>(&self, key: &mut Hasher, some: impl Iterator<Item = (&'a Path, Stamp)>) -> Option<()> {
        for (file, stamp) in some {
            add(key, file, stamp);
            if self.is_link(file) {
                self.add_behind(key, file)?;
            }
        }
        Some(())
    }

    /// Adds what a link leads to. Nothing if that is a directory with more in it than we have seen.
    fn add_behind(&self, key: &mut Hasher, link: &Path) -> Option<()> {
        // It may lead nowhere, and then nobody can read it.
        let Ok(there) = link.canonicalize() else { return Some(()) };
        if there.is_dir() {
            self.reached(&there, &BTreeSet::new())?.add_to(key);
        } else {
            add(key, &there, full_stamp(&there).unwrap_or_default());
        }
        Some(())
    }
}

fn add(key: &mut Hasher, file: &Path, stamp: Stamp) {
    key.update(file.as_os_str().as_bytes()).update(&[0]);
    stamp.iter().for_each(|it| _ = key.update(&it.to_le_bytes()));
}

/// What the tests of each package may read: the files in the directory of the package and those of the workspace that
/// belong to no package, with what is behind their links, and the names of the directories.
///
/// The sources count too, although they are already in the program. An edit that changes no code, such as a comment,
/// leaves the program as it was, and a script that a test starts may look at the text.
pub(super) struct Workspace<'a> {
    root: &'a Path,
    files: &'a Files,
    /// The directories of the packages that have test programs.
    packages: HashSet<PathBuf>,
    /// The name of what belongs to no package. It is the same for all of them, and to go through all the files again
    /// for each test program takes longer than to run it. Nothing if there can be more than we have seen.
    common: Option<blake3::Hash>,
}

impl<'a> Workspace<'a> {
    pub fn new(root: &'a Path, files: &'a Files, packages: HashSet<PathBuf>) -> Self {
        let mut key = Hasher::new();
        // Also the packages that nobody has told us about.
        let all = files.iter().map(|it| it.0).filter(|it| it.as_os_str().as_bytes().ends_with(b"/Cargo.toml"));
        let all: HashSet<&Path> = all.filter_map(Path::parent).collect();
        files.add_directories(&mut key, root, |it| !is_in(it, root, &all));
        // There are only directories there, so what is true of a file is true of those next to it, and they come
        // together.
        let mut last = (None, false);
        let common = files.iter().filter(|(file, _)| {
            if last.0 != Some(file.parent()) {
                last = (Some(file.parent()), is_in(file, root, &all));
            }
            !last.1
        });
        let common = files.add_to(&mut key, common).map(|()| key.finalize());
        Self { root, files, packages, common }
    }

    /// The name of a test program and of all that it depends on, if we know all of it. It starts with that of the
    /// program, which says nothing of those that it can run and are `untold`.
    pub fn name(&self, own_key: Hasher, package: &Path, untold: Vec<PathBuf>) -> Option<String> {
        let own = own_key.finalize();
        let mut key = self.add_files(own_key, package)?;
        Still::built(untold).add_to(&mut key);
        Some(format!("{own}{}", key.finalize()))
    }

    /// Adds to a key the files that the tests of a package may read, if we know them all.
    fn add_files(&self, mut key: Hasher, package: &Path) -> Option<Hasher> {
        if !package.starts_with(self.root) {
            return None;
        }
        key.update(self.common?.as_bytes());
        // Whatever is inside, other projects used as test cases included, except known packages.
        let is_own = |path: &Path| !is_in(path, package, &self.packages);
        self.files.add_directories(&mut key, package, is_own);
        let own = self.files.below(package).filter(|it| is_own(it.0));
        self.files.add_to(&mut key, own)?;
        Some(key)
    }
}

/// Whether a file is in one of these directories, or is one of them. Only those that are below `top` count.
fn is_in<T: Borrow<Path> + Eq + Hash>(file: &Path, top: &Path, directories: &HashSet<T>) -> bool {
    file.ancestors().take_while(|it| *it != top).any(|it| directories.contains(it))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::time::{Duration, SystemTime};

    use super::*;

    struct Tree(tempfile::TempDir);

    impl Tree {
        fn new() -> Self {
            let it = Self(tempfile::tempdir().unwrap());
            for path in [
                "Cargo.toml",
                "Cargo.lock",
                "shared/case.json",
                "a/Cargo.toml",
                "a/src/lib.rs",
                "a/data/in.txt",
                "a/tests/ui/Cargo.toml",
                "a/tests/ui/bad.rs",
                "a/inner/Cargo.toml",
                "a/inner/src/lib.rs",
                "b/Cargo.toml",
                "b/src/lib.rs",
                "target/debug/x",
                "a/target/CACHEDIR.TAG",
                "a/target/debug/x",
                ".git/index",
            ] {
                it.write(path, path);
            }
            it
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        /// The key of package `a`. `a/inner` is a package too.
        fn key(&self) -> Option<blake3::Hash> {
            self.key_of("a")
        }

        fn key_of(&self, package: &str) -> Option<blake3::Hash> {
            let root = &self.0.path().canonicalize().unwrap();
            let packages = ["a", "a/inner"].map(|it| root.join(it)).into();
            let key =
                Workspace::new(root, &Files::read(root), packages).add_files(Hasher::new(), &root.join(package))?;
            Some(key.finalize())
        }

        fn changes_with(&self, path: &str) -> bool {
            let before = self.key();
            assert!(before.is_some() && before == self.key());
            self.write(path, "something longer than any path");
            before != self.key()
        }

        fn link(&self, to: impl AsRef<Path>, at: &str) {
            symlink(to, self.0.path().join(at)).unwrap();
        }
    }

    #[test]
    fn what_a_test_may_read_counts() {
        for path in [
            "a/data/in.txt",
            "a/data/new.txt",
            "a/src/lib.rs",
            "a/Cargo.toml",
            "a/tests/ui/bad.rs",
            // Nobody builds there, because it has no manifest next to it.
            "a/data/target/x",
            "Cargo.lock",
            "shared/case.json",
        ] {
            assert!(Tree::new().changes_with(path), "{path}");
        }
        let tree = Tree::new();
        let before = tree.key();
        fs::remove_file(tree.0.path().join("a/data/in.txt")).unwrap();
        assert_ne!(before, tree.key(), "a file that is gone");
    }

    #[test]
    fn a_directory_with_nothing_in_it_counts_too() {
        for (path, counts) in [
            ("a/data/new", true),
            ("a/tests/ui/new", true),
            ("shared/new", true),
            ("a/inner/new", false),
            ("b/new", false),
            ("a/target/new", false),
        ] {
            let tree = Tree::new();
            let (before, new) = (tree.key(), tree.0.path().join(path));
            fs::create_dir(&new).unwrap();
            assert_eq!(tree.key() != before, counts, "{path}");
            fs::remove_dir(new).unwrap();
            assert_eq!(tree.key(), before, "{path} is gone again");
        }
    }

    #[test]
    fn what_is_above_is_remembered_too() {
        let tree = Tree::new();
        let part = tree.0.path().canonicalize().unwrap().join("a");
        let then = Files::read(&part);
        assert_eq!(Files::read(&part).above().difference(then.above()), None);
        tree.write("Cargo.lock", "something longer than any path");
        let lock = part.with_file_name("Cargo.lock");
        assert_eq!(Files::read(&part).above().difference(then.above()), Some(&*lock));
    }

    #[test]
    fn a_date_that_somebody_puts_back_hides_nothing() {
        let tree = Tree::new();
        let edit = |name: &str| {
            let path = tree.0.path().join(name);
            let date = fs::metadata(&path).unwrap().modified().unwrap();
            // On Linux the clock that dates the files stands still for some milliseconds.
            thread::sleep(Duration::from_millis(20));
            tree.write(name, &name.to_uppercase());
            fs::File::options().write(true).open(&path).unwrap().set_modified(date).unwrap();
        };
        let before = tree.key();
        edit("a/data/in.txt");
        assert_ne!(tree.key(), before);
        let look = || Files::read(&tree.0.path().canonicalize().unwrap().join("a"));
        let before = look();
        edit("Cargo.lock");
        assert!(look().above().difference(before.above()).is_some(), "above it too");
    }

    #[test]
    fn what_is_in_other_packages_or_built_does_not() {
        for path in
            ["a/inner/src/lib.rs", "b/src/lib.rs", "b/new.txt", "target/debug/x", "a/target/debug/x", ".git/index"]
        {
            assert!(!Tree::new().changes_with(path), "{path}");
        }
    }

    #[test]
    fn for_the_package_at_the_top_all_counts_except_the_packages_that_we_know() {
        let tree = Tree::new();
        let changes_with = |path: &str| {
            let before = tree.key_of("");
            assert!(before.is_some() && before == tree.key_of(""));
            tree.write(path, "something longer than any path");
            before != tree.key_of("")
        };
        assert!(changes_with("shared/case.json") && changes_with("b/src/lib.rs"));
        assert!(!changes_with("a/src/lib.rs") && !changes_with("a/inner/src/lib.rs"));
    }

    #[test]
    fn what_is_behind_a_link_counts_too() {
        for (to, at, path) in [
            ("../../b/new.txt", "a/data/link", "b/new.txt"),
            ("../b/src", "a/more", "b/src/lib.rs"),
            ("../../b/src/link", "a/data/link", "b/src/lib.rs"),
            ("../b/src", "a/more", "shared/case.json"),
        ] {
            let tree = Tree::new();
            tree.write("b/new.txt", "");
            tree.link("lib.rs", "b/src/link");
            tree.link("../../shared/case.json", "b/src/other");
            tree.link(to, at);
            assert!(tree.changes_with(path), "{at} leads to {to}");
        }
    }

    #[test]
    fn if_there_can_be_more_than_we_have_seen_nobody_can_tell() {
        let elsewhere = Tree::new();
        let here = |to: &Path, at: &str| {
            let tree = Tree::new();
            tree.link(to, at);
            tree
        };
        assert_eq!(here(elsewhere.0.path(), "a/data/link").key(), None);
        assert_eq!(here("target".as_ref(), "a/more").key(), None, "nobody has looked in there");
        assert_eq!(here(elsewhere.0.path(), "linked").key_of("linked"), None, "it is the package");
        assert_eq!(Tree::new().key_of("/work/b"), None);
        // What Cargo builds may be on another disk, and nobody reads it.
        let tree = Tree::new();
        fs::remove_dir_all(tree.0.path().join("target")).unwrap();
        let before = tree.key();
        tree.link(elsewhere.0.path(), "target");
        assert!(before.is_some() && tree.key() == before);
        // This one leads nowhere until somebody writes there.
        tree.link("nothing", "a/data/link");
        assert!(tree.changes_with("a/data/nothing"));
    }

    #[test]
    fn a_stamp_changes_with_the_file() {
        let tree = Tree::new();
        let path = tree.0.path().join("Cargo.lock");
        let before = stamp(&path);
        assert!(before.is_some());
        tree.write("Cargo.lock", "Cargo.lock");
        assert_ne!(stamp(&path), before, "same text, written again");
        assert_eq!(stamp(&tree.0.path().join("nothing")), None);
    }

    #[test]
    fn what_cargo_copies_again_is_the_same_and_what_somebody_writes_is_not() {
        let tree = Tree::new();
        let [program, copy, gone] = ["program", "copy", "gone"].map(|it| tree.0.path().join(it));
        fs::write(&program, "program").unwrap();
        let date = |path: &Path, date| fs::File::options().write(true).open(path).unwrap().set_modified(date).unwrap();
        let then = SystemTime::now() - Duration::from_secs(60);
        date(&program, then);
        let built = Still::built([program.clone(), gone.clone()]);
        fs::write(&copy, "program").unwrap();
        date(&copy, then);
        fs::rename(&copy, &program).unwrap();
        assert_eq!(built.touched(), None);
        fs::write(&gone, "").unwrap();
        assert_eq!(built.touched(), Some(gone.clone()));
        fs::remove_file(&gone).unwrap();
        fs::write(&program, "PROGRAM").unwrap();
        assert_eq!(built.touched(), Some(program));
    }

    #[test]
    fn two_moments_can_be_compared() {
        let still = |all: &[(&str, Option<Stamp>)]| all.iter().map(|it| (it.0.into(), it.1)).collect::<Still>();
        let name = |it: &Still| {
            let mut key = Hasher::new();
            it.add_to(&mut key);
            key.finalize()
        };
        let (one, other) = (Some([1, 0, 0, 0]), Some([2, 0, 0, 0]));
        let then = still(&[("a", one), ("b", one), ("c", None)]);
        assert_eq!(then.difference(&then), None);
        for (now, different) in [
            (still(&[("a", one), ("b", other), ("c", None)]), "b"),
            (still(&[("a", one), ("b", one), ("c", one)]), "c"),
            (still(&[("a", one), ("c", None)]), "b"),
            (still(&[("a", one), ("b", one), ("c", None), ("d", one)]), "d"),
            (still(&[("a", one), ("bb", one), ("c", None)]), "bb"),
        ] {
            assert_eq!(now.difference(&then), Some(Path::new(different)));
            assert_ne!(name(&now), name(&then), "{different}");
        }
        let together: Still = [&then, &still(&[("d", one)])].into_iter().collect();
        assert_eq!((together.get(Path::new("c")), together.get(Path::new("d"))), (None, one));
        assert_eq!(together.difference(&then), Some(Path::new("d")));
    }

    /// As agents have them. In a submodule a file says where Git keeps its things too, and that is a part of this one.
    #[test]
    fn what_somebody_does_in_a_worktree_inside_of_this_one_is_not_seen_here() {
        let tree = Tree::new();
        tree.write(".git/worktrees/one/commondir", "../..\n");
        tree.write(".git/modules/sub/HEAD", "");
        let root = tree.0.path().canonicalize().unwrap();
        tree.write("a/one/.git", &format!("gitdir: {}\n", root.join(".git/worktrees/one").display()));
        tree.write("a/sub/.git", "gitdir: ../../.git/modules/sub\n");
        assert!(!tree.changes_with("a/one/src/lib.rs") && tree.changes_with("a/sub/src/lib.rs"));
        let files = Files::read(&root);
        assert_eq!(["a/one", "a/sub"].map(|it| files.directories().contains(&root.join(it))), [false, true]);
        assert_eq!(files.reached(&root.join("a/one"), &BTreeSet::new()), None, "if a link leads there");

        // For whoever is in there, what is above is of somebody else.
        let look = |part: &str| Files::read(&root.join(part));
        let before = ["a/one", "a/sub"].map(look);
        assert_eq!(before[0].all.len(), 2);
        tree.write("Cargo.lock", "something longer than any path");
        let differs = |at: usize, part: &str| look(part).above().difference(before[at].above()).is_some();
        assert!(!differs(0, "a/one") && differs(1, "a/sub"));
    }

    #[test]
    fn it_goes_where_links_lead_if_it_has_been_there() {
        let tree = Tree::new();
        let root = tree.0.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("b/web/node_modules/x")).unwrap();
        for (there, link) in [
            ("../a", "shared/link"),
            ("../../shared", "a/src/up"),
            ("lib.rs", "a/src/other.rs"),
            ("gone", "b/src/link"),
        ] {
            symlink(there, root.join(link)).unwrap();
        }
        let reached = |directory: &str, apart: &[&str]| {
            let all =
                Files::read(&root).reached(&root.join(directory), &apart.iter().map(|it| root.join(it)).collect());
            all.map(|all| all.iter().map(|it| it.0.strip_prefix(&root).unwrap().display().to_string()).collect())
        };
        let list = |all: &[&str]| Some(all.iter().map(|it| (*it).to_owned()).collect::<Vec<_>>());
        assert_eq!(reached("b/src", &[]), list(&["b/src/lib.rs", "b/src/link"]));
        let a = ["Cargo.toml", "data/in.txt", "inner/Cargo.toml", "inner/src/lib.rs", "src/lib.rs", "src/other.rs"];
        let a = a.iter().chain(&["src/up", "tests/ui/Cargo.toml", "tests/ui/bad.rs"]).map(|it| format!("a/{it}"));
        let all: Vec<_> = a.chain(["shared/case.json".into(), "shared/link".into()]).collect();
        assert_eq!(reached("a", &[]).as_ref(), Some(&all));
        assert_eq!(reached("shared", &["a"]).as_ref(), Some(&all), "a link leads there");
        assert_eq!(reached("a/tests", &["a/tests/ui"]), list(&[]));
        assert_eq!((reached("b", &[]), reached("b", &["b/web"]).map(|it| it.len())), (None, Some(3)));

        let files = Files::read(&root);
        let all = files.reached(&root.join("a/src"), &BTreeSet::new()).unwrap();
        assert_eq!(all.get(&root.join("a/src/other.rs")), all.get(&root.join("a/src/lib.rs")), "what it leads to");
        symlink("../../target", root.join("b/src/away")).unwrap();
        assert_eq!(reached("b/src", &[]), None, "we do not look there");
    }

    /// Then several threads look into them.
    #[test]
    fn it_finds_all_that_there_is_in_a_worktree_with_many_directories() {
        let tree = Tree::new();
        let root = tree.0.path().canonicalize().unwrap();
        let few = Files::read(&root);
        for number in 0..2 * MANY {
            tree.write(&format!("many/{number}/src/deep/file"), "");
            tree.write(&format!("many/{number}/node_modules/file"), "");
            tree.link("src", &format!("many/{number}/link"));
        }
        let files = Files::read(&root);
        let more = |few: usize, each: usize| few + 2 * MANY * each;
        assert_eq!(files.all.len(), more(few.all.len(), 2));
        assert_eq!(files.links.len(), more(few.links.len(), 1));
        assert_eq!(files.hidden.len(), more(few.hidden.len(), 1));
        assert_eq!(files.directories.len(), more(few.directories.len() + 1, 3));
        assert!(files.iter().all(|it| files.is_still(it.0)));

        thread::sleep(Duration::from_millis(20));
        fs::rename(root.join("many"), root.join("moved")).unwrap();
        let files = Files::read(&root);
        let came = files.older().iter().filter(|it| it.starts_with(root.join("moved")));
        assert_eq!(came.count(), more(0, 2), "every thread knows that it came with its directory");
    }

    #[test]
    fn a_directory_is_not_mixed_with_those_that_begin_like_it() {
        let tree = Tree::new();
        ["a-b/in.txt", "a.txt", "a b/in.txt", "ab/in.txt"].iter().for_each(|it| tree.write(it, ""));
        let root = tree.0.path().canonicalize().unwrap();
        let mut files = Files::read(&root);
        let names =
            |all: Vec<&Path>| all.iter().map(|it| it.strip_prefix(&root).unwrap().to_owned()).collect::<Vec<_>>();
        let below = |files: &Files, directory: &str| names(files.below(&root.join(directory)).map(|it| it.0).collect());
        assert_eq!(below(&files, "a-b"), [Path::new("a-b/in.txt")]);
        let in_a = names(files.iter().map(|it| it.0).filter(|it| it.starts_with(root.join("a"))).collect());
        assert_eq!((in_a.len(), below(&files, "a")), (7, in_a.clone()));
        assert_eq!(below(&files, "").len(), files.all.len());
        assert_eq!(files.below(Path::new("/")).count(), files.all.len());

        // Nobody could look into this one, so what is in it is never the same as before.
        files.all.insert(root.join("a").into(), never_again());
        assert_eq!(below(&files, "a").len(), in_a.len() + 1);
    }

    #[test]
    fn it_knows_what_it_does_not_see() {
        let tree = Tree::new();
        let root = tree.0.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("b/web/node_modules/x")).unwrap();
        symlink("../a", root.join("shared/link")).unwrap();
        symlink("lib.rs", root.join("a/src/other.rs")).unwrap();
        let files = Files::read(&root);
        assert!(files.get(&root.join("a/src/lib.rs")).is_some());
        assert_eq!(files.get(&root.join("a/src/other.rs")), None, "it is a link");
        let below: Vec<_> = files.below(&root.join("a/src")).map(|it| it.0.to_owned()).collect();
        assert_eq!(below, ["a/src/lib.rs", "a/src/other.rs"].map(|it| root.join(it)));
        assert!(
            files.directories().contains(&root.join("b/web")) && !files.directories().contains(&root.join("target"))
        );
    }
}
