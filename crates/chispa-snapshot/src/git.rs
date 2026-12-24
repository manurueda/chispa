//! Asks Git, which is right by definition.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::Error;

/// What ties a process to one repository, or to one command. A hook has some of them set, and then
/// Git would see another worktree, or other settings, than outside of the hook.
const OF_ONE_COMMAND: [&str; 13] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// Git, with the environment it runs in.
#[derive(Clone)]
pub(crate) struct Git {
    pub environment: Arc<[(OsString, OsString)]>,
    /// How many processes this one and its copies have started.
    #[cfg(test)]
    pub started: Arc<AtomicUsize>,
}

impl fmt::Debug for Git {
    /// Says nothing of the environment, because the values of variables are secret.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Git")
    }
}

impl Git {
    pub fn new(environment: impl IntoIterator<Item = (OsString, OsString)>) -> Self {
        Self {
            environment: environment.into_iter().collect(),
            #[cfg(test)]
            started: Arc::default(),
        }
    }

    /// The same Git, free to look for a repository by itself.
    pub fn untied(&self) -> Self {
        let is_free = |(name, _): &&(OsString, OsString)| OF_ONE_COMMAND.iter().all(|it| name != it);
        self.with(self.environment.iter().filter(is_free).cloned().collect())
    }

    /// The same Git, with another index.
    pub fn with_index(&self, index: &Path) -> Self {
        let index = ("GIT_INDEX_FILE".into(), index.into());
        self.with(self.environment.iter().cloned().chain([index]).collect())
    }

    fn with(&self, environment: Arc<[(OsString, OsString)]>) -> Self {
        Self {
            environment,
            #[cfg(test)]
            started: Arc::clone(&self.started),
        }
    }

    pub fn variable(&self, name: &str) -> Option<&OsStr> {
        self.environment.iter().find(|(it, _)| it == name).map(|(_, value)| value.as_os_str())
    }

    pub fn ask<A: AsRef<OsStr>>(&self, dir: &Path, arguments: impl IntoIterator<Item = A>) -> Result<Vec<u8>, Error> {
        self.ask_about(dir, arguments, &[])
    }

    /// Asks a question that needs more than fits in arguments.
    pub fn ask_about<A: AsRef<OsStr>>(
        &self,
        dir: &Path,
        arguments: impl IntoIterator<Item = A>,
        input: &[u8],
    ) -> Result<Vec<u8>, Error> {
        #[cfg(test)]
        self.started.fetch_add(1, Ordering::Relaxed);
        let mut command = Command::new("git");
        command.args(arguments).current_dir(dir).env_clear().envs(self.environment.iter().map(|(n, v)| (n, v)));
        // Looking must not write: without this, Git may refresh the index of whoever is working here.
        command.env("GIT_OPTIONAL_LOCKS", "0");
        // Nor may it ask a server for what a partial clone lacks.
        command.env("GIT_NO_LAZY_FETCH", "1");
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // If the directory does not exist, the error is the same as if Git did not.
        let at_fault = if dir.is_dir() { Path::new("git") } else { dir };
        let mut child = command.spawn().map_err(Error::io(at_fault))?;
        let mut stdin = child.stdin.take();
        let output = thread::scope(|scope| {
            // It may stop reading before the end. Then it says why, and that is the error that matters.
            scope.spawn(move || stdin.as_mut().map(|it| it.write_all(input)));
            child.wait_with_output()
        });
        let output = output.map_err(Error::io(Path::new("git")))?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        let said = String::from_utf8_lossy(&output.stderr);
        let said = said.lines().find_map(|it| it.strip_prefix("fatal: ")).or(said.lines().next());
        Err(Error::Git(said.map_or_else(|| format!("git ended with {}", output.status), Into::into)))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, SystemTime};

    use crate::tests::Repo;

    #[test]
    fn it_never_writes_to_the_index_of_somebody_who_is_working() {
        let repo = Repo::new();
        repo.write("file", "one\n");
        repo.git(["add", "-A"]);
        let index = repo.dir.join(".git/index");
        let before = fs::read(&index).unwrap();
        // The same text with another time. To look at it, Git would write the new time down.
        let file = fs::File::options().write(true).open(repo.dir.join("file")).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)).unwrap();
        let status = |git: &super::Git| git.ask(&repo.dir, ["status", "--porcelain"]).unwrap();
        assert_eq!(status(&repo.asked([])), b"A  file\n");
        assert_eq!(fs::read(&index).unwrap(), before);
        // It does, if somebody asks in the usual way.
        repo.git(["status"]);
        assert_ne!(fs::read(&index).unwrap(), before);
    }
}
