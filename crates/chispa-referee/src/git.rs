//! What we ask of Git.

use std::io;
use std::path::Path;
use std::process::Command;

/// Git in a directory.
pub fn git(directory: &Path) -> Command {
    let mut git = Command::new("git");
    git.arg("-C").arg(directory);
    git
}

/// What it says, or what is wrong.
pub fn read(command: &mut Command) -> io::Result<Vec<u8>> {
    let output = command.output()?;
    match output.status.success() {
        true => Ok(output.stdout),
        false => Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim())),
    }
}

/// Makes a repository in a new directory. It has a commit, because without one there can be no more worktrees, and
/// nothing in it, because nobody here looks at what Git knows of the files.
pub fn init(directory: &Path) -> io::Result<()> {
    std::fs::create_dir_all(directory)?;
    ours(directory, &["init", "--quiet"])?;
    let who = ["-c", "user.name=nobody", "-c", "user.email=nobody@example.com"];
    ours(directory, &[&who[..], &["commit", "--quiet", "--allow-empty", "--message", "nothing yet"]].concat())
}

/// Makes another worktree of a repository, without any file.
pub fn add_worktree(repository: &Path, directory: &Path) -> io::Result<()> {
    let directory = directory.to_string_lossy();
    ours(repository, &["worktree", "add", "--quiet", "--detach", "--no-checkout", &directory])
}

/// Tells a repository and one of its worktrees where they are, when somebody has moved any of them.
pub fn repair(repository: &Path, worktree: &Path) -> io::Result<()> {
    ours(repository, &["worktree", "repair", &worktree.to_string_lossy()])
}

/// Does something in a repository of ours, whatever the person has in their settings.
fn ours(directory: &Path, arguments: &[&str]) -> io::Result<()> {
    let settings = [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1")];
    read(git(directory).envs(settings).args(arguments)).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_and_its_repository_find_each_other_wherever_they_go() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let [one, two, moved] = ["one", "one/inside/two", "moved"].map(|name| root.join(name));
        init(&one).unwrap();
        add_worktree(&one, &two).unwrap();
        let top = |directory: &Path| {
            let said = read(git(directory).args(["rev-parse", "--show-toplevel"])).unwrap();
            String::from_utf8(said).unwrap().trim().to_owned()
        };
        assert_eq!([top(&one), top(&two)], [&one, &two].map(|it| it.display().to_string()));
        std::fs::rename(&one, &moved).unwrap();
        let two = moved.join("inside/two");
        assert!(read(git(&two).args(["rev-parse", "HEAD"])).is_err());
        repair(&moved, &two).unwrap();
        assert_eq!(top(&two), two.display().to_string());
    }
}
