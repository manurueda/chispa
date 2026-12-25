//! Tests that need a repository. Each one makes its own, with its own identity and configuration.

use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use chispa_process::write_script;
use tempfile::TempDir;

use crate::git::Git;
use crate::{Error, Snapshot, Worktree};

mod above;
mod cargo;
mod copies;
mod damaged;
mod edits;
mod effort;
mod environment;
mod hooks;
mod naming;
mod outside;
mod random;
mod shadow;
mod staging;
mod tricks;
#[cfg(target_os = "macos")]
mod volumes;

/// A repository in a temporary directory.
pub(crate) struct Repo {
    pub dir: PathBuf,
    /// What Git reads instead of the configuration of whoever runs the tests.
    environment: Vec<(OsString, OsString)>,
    _holder: TempDir,
}

impl Repo {
    pub fn new() -> Self {
        Self::with_format("sha1")
    }

    pub fn with_format(format: &str) -> Self {
        let repo = Self::outside_git();
        repo.git(["init", "-q", "-b", "main", "--object-format", format]);
        repo
    }

    /// A directory where there is no repository yet.
    pub fn outside_git() -> Self {
        Self::outside_git_in(TempDir::new().unwrap())
    }

    /// The same on another disk.
    pub fn outside_git_in(holder: TempDir) -> Self {
        let top = holder.path().canonicalize().unwrap();
        let (dir, home) = (top.join("work"), top.join("home"));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&home).unwrap();
        let config = home.join("gitconfig");
        // After a commit Git tidies up behind, and then what a test sees changes by itself.
        fs::write(
            &config,
            "[user]\nname = Test\nemail = test@example.invalid\n[commit]\ngpgsign = false\n\
             [protocol \"file\"]\nallow = always\n[advice]\naddEmbeddedRepo = false\n\
             [maintenance]\nauto = false\n",
        )
        .unwrap();
        let set = |name: &str, value: &Path| (name.into(), value.into());
        let environment = vec![
            ("PATH".into(), std::env::var_os("PATH").unwrap()),
            set("HOME", &home),
            set("GIT_CONFIG_GLOBAL", &config),
            set("GIT_CONFIG_NOSYSTEM", Path::new("1")),
            // A test that forgets to make a repository must not find that of the project.
            set("GIT_CEILING_DIRECTORIES", &top),
        ];
        Self { dir, environment, _holder: holder }
    }

    /// Sets a variable for every Git from now on.
    pub fn set(&mut self, name: &str, value: &Path) {
        self.environment.retain(|it| it.0 != name);
        self.environment.push((name.into(), value.into()));
    }

    /// Another directory next to this one, which goes away with it.
    pub fn beside(&self, name: &str) -> PathBuf {
        self.dir.parent().unwrap().join(name)
    }

    pub fn git<const N: usize>(&self, arguments: [&str; N]) -> String {
        self.git_in(&self.dir, arguments)
    }

    pub fn try_git<const N: usize>(&self, arguments: [&str; N]) -> Result<String, String> {
        self.run(&self.dir, &arguments)
    }

    pub fn git_in<const N: usize>(&self, dir: &Path, arguments: [&str; N]) -> String {
        self.run(dir, &arguments).unwrap_or_else(|said| panic!("git {arguments:?}: {said}"))
    }

    pub fn run(&self, dir: &Path, arguments: &[&str]) -> Result<String, String> {
        self.talk(dir, arguments, "")
    }

    /// Runs a command that asks questions.
    pub fn answer(&self, arguments: &[&str], answers: &str) -> String {
        self.talk(&self.dir, arguments, answers).unwrap()
    }

    fn talk(&self, dir: &Path, arguments: &[&str], input: &str) -> Result<String, String> {
        let mut command = Command::new("git");
        command.args(arguments).current_dir(dir).env_clear().envs(self.environment.clone());
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&output.stderr).into_owned();
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim_end().into()).ok_or(said)
    }

    pub fn commit(&self) {
        self.git(["add", "-A"]);
        self.git(["commit", "-q", "--allow-empty", "-m", "test"]);
    }

    pub fn write(&self, path: &str, content: &str) {
        let path = self.dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// Writes a script that can be started at once.
    pub fn program(&self, path: &str, text: &str) {
        let path = self.dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_script(&path, text).unwrap();
    }

    /// Leaves something there that nobody can open. A socket never can, and a file cannot either while the system has
    /// too many open.
    pub fn close(&self, path: &str) {
        let path = self.dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        UnixListener::bind(path).unwrap();
    }

    pub fn remove(&self, path: &str) {
        fs::remove_file(self.dir.join(path)).unwrap();
    }

    pub fn link(&self, path: &str, to: &str) {
        symlink(to, self.dir.join(path)).unwrap();
    }

    pub fn mode(&self, path: &str, mode: u32) {
        fs::set_permissions(self.dir.join(path), Permissions::from_mode(mode)).unwrap();
    }

    /// Git as the code under test sees it, with more variables, as in a hook.
    pub fn asked<const N: usize>(&self, more: [(&str, &Path); N]) -> Git {
        let more = more.map(|(name, value)| (name.into(), value.into()));
        Git::new(self.environment.iter().cloned().chain(more))
    }

    pub fn worktree(&self) -> Worktree {
        self.worktree_at(&self.dir)
    }

    pub fn worktree_at(&self, dir: &Path) -> Worktree {
        Worktree::find_with(&self.asked([]), dir).unwrap()
    }

    pub fn snapshot(&self) -> Snapshot {
        self.worktree().snapshot().unwrap()
    }

    pub fn staged(&self) -> Snapshot {
        self.worktree().staged().unwrap()
    }
}

pub(crate) fn paths(paths: &[&str]) -> Vec<PathBuf> {
    paths.iter().map(PathBuf::from).collect()
}

pub(crate) fn cannot_name(result: Result<Snapshot, Error>) -> (String, String) {
    match result {
        Err(Error::CannotName { path, reason }) => (path.display().to_string(), reason),
        other => panic!("expected that it cannot be named, got {other:?}"),
    }
}
