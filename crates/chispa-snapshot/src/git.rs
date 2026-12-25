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

use chispa_process::is_of_one_command;

use crate::shell::Shell;
use crate::{Error, tools};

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

    /// The same Git, free to look for a repository by itself. In a hook it would see another worktree, or other
    /// settings, than outside of it.
    pub fn untied(&self) -> Self {
        let is_free = |(name, _): &&(OsString, OsString)| !name.to_str().is_some_and(is_of_one_command);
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
        // By its whole path the system starts it in one step. With only a name, this process would have to be copied
        // first, to look for it in a `PATH` that is not ours.
        let program = tools::git(Shell { variables: &self.environment, dir })?;
        let mut command = Command::new(program.as_deref().unwrap_or(Path::new("git")));
        command.args(arguments).current_dir(dir).env_clear().envs(self.environment.iter().map(|(n, v)| (n, v)));
        // Looking must not write: without this, Git may refresh the index of whoever is working here.
        command.env("GIT_OPTIONAL_LOCKS", "0");
        // Nor may it ask a server for what a partial clone lacks.
        command.env("GIT_NO_LAZY_FETCH", "1");
        // We read what goes wrong.
        command.env("LANGUAGE", "en");
        command.stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() });
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        // If the directory does not exist, the error is the same as if Git did not.
        let at_fault = if dir.is_dir() { Path::new("git") } else { dir };
        let mut child = command.spawn().map_err(Error::io(at_fault))?;
        let stdin = child.stdin.take();
        let output = thread::scope(|scope| {
            if let Some(mut stdin) = stdin {
                // It may stop reading before the end. Then it says why, and that is the error that matters.
                scope.spawn(move || stdin.write_all(input));
            }
            child.wait_with_output()
        });
        let output = output.map_err(Error::io(Path::new("git")))?;
        let said = String::from_utf8_lossy(&output.stderr);
        if let Some(why) = went_without(&said) {
            return Err(Error::Git(why.into()));
        }
        if output.status.success() {
            return Ok(output.stdout);
        }
        let said = said.lines().find_map(|it| it.strip_prefix("fatal: ")).or(said.lines().next());
        Err(Error::Git(said.map_or_else(|| format!("git ended with {}", output.status), Into::into)))
    }
}

/// What Git says if the system had no room to open a file. If it is one with attributes, Git only warns, and answers as
/// if nobody had written it.
fn went_without(said: &str) -> Option<&str> {
    said.lines().find(|it| ["Too many open files", "Cannot allocate memory"].iter().any(|why| it.contains(why)))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use crate::Error;
    use crate::tests::Repo;

    #[test]
    fn it_is_the_git_that_a_shell_would_start_there() {
        let mut repo = Repo::outside_git();
        for (file, mode, says) in [("a/git", 0o644, "nobody"), ("b/git", 0o755, "ours"), ("c/git", 0o755, "theirs")] {
            repo.program(file, &format!("#!/bin/sh\n[ -z \"$1\" ] || cat\necho {says}\n"));
            repo.mode(file, mode);
        }
        let whole = format!("none:a:{}:c", repo.dir.join("b").display());
        for path in ["none:a:b:c", &whole] {
            repo.set("PATH", Path::new(&format!("{path}:/usr/bin:/bin")));
            assert_eq!(repo.asked([]).ask(&repo.dir, [""; 0]).unwrap(), b"ours\n", "{path}");
            let answer = repo.asked([]).ask_about(&repo.dir, ["read"], b"what we ask, ").unwrap();
            assert_eq!(answer, b"what we ask, ours\n", "{path}");
        }
        repo.set("PATH", Path::new("none"));
        assert!(matches!(repo.asked([]).ask(&repo.dir, ["read"]), Err(Error::Io { .. })));
    }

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
