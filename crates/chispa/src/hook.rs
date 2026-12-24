//! The guard inside a Git repository: a `pre-commit` hook that asks `chispa guard` first, and a `post-commit` one that
//! sees whether somebody has skipped it.
//!
//! What was there before keeps working and comes back when ours leaves. If Chispa is not installed any
//! more, the hooks let everything through: a tool that is gone must not block anybody's work.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// How we recognise a hook of ours.
const MARK: &str = "# Written by `chispa guard install`; `chispa guard remove` takes it away.";
/// What the hook that was there before has at the end of its name while it waits.
const BEFORE: &str = "before-chispa";

/// The hooks that we need, and what each one does. Git runs the second one also after `git commit --no-verify`.
const HOOKS: [(&str, &str); 2] = [("pre-commit", "chispa guard || exit 1"), ("post-commit", "chispa _committed")];

/// The whole text of one of them.
fn program(name: &str, what: &str) -> String {
    format!(
        r#"#!/bin/sh
{MARK}
if command -v chispa >/dev/null 2>&1; then
    {what}
fi
before="$(dirname "$0")/{name}.{BEFORE}"
if [ -x "$before" ]; then
    exec "$before" "$@"
fi
"#
    )
}

/// Puts the guard before every commit of this repository, in all its worktrees. Says where.
pub fn install(worktree: &Path) -> Result<PathBuf, String> {
    let hooks = find(worktree)?;
    HOOKS.iter().try_for_each(|(name, what)| put(&hooks, name, what))?;
    Ok(hooks.join(HOOKS[0].0))
}

/// Puts one of them there, unless it is.
fn put(hooks: &Path, name: &str, what: &str) -> Result<(), String> {
    let hook = hooks.join(name);
    if is_ours(&hook) {
        return Ok(());
    }
    let before = hook.with_added_extension(BEFORE);
    // `symlink_metadata`, because other tools like to put links there.
    if hook.symlink_metadata().is_ok() {
        if before.symlink_metadata().is_ok() {
            let (one, other) = (hook.display(), before.display());
            return Err(format!("{one} and {other} both exist: decide which one you want, and try again"));
        }
        fs::rename(&hook, &before).map_err(|error| cannot("move", &hook, &error))?;
    }
    write_program(&hook, &program(name, what)).map_err(|error| cannot("write", &hook, &error))
}

/// Takes the guard away and puts back what was there. Says whether there was one.
pub fn remove(worktree: &Path) -> Result<bool, String> {
    let hooks = find(worktree)?;
    let ours: Vec<_> = HOOKS.iter().map(|(name, _)| hooks.join(name)).filter(|it| is_ours(it)).collect();
    for hook in &ours {
        let before = hook.with_added_extension(BEFORE);
        let done = if before.symlink_metadata().is_ok() { fs::rename(&before, hook) } else { fs::remove_file(hook) };
        done.map_err(|error| cannot("take away", hook, &error))?;
    }
    Ok(!ours.is_empty())
}

/// Where Git looks for the hooks of this repository.
fn find(worktree: &Path) -> Result<PathBuf, String> {
    let paths = ["--show-toplevel", "--git-common-dir", "--git-path", "hooks"];
    let output =
        Command::new("git").arg("-C").arg(worktree).args(["rev-parse", "--path-format=absolute"]).args(paths).output();
    let output = output.map_err(|error| format!("git did not start: {error}"))?;
    if !output.status.success() {
        return Err(format!("{} is not in a Git worktree", worktree.display()));
    }
    let text = String::from_utf8(output.stdout).map_err(|_| "the path of this repository is not text".to_owned())?;
    let [root, common, hooks] = text
        .lines()
        .map(PathBuf::from)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| format!("git answered something else about its directories: {text}"))?;
    if !hooks.starts_with(&root) && !hooks.starts_with(&common) {
        return Err(format!(
            "the hooks of this repository are in {}, which other repositories may use too; \
             add `chispa guard` to your own hook there",
            hooks.display()
        ));
    }
    Ok(hooks)
}

fn is_ours(hook: &Path) -> bool {
    fs::read_to_string(hook).is_ok_and(|text| text.contains(MARK))
}

/// Writes a program that is there complete or not at all.
fn write_program(path: &Path, text: &str) -> io::Result<()> {
    let new = path.with_added_extension("new");
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    fs::write(&new, text)?;
    fs::set_permissions(&new, fs::Permissions::from_mode(0o755))?;
    fs::rename(&new, path)
}

fn cannot(action: &str, path: &Path, error: &io::Error) -> String {
    format!("cannot {action} {}: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    /// A repository with its own identity and settings, and a `chispa` that says what we tell it.
    struct Repository(tempfile::TempDir);

    impl Repository {
        fn new() -> Self {
            let it = Self(tempfile::tempdir().unwrap());
            fs::create_dir_all(it.root()).unwrap();
            assert!(it.git(&["init", "-q"]));
            it
        }

        fn root(&self) -> PathBuf {
            self.0.path().join("a repository")
        }

        fn git(&self, args: &[&str]) -> bool {
            self.git_with(&self.path(), args)
        }

        fn git_with(&self, path: &OsString, args: &[&str]) -> bool {
            let mut git = Command::new("git");
            git.current_dir(self.root()).args(["-c", "user.name=a", "-c", "user.email=a@example.com"]).args(args);
            git.env("PATH", path).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_SYSTEM", "/dev/null");
            git.output().unwrap().status.success()
        }

        /// The usual programs, with our own `chispa` in front.
        fn path(&self) -> OsString {
            let usual = std::env::var_os("PATH").unwrap_or_default();
            std::env::join_paths([self.0.path().join("bin")].into_iter().chain(std::env::split_paths(&usual))).unwrap()
        }

        fn chispa_ends_with(&self, code: i32) {
            let log = self.0.path().join("asked");
            script(&self.0.path().join("bin/chispa"), &format!("echo \"$*\" >> '{}'\nexit {code}", log.display()));
        }

        fn asked(&self) -> String {
            fs::read_to_string(self.0.path().join("asked")).unwrap_or_default()
        }

        fn commits(&self) -> bool {
            self.git(&["commit", "-q", "--allow-empty", "-m", "x"])
        }
    }

    /// Whether it is one of the hooks that we change, or something that we have left. Git puts examples there too.
    fn is_about_commits(file: &io::Result<fs::DirEntry>) -> bool {
        let name = file.as_ref().unwrap().file_name().into_string().unwrap();
        HOOKS.iter().any(|(hook, _)| name.starts_with(hook)) && !name.ends_with(".sample")
    }

    fn script(path: &Path, body: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_commit_goes_through_only_if_the_guard_agrees() {
        let repository = Repository::new();
        repository.chispa_ends_with(1);
        assert!(repository.commits(), "there is no guard yet");
        install(&repository.root()).unwrap();
        assert!(!repository.commits());
        assert_eq!(repository.asked(), "guard\n");
        repository.chispa_ends_with(0);
        assert!(repository.commits());
    }

    #[test]
    fn it_can_be_put_twice_and_taken_away_twice() {
        let repository = Repository::new();
        repository.chispa_ends_with(1);
        assert_eq!(install(&repository.root()), install(&repository.root()));
        assert_eq!(remove(&repository.root()), Ok(true));
        assert!(repository.commits());
        assert_eq!(remove(&repository.root()), Ok(false));
    }

    #[test]
    fn the_hook_that_was_there_still_runs_and_comes_back() {
        let repository = Repository::new();
        repository.chispa_ends_with(0);
        let hook = repository.root().join(".git/hooks/pre-commit");
        script(&hook, "[ ! -e refuse ]");
        let theirs = fs::read(&hook).unwrap();
        install(&repository.root()).unwrap();
        install(&repository.root()).unwrap();
        assert!(repository.commits());
        fs::write(repository.root().join("refuse"), "").unwrap();
        assert!(!repository.commits(), "theirs says no");
        remove(&repository.root()).unwrap();
        assert_eq!(fs::read(&hook).unwrap(), theirs);
        assert!(!repository.commits(), "and it is still there");
    }

    #[test]
    fn whoever_does_not_ask_the_guard_is_seen_afterwards() {
        let repository = Repository::new();
        repository.chispa_ends_with(1);
        let theirs = repository.root().join(".git/hooks/post-commit");
        script(&theirs, "touch theirs");
        install(&repository.root()).unwrap();
        assert!(repository.git(&["commit", "-q", "--allow-empty", "--no-verify", "-m", "x"]));
        assert_eq!(repository.asked(), "_committed\n");
        assert!(repository.root().join("theirs").exists(), "the hook that was there still runs");
        remove(&repository.root()).unwrap();
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "#!/bin/sh\ntouch theirs\n");
        assert_eq!(fs::read_dir(theirs.parent().unwrap()).unwrap().filter(is_about_commits).count(), 1);
    }

    #[test]
    fn without_chispa_nobody_is_blocked() {
        let repository = Repository::new();
        repository.chispa_ends_with(1);
        install(&repository.root()).unwrap();
        fs::remove_file(repository.0.path().join("bin/chispa")).unwrap();
        // Only what Git and the shell need, in case this machine has a real chispa.
        assert!(repository.git_with(&"/usr/bin:/bin".into(), &["commit", "-q", "--allow-empty", "-m", "x"]));
    }

    #[test]
    fn a_second_worktree_and_a_directory_of_their_own_work_too() {
        let repository = Repository::new();
        repository.chispa_ends_with(1);
        assert!(repository.commits());
        assert!(repository.git(&["worktree", "add", "-q", "../second"]));
        let second = repository.0.path().join("second");
        assert_eq!(install(&second).unwrap(), repository.root().canonicalize().unwrap().join(".git/hooks/pre-commit"));
        assert!(!repository.commits(), "the hooks of a repository are for all its worktrees");
        remove(&second).unwrap();

        assert!(repository.git(&["config", "core.hooksPath", "my hooks"]));
        let hook = install(&repository.root()).unwrap();
        assert_eq!(hook, repository.root().canonicalize().unwrap().join("my hooks/pre-commit"));
        assert!(!repository.commits());
    }

    #[test]
    fn hooks_that_every_repository_shares_are_not_ours_to_change() {
        let repository = Repository::new();
        let shared = repository.0.path().join("shared hooks");
        assert!(repository.git(&["config", "core.hooksPath", shared.to_str().unwrap()]));
        assert!(install(&repository.root()).unwrap_err().contains("other repositories"));
        assert!(!shared.exists());
    }

    #[test]
    fn outside_a_repository_it_says_so() {
        assert!(install(Path::new("/")).unwrap_err().contains("Git"));
    }
}
