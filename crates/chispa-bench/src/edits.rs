//! Changes to the source, made and undone as an editor would: only the files that change are written,
//! and they get the time at which they were saved, also when a change is undone.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::source::git;

/// A patch, ready to be applied many times without starting any program.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    files: Vec<Touched>,
    vary: Option<String>,
}

/// One file, before and after. A file that does not exist has no content.
#[derive(Debug, Clone, PartialEq)]
struct Touched {
    path: PathBuf,
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
}

impl Change {
    /// Reads a patch by applying it once in a worktree where nobody builds. It leaves it as it was.
    pub fn read(patch: &Path, vary: Option<&str>, worktree: &Path) -> Result<Self, String> {
        Self::apply_once(patch, vary, worktree).map_err(|error| format!("{}: {error}", patch.display()))
    }

    fn apply_once(patch: &Path, vary: Option<&str>, worktree: &Path) -> Result<Self, String> {
        let text = |error: io::Error| error.to_string();
        // Git runs in the worktree, and the path may be relative to where we are.
        let patch = patch.canonicalize().map_err(text)?;
        git(worktree, &[OsStr::new("apply"), OsStr::new("--index"), patch.as_os_str()])?;
        let names = git(worktree, &["diff", "--cached", "--name-only", "--no-renames", "-z", "HEAD"])?;
        let names = names.split(|byte| *byte == 0).filter(|name| !name.is_empty());
        let paths: Vec<PathBuf> = names.map(|name| PathBuf::from(OsStr::from_bytes(name))).collect();
        let contents = || paths.iter().map(|path| content(&worktree.join(path))).collect::<io::Result<Vec<_>>>();
        let after = contents().map_err(text)?;
        git(worktree, &["reset", "--quiet", "--hard"])?;
        let before = contents().map_err(text)?;
        if let Some(vary) = vary {
            let has = |contents: &[Option<Vec<u8>>]| contents.iter().flatten().any(|it| find(it, vary).is_some());
            if !has(&after) {
                return Err(format!("it does not write `{vary}`, so it cannot vary"));
            }
            if has(&before) {
                return Err(format!("`{vary}` was already there: vary something that only the patch has"));
            }
        }
        let files = paths.into_iter().zip(before.into_iter().zip(after));
        let files = files.map(|(path, (before, after))| Touched { path, before, after }).collect();
        Ok(Self { files, vary: vary.map(str::to_owned) })
    }

    /// Makes the change. If it varies, each number gives a different one.
    pub fn make(&self, source: &Path, number: u64) -> io::Result<()> {
        self.files.iter().try_for_each(|file| match (&file.after, &self.vary) {
            (Some(text), Some(vary)) => save(&source.join(&file.path), Some(&varied(text, vary, number))),
            (text, _) => save(&source.join(&file.path), text.as_deref()),
        })
    }

    /// Goes back to how it was before.
    pub fn undo(&self, source: &Path) -> io::Result<()> {
        self.files.iter().try_for_each(|file| save(&source.join(&file.path), file.before.as_deref()))
    }
}

/// How many different numbers can take the place of this one without changing its length.
pub fn variations(vary: &str) -> u64 {
    9 * smallest(vary)
}

/// The smallest number with as many digits.
fn smallest(vary: &str) -> u64 {
    10_u64.saturating_pow(u32::try_from(vary.len().saturating_sub(1)).unwrap_or(u32::MAX)).min(u64::MAX / 9)
}

/// Writes a number in the place of `vary`, wherever it is.
fn varied(text: &[u8], vary: &str, number: u64) -> Vec<u8> {
    let number = (smallest(vary) + number % variations(vary)).to_string();
    let (mut written, mut rest) = (Vec::with_capacity(text.len()), text);
    while let Some(at) = find(rest, vary) {
        written.extend_from_slice(&rest[..at]);
        written.extend_from_slice(number.as_bytes());
        rest = &rest[at + vary.len()..];
    }
    written.extend_from_slice(rest);
    written
}

fn find(text: &[u8], word: &str) -> Option<usize> {
    text.windows(word.len()).position(|window| window == word.as_bytes())
}

fn content(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        read => read.map(Some),
    }
}

fn save(path: &Path, content: Option<&[u8]>) -> io::Result<()> {
    let Some(content) = content else { return fs::remove_file(path) };
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    fs::write(path, content)
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use tempfile::TempDir;

    use super::*;
    use crate::source::Repository;
    use crate::testing::{PATCH, Tiny};

    fn change(patch: &str, vary: Option<&str>) -> (Result<Change, String>, TempDir, PathBuf) {
        let tiny = Tiny::new();
        let ours = tempfile::tempdir().unwrap();
        let repository = Repository::clone_from(tiny.path(), &tiny.commit, ours.path().join("clone")).unwrap();
        let tree = ours.path().join("tree");
        repository.check_out(&tree).unwrap();
        let (_kept, patch) = tiny.patch(patch);
        let change = Change::read(&patch, vary, &tree);
        // The clone borrows its objects from the original, and nobody needs them any more.
        (change, ours, tree)
    }

    fn read(tree: &Path) -> [Option<String>; 4] {
        ["src/one.txt", "src/two.txt", "old.txt", "new/three.txt"].map(|name| fs::read_to_string(tree.join(name)).ok())
    }

    const BEFORE: [Option<&str>; 4] = [Some("one\nlimit = 7\nend\n"), Some("two\n"), Some("old\n"), None];

    #[test]
    fn a_patch_can_be_made_and_undone() {
        let (change, _kept, tree) = change(PATCH, None);
        let change = change.unwrap();
        assert_eq!(read(&tree), BEFORE.map(|it| it.map(str::to_owned)), "reading it changes nothing");
        for _ in 0..2 {
            change.make(&tree, 0).unwrap();
            let after = [Some("one\nlimit = 4242\nend\n"), Some("two\n"), None, Some("three\n")];
            assert_eq!(read(&tree), after.map(|it| it.map(str::to_owned)));
            change.undo(&tree).unwrap();
            assert_eq!(read(&tree), BEFORE.map(|it| it.map(str::to_owned)));
        }
    }

    /// Cargo looks at the time of a file. If undoing gave the old time back, it would keep the build of the change.
    #[test]
    fn files_get_the_time_at_which_they_are_saved() {
        let (change, _kept, tree) = change(PATCH, None);
        let change = change.unwrap();
        let time = |name: &str| fs::metadata(tree.join(name)).unwrap().modified().unwrap();
        let old = SystemTime::now() - std::time::Duration::from_secs(3600);
        for name in ["src/one.txt", "src/two.txt"] {
            fs::File::options().write(true).open(tree.join(name)).unwrap().set_modified(old).unwrap();
        }
        let untouched = time("src/two.txt");
        change.make(&tree, 0).unwrap();
        let made = time("src/one.txt");
        change.undo(&tree).unwrap();
        assert!(made > old + std::time::Duration::from_secs(3000));
        assert!(time("src/one.txt") >= made, "some systems only count milliseconds");
        assert_eq!(time("src/two.txt"), untouched);
    }

    #[test]
    fn a_change_that_varies_is_never_the_same() {
        let (change, _kept, tree) = change(PATCH, Some("4242"));
        let change = change.unwrap();
        let mut seen = std::collections::BTreeSet::new();
        for number in 0..5 {
            change.make(&tree, number).unwrap();
            let text = read(&tree)[0].clone().unwrap();
            assert_eq!(text.len(), "one\nlimit = 4242\nend\n".len());
            assert!(seen.insert(text));
            change.undo(&tree).unwrap();
        }
        assert_eq!(read(&tree), BEFORE.map(|it| it.map(str::to_owned)));
        assert_eq!((variations("4242"), variations("1")), (9000, 9));
    }

    #[test]
    fn a_patch_that_does_not_fit_is_an_error() {
        assert!(change(&PATCH.replace("limit = 7", "limit = 8"), None).0.is_err());
        assert!(change(PATCH, Some("9999")).0.unwrap_err().contains("9999"), "nothing to vary");
        assert!(change("", None).0.is_err());
    }

    #[test]
    fn what_varies_cannot_be_part_of_what_was_there() {
        let patch = PATCH.replace("+three", "+7");
        assert!(change(&patch, Some("7")).0.unwrap_err().contains("already"));
    }
}
