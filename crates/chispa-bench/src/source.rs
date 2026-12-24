//! Copies of the workload to work on. The repository of the user is only read.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Our own clone of the workload, from which every directory of source comes.
#[derive(Debug)]
pub struct Repository {
    path: PathBuf,
    commit: String,
}

impl Repository {
    /// Clones it into `to`. It borrows the objects of the original, so this is fast.
    pub fn clone_from(original: &Path, commit: &str, to: PathBuf) -> Result<Self, String> {
        let clone = ["clone", "--quiet", "--shared", "--no-checkout", "--"].map(OsStr::new);
        git(Path::new("."), &[&clone[..], &[original.as_os_str(), to.as_os_str()]].concat())?;
        git(&to, &["cat-file", "-e", &format!("{commit}^{{commit}}")])
            .map_err(|_| format!("{} does not have the commit {commit}", original.display()))?;
        Ok(Self { path: to, commit: commit.to_owned() })
    }

    /// Makes a new worktree with the files of the commit.
    pub fn check_out(&self, to: &Path) -> Result<(), String> {
        let add = ["worktree", "add", "--quiet", "--detach"].map(OsStr::new);
        git(&self.path, &[&add[..], &[to.as_os_str(), OsStr::new(&self.commit)]].concat()).map(drop)
    }
}

/// Runs Git as if nobody had configured it, so that everybody gets the same files.
pub(crate) fn git<A: AsRef<OsStr>>(at: &Path, arguments: &[A]) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    command.current_dir(at).args(arguments).stdin(Stdio::null());
    for (name, _) in std::env::vars_os().filter(|(name, _)| name.as_encoded_bytes().starts_with(b"GIT_")) {
        command.env_remove(name);
    }
    command.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null");
    let output = command.output().map_err(|error| format!("git: {error}"))?;
    if !output.status.success() {
        return Err(format!("git: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(output.stdout)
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
