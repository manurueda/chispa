//! What we ask of Git.

use std::io;
use std::path::Path;
use std::process::Command;

use chispa_process::ask;

/// Git in a directory. If it is Git that has started us, as `git bisect run` does, its variables say which repository
/// is its own, and they would win over the directory.
pub fn git(directory: &Path) -> Command {
    let mut git = chispa_process::command("git");
    git.arg("-C").arg(directory);
    git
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

/// Removes a worktree, whatever there is in it.
pub fn remove_worktree(repository: &Path, directory: &Path) -> io::Result<()> {
    ours(repository, &["worktree", "remove", "--force", &directory.to_string_lossy()])
}

/// Tells a repository and one of its worktrees where they are, when somebody has moved any of them.
pub fn repair(repository: &Path, worktree: &Path) -> io::Result<()> {
    ours(repository, &["worktree", "repair", &worktree.to_string_lossy()])
}

/// Does something in a repository of ours, whatever the person has in their settings.
fn ours(directory: &Path, arguments: &[&str]) -> io::Result<()> {
    let settings = [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1")];
    ask(git(directory).envs(settings).args(arguments)).map(drop)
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
            let said = ask(git(directory).args(["rev-parse", "--show-toplevel"])).unwrap();
            String::from_utf8(said).unwrap().trim().to_owned()
        };
        assert_eq!([top(&one), top(&two)], [&one, &two].map(|it| it.display().to_string()));
        std::fs::rename(&one, &moved).unwrap();
        let two = moved.join("inside/two");
        assert!(ask(git(&two).args(["rev-parse", "HEAD"])).is_err());
        repair(&moved, &two).unwrap();
        assert_eq!(top(&two), two.display().to_string());
    }

    /// This one starts itself as `git bisect run` and `git rebase --exec` start things in a linked worktree.
    #[test]
    fn whoever_is_started_by_git_leaves_that_repository_alone() {
        const INSIDE: &str = "CHISPA_REFEREE_INSIDE";
        if let Some(directory) = std::env::var_os(INSIDE) {
            return init(Path::new(&directory)).unwrap();
        }
        let directory = tempfile::tempdir().unwrap();
        let [theirs, ours] = ["theirs", "ours"].map(|name| directory.path().join(name));
        init(&theirs).unwrap();
        let state = || {
            let settings = std::fs::read_to_string(theirs.join(".git/config")).unwrap();
            (settings, ask(git(&theirs).args(["log", "--all", "--format=%H"])).unwrap())
        };
        let before = state();
        let mut inside = Command::new(std::env::current_exe().unwrap());
        inside.args(["--exact", "git::tests::whoever_is_started_by_git_leaves_that_repository_alone"]);
        let output = inside.env(INSIDE, &ours).env("GIT_DIR", theirs.join(".git")).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
        assert!(ours.join(".git").is_dir(), "it has a repository of its own");
        assert_eq!(state(), before);
    }
}
