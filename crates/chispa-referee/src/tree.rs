//! The files of one version, and how to put them in a directory.

use std::collections::BTreeMap;
use std::fs::{self, File, Permissions};
use std::io;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

/// Every file, by its path from the root.
pub type Tree = BTreeMap<PathBuf, Entry>;

/// What a path holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A file.
    File(Vec<u8>),
    /// A file that can be run.
    Program(Vec<u8>),
    /// A symbolic link, and where it goes.
    Link(PathBuf),
}

/// What happens to the time of a file that changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Times {
    /// It is the time of the change, as when an editor saves.
    New,
    /// It stays as it was, so that the file looks the same from outside.
    Kept,
    /// It is new, and so is the file: many editors write another one and give it the name. On a disk that only writes
    /// whole seconds nothing else may show that it is not the same.
    NewToo,
}

/// Where a file is written that will take the place of another one. A macro that lists a folder must not see it there.
const DRAFT: &str = ".draft";

/// Takes a directory from one version to another. What neither of them has is left alone.
pub fn change(directory: &Path, before: &Tree, after: &Tree, times: Times) -> io::Result<()> {
    for path in before.keys().filter(|path| !after.contains_key(*path)) {
        remove(directory, path)?;
    }
    let changed = after.iter().filter(|(path, entry)| before.get(*path) != Some(*entry));
    changed.into_iter().try_for_each(|(path, entry)| {
        let path = directory.join(path);
        if times != Times::NewToo {
            return write(&path, entry, times);
        }
        let draft = directory.join(DRAFT);
        write(&draft, entry, times)?;
        fs::create_dir_all(path.parent().unwrap_or(&path))?;
        fs::rename(draft, path)
    })
}

/// Removes a file, and the directories that have nothing else, as Git does.
fn remove(directory: &Path, path: &Path) -> io::Result<()> {
    fs::remove_file(directory.join(path))?;
    let mut parents = path.ancestors().skip(1).filter(|parent| !parent.as_os_str().is_empty());
    while parents.next().is_some_and(|parent| fs::remove_dir(directory.join(parent)).is_ok()) {}
    Ok(())
}

fn write(path: &Path, entry: &Entry, times: Times) -> io::Result<()> {
    let known = fs::symlink_metadata(path).ok();
    let is_link = |entry: &Entry| matches!(entry, Entry::Link(_));
    if known.as_ref().is_some_and(|known| known.is_symlink() || is_link(entry)) {
        fs::remove_file(path)?;
    }
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    let (content, mode) = match entry {
        Entry::File(content) => (content, 0o644),
        Entry::Program(content) => (content, 0o755),
        Entry::Link(target) => return symlink(target, path),
    };
    fs::write(path, content)?;
    fs::set_permissions(path, Permissions::from_mode(mode))?;
    match known.filter(|_| times == Times::Kept) {
        Some(known) => File::options().write(true).open(path)?.set_modified(known.modified()?),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;

    use super::*;

    fn tree(files: &[(&str, &str)]) -> Tree {
        files.iter().map(|(path, text)| (path.into(), Entry::File(text.as_bytes().into()))).collect()
    }

    fn written(before: &Tree, after: &Tree, times: Times) -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        change(directory.path(), &Tree::new(), before, Times::New).unwrap();
        fs::write(directory.path().join("Cargo.lock"), "made by a build").unwrap();
        change(directory.path(), before, after, times).unwrap();
        directory
    }

    #[test]
    fn a_directory_ends_with_the_files_of_the_version_and_those_nobody_knows() {
        let before = tree(&[("a/one.rs", "1"), ("a/b/two.rs", "2"), ("same.rs", "s")]);
        let after = tree(&[("a/one.rs", "changed"), ("a/b", "it was a directory"), ("same.rs", "s")]);
        let directory = written(&before, &after, Times::New);
        let text = |path: &str| fs::read_to_string(directory.path().join(path)).unwrap();
        assert_eq!(text("a/one.rs"), "changed");
        assert_eq!(text("a/b"), "it was a directory");
        assert_eq!(text("same.rs"), "s");
        assert_eq!(text("Cargo.lock"), "made by a build");
    }

    #[test]
    fn only_what_changes_gets_a_new_time_and_only_if_asked() {
        let (before, after) = (tree(&[("a", "1"), ("b", "1")]), tree(&[("a", "2"), ("b", "1")]));
        for (times, changes) in [(Times::New, true), (Times::Kept, false)] {
            let directory = tempfile::tempdir().unwrap();
            let time = |name: &str| fs::metadata(directory.path().join(name)).unwrap().modified().unwrap();
            change(directory.path(), &Tree::new(), &before, Times::New).unwrap();
            let (a, b) = (time("a"), time("b"));
            change(directory.path(), &before, &after, times).unwrap();
            assert_eq!(fs::read_to_string(directory.path().join("a")).unwrap(), "2");
            assert_eq!((time("a") != a, time("b") != b), (changes, false), "{times:?}");
        }
    }

    #[test]
    fn some_editors_leave_another_file_with_the_same_name() {
        let (before, after) = (tree(&[("a", "1"), ("b", "1")]), tree(&[("a", "2"), ("b", "1"), ("new/c", "3")]));
        for (times, is_another) in [(Times::New, false), (Times::Kept, false), (Times::NewToo, true)] {
            let directory = tempfile::tempdir().unwrap();
            let file = |name: &str| fs::metadata(directory.path().join(name)).unwrap().ino();
            change(directory.path(), &Tree::new(), &before, Times::New).unwrap();
            let (a, b) = (file("a"), file("b"));
            change(directory.path(), &before, &after, times).unwrap();
            let text = |name: &str| fs::read_to_string(directory.path().join(name)).unwrap();
            assert_eq!((text("a"), text("new/c")), ("2".into(), "3".into()));
            assert_eq!((file("a") != a, file("b") != b), (is_another, false), "{times:?}");
            assert!(!directory.path().join(DRAFT).exists());
        }
    }

    #[test]
    fn programs_can_be_run_and_links_are_links() {
        let after = Tree::from([
            ("run.sh".into(), Entry::Program(b"#!/bin/sh".into())),
            ("link".into(), Entry::Link("run.sh".into())),
        ]);
        let directory = written(&tree(&[("link", "it was a file")]), &after, Times::New);
        let mode = fs::metadata(directory.path().join("run.sh")).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
        assert_eq!(fs::read_link(directory.path().join("link")).unwrap(), Path::new("run.sh"));
    }
}
