//! What Git adds to the variables of whatever it starts.
//!
//! A hook has them, and so has all that a hook starts. They tie it to one repository and to one commit: a test that
//! runs Git in a directory of its own would work in the repository of the person instead, and change it. So what
//! somebody asks from a hook is answered as if they had asked in their shell.

use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::process::Command;

/// Those that Git only sets for one repository or for one command. `git rev-parse --local-env-vars` names most of them,
/// and also `GIT_CONFIG_COUNT` and `GIT_NO_REPLACE_OBJECTS`, which people set for all that they do.
const OF_ONE_COMMAND: [&str; 17] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CHERRY_PICK_HELP",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_INTERNAL_SUPER_PREFIX",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_QUARANTINE_PATH",
    "GIT_REFLOG_ACTION",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// Whether this variable ties a process to one repository, or to one command of Git.
pub fn is_of_one_command(name: &str) -> bool {
    OF_ONE_COMMAND.contains(&name)
}

/// The variables of this process, as whoever asks has them in their shell.
pub fn variables() -> Vec<(OsString, OsString)> {
    let all: Vec<_> = env::vars_os().collect();
    let added = added(&all);
    all.iter().filter(|it| !added.contains(&&*it.0)).cloned().collect()
}

/// A program that starts with [those](variables).
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let (mut command, all) = (Command::new(program), env::vars_os().collect::<Vec<_>>());
    added(&all).into_iter().for_each(|it| _ = command.env_remove(it));
    command
}

/// The names of those that are there only because Git has started somebody.
fn added(all: &[(OsString, OsString)]) -> Vec<&OsStr> {
    let value = |name: &str| all.iter().find(|it| it.0 == name).map(|it| it.1.as_bytes());
    // Before a commit Git says who writes it and when, and only Git writes a date in this way. In a test, that would be
    // stronger than what the test has configured.
    let is_in_commit = value("GIT_AUTHOR_DATE").is_some_and(|it| it.starts_with(b"@"));
    // Whoever says who they are only in variables has to say both, and then the author is theirs too.
    let is_author_of_git = is_in_commit && value("GIT_COMMITTER_NAME").is_none();
    let is_added = |name: &str| match name {
        "GIT_AUTHOR_DATE" => is_in_commit,
        "GIT_AUTHOR_NAME" | "GIT_AUTHOR_EMAIL" => is_author_of_git,
        // There is nobody to write a message.
        "GIT_EDITOR" => is_in_commit && value(name).is_some_and(|it| it == b":"),
        _ => is_of_one_command(name),
    };
    all.iter().map(|it| &*it.0).filter(|it| it.to_str().is_some_and(is_added)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(names: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        names.iter().map(|(name, value)| (name.into(), value.into())).collect()
    }

    /// What Git 2.54 says before a commit in a linked worktree, as in `git -c a.b=c commit -m one`.
    const HOOK: [(&str, &str); 9] = [
        ("GIT_AUTHOR_DATE", "@1798134109 +0100"),
        ("GIT_AUTHOR_EMAIL", "a@example.com"),
        ("GIT_AUTHOR_NAME", "a"),
        ("GIT_CONFIG_PARAMETERS", "'a.b=c'"),
        ("GIT_DIR", "/work/.git/worktrees/two"),
        ("GIT_EDITOR", ":"),
        ("GIT_INDEX_FILE", "/work/.git/worktrees/two/index.lock"),
        ("GIT_PREFIX", ""),
        ("GIT_REFLOG_ACTION", "commit"),
    ];

    /// How Git finds its own programs, and what people set.
    const THEIRS: [(&str, &str); 4] =
        [("GIT_EXEC_PATH", "/usr/libexec/git-core"), ("GIT_CONFIG_COUNT", "0"), ("GIT_PAGER", "cat"), ("PATH", "/bin")];

    #[test]
    fn what_git_says_before_a_commit_is_only_for_its_hook() {
        let hook = all(&[&HOOK[..], &THEIRS].concat());
        assert_eq!(added(&hook), HOOK.map(|it| it.0));
    }

    #[test]
    fn what_a_person_says_to_git_in_their_shell_stays() {
        let who = [
            ("GIT_AUTHOR_NAME", "a"),
            ("GIT_AUTHOR_EMAIL", "a@example.com"),
            ("GIT_COMMITTER_NAME", "a"),
            ("GIT_COMMITTER_EMAIL", "a@example.com"),
        ];
        let theirs = [&who[..], &THEIRS, &[("GIT_EDITOR", ":"), ("GIT_AUTHOR_DATE", "2026-12-24")]].concat();
        assert_eq!(added(&all(&theirs)), [""; 0]);
        // Nobody else has said who they are, so in a hook the author is still what they said.
        let in_a_hook = [&who[..], &THEIRS, &[("GIT_EDITOR", ":"), ("GIT_AUTHOR_DATE", "@1 +0000")]].concat();
        assert_eq!(added(&all(&in_a_hook)), ["GIT_EDITOR", "GIT_AUTHOR_DATE"]);
    }

    /// The only one that sees the variables of a real process: this one starts itself inside of a hook.
    #[test]
    fn what_we_start_has_what_we_say_that_it_has() {
        const INSIDE: &str = "CHISPA_PROCESS_INSIDE";
        let git = |all: Vec<(OsString, OsString)>| {
            all.into_iter().map(|it| it.0).filter(|it| it.as_bytes().starts_with(b"GIT_"))
        };
        if env::var_os(INSIDE).is_some() {
            let output = command("/usr/bin/env").output().unwrap();
            let names = String::from_utf8(output.stdout).unwrap();
            let mut told: Vec<_> = names.lines().filter_map(|it| it.split_once('=')).map(|it| it.0).collect();
            told.retain(|it| it.starts_with("GIT_"));
            let mut ours: Vec<_> = git(variables()).collect();
            told.sort_unstable();
            ours.sort_unstable();
            assert_eq!(ours, told);
            assert_eq!(told, ["GIT_CONFIG_COUNT", "GIT_EXEC_PATH", "GIT_PAGER"]);
            return;
        }
        let mut inside = Command::new(env::current_exe().unwrap());
        inside.args(["--exact", "hook::tests::what_we_start_has_what_we_say_that_it_has"]).env(INSIDE, "1");
        git(env::vars_os().collect()).for_each(|it| _ = inside.env_remove(it));
        let output = inside.envs(HOOK).envs(THEIRS).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    }
}
