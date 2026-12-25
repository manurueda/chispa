//! Copies of the workload to work on. The repository of the user is only read.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Our own clone of the workload, from which every directory of source comes.
#[derive(Debug)]
pub struct Repository {
    path: PathBuf,
    commit: String,
    /// Those that the original has inside, by where they are.
    submodules: Vec<(String, Repository)>,
}

impl Repository {
    /// Clones it into `to`. It borrows the objects of the original, so this is fast. Tests can read the submodules, so
    /// those that somebody has fetched come too. The others are empty folders in the original, and here.
    pub fn clone_from(original: &Path, commit: &str, to: PathBuf) -> Result<Self, String> {
        let clone = ["clone", "--quiet", "--shared", "--no-checkout", "--"].map(OsStr::new);
        git(Path::new("."), &[&clone[..], &[original.as_os_str(), to.as_os_str()]].concat())?;
        git(&to, &["cat-file", "-e", &format!("{commit}^{{commit}}")])
            .map_err(|_| format!("{} does not have the commit {commit}", original.display()))?;
        let is_fetched = |(at, _): &(String, String)| original.join(at).join(".git").exists();
        let clone = |(at, commit): (String, String)| {
            Self::clone_from(&original.join(&at), &commit, to.join(&at)).map(|it| (at, it))
        };
        let submodules = submodules_of(&to, commit)?.into_iter().filter(is_fetched).map(clone);
        let submodules = submodules.collect::<Result<_, _>>()?;
        Ok(Self { path: to, commit: commit.to_owned(), submodules })
    }

    /// Makes a new worktree with the files of the commit.
    pub fn check_out(&self, to: &Path) -> Result<(), String> {
        let add = ["worktree", "add", "--quiet", "--detach"].map(OsStr::new);
        git(&self.path, &[&add[..], &[to.as_os_str(), OsStr::new(&self.commit)]].concat())?;
        self.submodules.iter().try_for_each(|(at, it)| it.check_out(&to.join(at)))
    }
}

/// The submodules of a commit: where each one is, and which commit of it.
fn submodules_of(repository: &Path, commit: &str) -> Result<Vec<(String, String)>, String> {
    let files = String::from_utf8_lossy(&git(repository, &["ls-tree", "-r", "-z", commit])?).into_owned();
    // The mode, what it is, and its name, and then where it is.
    let submodule = |line: &str| {
        let (what, at) = line.split_once('\t')?;
        Some((at.to_owned(), what.strip_prefix("160000 commit ")?.to_owned()))
    };
    Ok(files.split('\0').filter_map(submodule).collect())
}

/// Runs Git as if nobody had configured it, so that everybody gets the same files.
pub(crate) fn git<A: AsRef<OsStr>>(at: &Path, arguments: &[A]) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    command.current_dir(at).args(arguments).stdin(Stdio::null());
    for (name, _) in std::env::vars_os().filter(|(name, _)| name.as_encoded_bytes().starts_with(b"GIT_")) {
        command.env_remove(name);
    }
    command.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null");
    chispa_process::ask(&mut command).map_err(|error| format!("git: {error}"))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::testing::Tiny;

    fn files(at: &Path) -> Vec<String> {
        let mut files: Vec<String> =
            fs::read_dir(at).unwrap().map(|it| it.unwrap().file_name().into_string().unwrap()).collect();
        files.sort();
        files
    }

    #[test]
    fn a_worktree_has_the_files_of_the_commit_and_not_later_ones() {
        let tiny = Tiny::new();
        fs::write(tiny.path().join("old.txt"), "changed and not committed").unwrap();
        let ours = tempfile::tempdir().unwrap();
        let repository = Repository::clone_from(tiny.path(), &tiny.commit, ours.path().join("clone")).unwrap();
        for name in ["first", "second"] {
            let tree = ours.path().join(name);
            repository.check_out(&tree).unwrap();
            assert_eq!(files(&tree), [".git", "old.txt", "src"]);
            assert_eq!(fs::read_to_string(tree.join("old.txt")).unwrap(), "old\n");
        }
    }

    /// Commits a clone of another repository as a submodule.
    fn put_inside(outer: &Path, at: &str, inner: &Path) -> String {
        let who = ["-c", "user.name=Nobody", "-c", "user.email=nobody@example.com"];
        git(outer, &["clone", "--quiet", inner.to_str().unwrap(), at]).unwrap();
        git(outer, &["add", at]).unwrap();
        git(outer, &[&who[..], &["commit", "--quiet", "-m", at]].concat()).unwrap();
        String::from_utf8(git(outer, &["rev-parse", "HEAD"]).unwrap()).unwrap().trim().to_owned()
    }

    #[test]
    fn a_worktree_has_the_submodules_that_somebody_has_fetched() {
        let [one, two, three] = [(); 3].map(|()| Tiny::new());
        put_inside(two.path(), "three", three.path());
        put_inside(one.path(), "nobody/wants", three.path());
        let commit = put_inside(one.path(), "deep/two", two.path());
        // As after `git submodule update --init --recursive deep`.
        git(&one.path().join("deep/two"), &["clone", "--quiet", three.path().to_str().unwrap(), "three"]).unwrap();
        fs::remove_dir_all(one.path().join("nobody/wants")).unwrap();
        fs::create_dir(one.path().join("nobody/wants")).unwrap();

        let ours = tempfile::tempdir().unwrap();
        let repository = Repository::clone_from(one.path(), &commit, ours.path().join("clone")).unwrap();
        for name in ["first", "second"] {
            let tree = ours.path().join(name);
            repository.check_out(&tree).unwrap();
            assert_eq!(files(&tree.join("deep/two")), [".git", "old.txt", "src", "three"]);
            assert_eq!(files(&tree.join("deep/two/three")), [".git", "old.txt", "src"]);
            assert_eq!(files(&tree.join("nobody/wants")), [""; 0]);
            assert_eq!(git(&tree, &["status", "--porcelain"]).unwrap(), b"", "it is the commit, and nothing else");
        }
    }

    #[test]
    fn the_original_does_not_notice() {
        let tiny = Tiny::new();
        let before = files(&tiny.path().join(".git"));
        let ours = tempfile::tempdir().unwrap();
        let repository = Repository::clone_from(tiny.path(), &tiny.commit, ours.path().join("clone")).unwrap();
        repository.check_out(&ours.path().join("tree")).unwrap();
        assert_eq!(files(&tiny.path().join(".git")), before);
    }

    #[test]
    fn a_commit_that_is_not_there_is_an_error_that_names_it() {
        let tiny = Tiny::new();
        let ours = tempfile::tempdir().unwrap();
        let nowhere = "0123456789012345678901234567890123456789";
        let error = Repository::clone_from(tiny.path(), nowhere, ours.path().join("clone")).unwrap_err();
        assert!(error.contains(nowhere), "{error}");
        assert!(Repository::clone_from(&ours.path().join("nothing"), nowhere, ours.path().join("other")).is_err());
    }
}
