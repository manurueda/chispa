//! The guard inside a Git repository: a `pre-commit` hook that asks `chispa guard`, and a `post-commit` one that sees
//! whether somebody has skipped it.
//!
//! What was there before keeps working and comes back when ours leaves. In `pre-commit` it runs first, because it can
//! still change what will be committed, and the guard has to look at that. If Chispa is not installed any more, the
//! hooks let everything through: a tool that is gone must not block anybody's work.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// How we recognise a hook of ours.
const MARK: &str = "# Written by `chispa guard install`; `chispa guard remove` takes it away.";
/// What the hook that was there before has at the end of its name while it waits.
const BEFORE: &str = "before-chispa";

/// The hooks that we need, and what each one does in turn. Git runs the second one also after `git commit --no-verify`.
const HOOKS: [(&str, [&str; 2]); 2] = [("pre-commit", [THEIRS, GUARD]), ("post-commit", [LOOK_BACK, THEIRS])];

/// Starts the one that was there before, whatever language it is in. If it refuses, that is how ours ends.
const THEIRS: &str = r#"if [ -x "$before" ]; then
    "$before" "$@" || exit $?
fi"#;

const GUARD: &str = "if command -v chispa >/dev/null 2>&1; then
    chispa guard || exit 1
fi";

const LOOK_BACK: &str = "if command -v chispa >/dev/null 2>&1; then
    chispa _committed
fi";

/// The whole text of one of them.
fn program(name: &str, [first, second]: [&str; 2]) -> String {
    format!(
        r#"#!/bin/sh
{MARK}
before="$(dirname "$0")/{name}.{BEFORE}"
{first}
{second}
"#
    )
}

/// Puts the guard before every commit of this repository, in all its worktrees. Says where.
pub fn install(worktree: &Path) -> Result<PathBuf, String> {
    let hooks = find(worktree)?;
    if are_of_the_project(worktree, &hooks) {
        return Err(format!(
            "the hooks in {} are files of the project, and whoever gets them would get ours; \
             add `chispa guard` to the one of the project",
            hooks.display()
        ));
    }
    // Both before we change anything, or one of them could be there without the other.
    HOOKS.into_iter().try_for_each(|(name, _)| can_move(&hooks.join(name)))?;
    HOOKS.into_iter().try_for_each(|(name, does)| put(&hooks.join(name), &program(name, does)))?;
    Ok(hooks.join(HOOKS[0].0))
}

/// Whether Git has these hooks among the files of the project. With `git commit -a`, others would get ours in the place
/// of theirs, and not theirs with its new name.
fn are_of_the_project(worktree: &Path, hooks: &Path) -> bool {
    let files = Command::new("git").arg("-C").arg(worktree).args(["ls-files", "--"]).arg(hooks).output();
    files.is_ok_and(|it| !it.stdout.is_empty())
}

/// Why the hook that is there cannot have another name, if that is so.
fn can_move(hook: &Path) -> Result<(), String> {
    let (one, other) = (hook.display(), hook.with_added_extension(BEFORE));
    if !is_theirs(hook) {
        Ok(())
    } else if other.symlink_metadata().is_ok() {
        Err(format!("{one} and {} both exist: decide which one you want, and try again", other.display()))
    } else if goes_by_its_name(&fs::read_to_string(hook).unwrap_or_default()) {
        Err(format!("{one} goes by its own name, so it has to keep it; add `chispa guard` to what it runs"))
    } else {
        Ok(())
    }
}

/// Whether there is a hook that is not ours. `symlink_metadata`, because other tools like to put links there.
fn is_theirs(hook: &Path) -> bool {
    text_of_ours(hook).is_none() && hook.symlink_metadata().is_ok()
}

/// Whether a hook looks at how it is called, as those that are the same program for all of them. With another name they
/// do nothing, and say nothing. Those of husky look in a file that they read. Where they are does not change.
fn goes_by_its_name(text: &str) -> bool {
    let reads_another = |it: &str| it.starts_with(". ") || it.starts_with("source ");
    // For `awk` it is a line of what it reads.
    let only_looks_where = |it: &str| it.contains("awk") || it.contains("dirname") && !reads_another(it);
    let lines = text.lines().map(str::trim).filter(|it| it.contains("$0") || it.contains("${0"));
    lines.filter(|it| !it.starts_with('#')).any(|it| !only_looks_where(it))
}

/// Puts one of them there. If another version did, it is written again.
fn put(hook: &Path, program: &str) -> Result<(), String> {
    // Before theirs moves. If the disk is full, they still have it.
    let new = write_program(hook, program).map_err(|error| cannot("write", hook, &error))?;
    if is_theirs(hook) {
        fs::rename(hook, hook.with_added_extension(BEFORE)).map_err(|error| cannot("move", hook, &error))?;
    }
    fs::rename(new, hook).map_err(|error| cannot("write", hook, &error))
}

/// Whether the guard is there as another version wrote it.
pub fn is_from_another_version(worktree: &Path) -> bool {
    let Ok(hooks) = find(worktree) else { return false };
    let mut ours = HOOKS.into_iter().filter_map(|(name, does)| Some((text_of_ours(&hooks.join(name))?, name, does)));
    ours.any(|(text, name, does)| text != program(name, does))
}

/// Takes the guard away and puts back what was there. Says whether there was one.
pub fn remove(worktree: &Path) -> Result<bool, String> {
    let hooks = find(worktree)?;
    let ours: Vec<_> = HOOKS.iter().map(|(name, _)| hooks.join(name)).filter(|it| text_of_ours(it).is_some()).collect();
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

/// What a hook says, if it is ours.
fn text_of_ours(hook: &Path) -> Option<String> {
    fs::read_to_string(hook).ok().filter(|it| it.contains(MARK))
}

/// Writes a program next to where it will be, so that it is there complete or not at all. Says where.
fn write_program(path: &Path, text: &str) -> io::Result<PathBuf> {
    let new = path.with_added_extension("chispa-new");
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    fs::write(&new, text)?;
    fs::set_permissions(&new, fs::Permissions::from_mode(0o755))?;
    Ok(new)
}

fn cannot(action: &str, path: &Path, error: &io::Error) -> String {
    format!("cannot {action} {}: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use chispa_process::write_script;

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
            let mut git = chispa_process::command("git");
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
        executable(path, &format!("#!/bin/sh\n{body}\n"));
    }

    fn executable(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_script(path, text).unwrap();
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

    /// As those do that put what they format in the commit. A guard that looks before them says yes to something else.
    #[test]
    fn the_guard_sees_what_the_hook_that_was_there_adds() {
        let repository = Repository::new();
        script(&repository.root().join(".git/hooks/pre-commit"), "echo formatted > file\ngit add file");
        script(&repository.0.path().join("bin/chispa"), "git cat-file -e :file");
        install(&repository.root()).unwrap();
        assert!(repository.commits());
    }

    /// And it need not be for a shell.
    #[test]
    fn if_the_hook_that_was_there_refuses_nobody_asks_the_guard() {
        let repository = Repository::new();
        repository.chispa_ends_with(0);
        let hook = repository.root().join(".git/hooks/pre-commit");
        executable(&hook, "#!/usr/bin/awk -f\nBEGIN { exit 7 }\n");
        install(&repository.root()).unwrap();
        let ended = Command::new(&hook).env("PATH", repository.path()).status().unwrap();
        assert_eq!((ended.code(), repository.asked()), (Some(7), String::new()));
    }

    #[test]
    fn what_another_version_wrote_is_written_again() {
        let repository = Repository::new();
        let hook = repository.root().join(".git/hooks/pre-commit");
        script(&hook.with_added_extension(BEFORE), "exit 1");
        script(&hook, &format!("{MARK}\nexit 0"));
        assert!(repository.commits() && is_from_another_version(&repository.root()));
        install(&repository.root()).unwrap();
        assert!(!repository.commits(), "the hook that was there before is still there, and this one asks it");
        assert!(!is_from_another_version(&repository.root()));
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
    fn hooks_that_are_files_of_the_project_are_not_ours_to_change() {
        let repository = Repository::new();
        let theirs = repository.root().join("hooks/pre-commit");
        script(&theirs, "exit 0");
        assert!(repository.git(&["config", "core.hooksPath", "hooks"]));
        assert!(repository.git(&["add", "-A"]));
        assert!(install(&repository.root()).unwrap_err().contains("files of the project"));
        assert_eq!(fs::read_dir(theirs.parent().unwrap()).unwrap().count(), 1);
    }

    /// Those of husky, of rusty-hook and of overcommit, which are the same for all that Git asks.
    #[test]
    fn a_hook_that_goes_by_its_own_name_keeps_it() {
        for text in [
            r#". "$(dirname "$0")/h""#,
            "hookName=$(basename \"$0\")\nrusty-hook run --hook \"$hookName\"",
            "hook_type = File.basename($0)",
            r#"exec run-hook "${0##*/}" "$@""#,
        ] {
            let repository = Repository::new();
            let theirs = repository.root().join(".git/hooks/post-commit");
            script(&theirs, text);
            assert!(install(&repository.root()).unwrap_err().contains("its own name"), "{text}");
            let left = fs::read_dir(theirs.parent().unwrap()).unwrap().filter(is_about_commits).count();
            assert_eq!(left, 1, "nor is there anything else: {text}");
        }
        assert!(!goes_by_its_name(
            "# As $0 says.\nhere=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\nawk 'length($0) > 120'"
        ));
    }

    #[test]
    fn outside_a_repository_it_says_so() {
        assert!(install(Path::new("/")).unwrap_err().contains("Git"));
    }
}
