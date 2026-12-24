//! The files that a test may read while it runs, and whether any of them has changed.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, DirEntry, Metadata};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};

use blake3::Hasher;
use serde::{Deserialize, Serialize};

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

/// How something is to which a link leads.
fn behind(link: &Path) -> Option<Stamp> {
    fs::metadata(link).ok().map(|it| stamp_to_read(&it))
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

/// What is in a directory. If it is there and nobody can look into it now, as when there are too many files open, that is
/// not the same as nothing.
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

/// Every file of a worktree with its stamp, except what tools build or download.
#[derive(Default)]
pub(super) struct Files {
    all: BTreeMap<PathBuf, Stamp>,
    /// Those that are links. Their stamps are their own, and not of what they lead to.
    links: BTreeSet<PathBuf>,
    /// Every directory where we have looked.
    directories: BTreeSet<PathBuf>,
    /// What we have not looked at and is not from Cargo or Git.
    hidden: BTreeSet<PathBuf>,
    /// The manifests and lock files above, if it is a part of a larger workspace.
    above: Still,
}

impl Files {
    pub fn read(root: &Path) -> Self {
        let (mut it, mut pending) = (Self::default(), vec![root.to_owned()]);
        while let Some(dir) = pending.pop() {
            // If somebody created this one before Cargo did, it has no mark.
            let target = dir.join("Cargo.toml").exists().then(|| dir.join("target"));
            let entries = entries(&dir).unwrap_or_else(|_| {
                it.all.insert(dir.clone(), never_again());
                Vec::new()
            });
            for entry in entries {
                let (path, name) = (entry.path(), entry.file_name());
                let Ok(data) = entry.metadata() else { continue };
                if Some(&path) == target.as_ref() || name == ".git" && data.is_dir() {
                    // Nobody reads this.
                } else if !data.is_dir() {
                    if data.is_symlink() {
                        it.links.insert(path.clone());
                    }
                    it.all.insert(path, stamp_to_read(&data));
                } else if name == "node_modules" || path.join("CACHEDIR.TAG").exists() {
                    // `cargo` and others leave this mark in what can be made again.
                    it.hidden.insert(path);
                } else {
                    pending.push(path);
                }
            }
            it.directories.insert(dir);
        }
        let above = root.ancestors().skip(1).flat_map(|it| ["Cargo.toml", "Cargo.lock"].map(|name| it.join(name)));
        it.above = above.map(|it| (it.clone(), stamp(&it))).collect();
        it
    }

    /// How a file was, if it was there and is not a link.
    pub fn get(&self, path: &Path) -> Option<Stamp> {
        self.all.get(path).filter(|_| !self.links.contains(path)).copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Path, Stamp)> {
        self.all.iter().map(|(path, stamp)| (path.as_path(), *stamp))
    }

    /// Whether nobody has changed one of them since we looked.
    pub fn is_still(&self, path: &Path) -> bool {
        self.all.get(path).copied() == fs::symlink_metadata(path).ok().map(|it| stamp_to_read(&it))
    }

    /// Those in a directory and in all that are in it.
    pub fn below(&self, directory: &Path) -> impl Iterator<Item = (&Path, Stamp)> {
        let after = self.all.range(directory.to_owned()..);
        after.take_while(move |it| it.0.starts_with(directory)).map(|(path, stamp)| (path.as_path(), *stamp))
    }

    pub fn links(&self) -> impl Iterator<Item = &Path> {
        self.links.iter().map(PathBuf::as_path)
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
                let now = there.is_none().then(|| self.get(path).or_else(|| behind(path))).flatten();
                found.0.insert(path.to_owned(), now);
                pending.extend(there.filter(|it| !seen.contains(it)));
            }
            seen.insert(place);
        }
        Some(found)
    }

    /// Adds to `key` what a test of a package may read: the files in the directory of the package and
    /// those of the workspace that belong to no package, with what is behind their links. Not what belongs to
    /// `others`. Nothing if there can be more than we have seen.
    ///
    /// The sources count too, although they are already in the program. An edit that changes no code, such as a comment,
    /// leaves the program as it was, and a script that a test starts may look at the text.
    pub fn add_to(&self, key: &mut Hasher, root: &Path, package: &Path, others: &[&Path]) -> Option<()> {
        if !package.starts_with(root) {
            return None;
        }
        // Other packages of the workspace, even those that nobody has told us about.
        let foreign: HashSet<&Path> =
            self.all.keys().filter(|it| it.ends_with("Cargo.toml")).filter_map(|it| it.parent()).collect();
        let is_foreign =
            |file: &Path| file.ancestors().skip(1).take_while(|it| *it != root).any(|it| foreign.contains(it));
        for (file, stamp) in &self.all {
            let readable = if file.starts_with(package) {
                // Whatever is inside, other projects used as test cases included, except known packages.
                !others.iter().any(|it| it.starts_with(package) && *it != package && file.starts_with(it))
            } else {
                !is_foreign(file)
            };
            if readable {
                add(key, file, *stamp);
                if self.links.contains(file) {
                    self.add_behind(key, file)?;
                }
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
            add(key, &there, behind(&there).unwrap_or_default());
        }
        Some(())
    }
}

fn add(key: &mut Hasher, file: &Path, stamp: Stamp) {
    key.update(file.as_os_str().as_bytes()).update(&[0]);
    stamp.iter().for_each(|it| _ = key.update(&it.to_le_bytes()));
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::thread;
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
            let mut key = Hasher::new();
            Files::read(root).add_to(&mut key, root, &root.join(package), &[&root.join("a/inner")])?;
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
    fn a_date_that_somebody_puts_back_hides_nothing() {
        let (tree, name) = (Tree::new(), "a/data/in.txt");
        let path = tree.0.path().join(name);
        let (before, date) = (tree.key(), fs::metadata(&path).unwrap().modified().unwrap());
        // On Linux the clock that dates the files stands still for some milliseconds.
        thread::sleep(Duration::from_millis(20));
        tree.write(name, &name.to_uppercase());
        fs::File::options().write(true).open(&path).unwrap().set_modified(date).unwrap();
        assert_ne!(tree.key(), before);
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
        ] {
            assert_eq!(now.difference(&then), Some(Path::new(different)));
            assert_ne!(name(&now), name(&then), "{different}");
        }
        let together: Still = [&then, &still(&[("d", one)])].into_iter().collect();
        assert_eq!((together.get(Path::new("c")), together.get(Path::new("d"))), (None, one));
        assert_eq!(together.difference(&then), Some(Path::new("d")));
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
