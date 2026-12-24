//! The commits of a repository as versions of a project. It only reads from the repository.

use std::ffi::OsStr;
use std::fmt::{self, Display};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{self, Path, PathBuf};
use std::process::Stdio;
use std::thread;

use serde::{Deserialize, Serialize};

use crate::git::{git, read};
use crate::project::Project;
use crate::rng::Rng;
use crate::tree::{Entry, Tree};

/// Going to a commit.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Commit(String);

impl Display for Commit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "commit {}", self.0.get(..12).unwrap_or(&self.0))
    }
}

/// Some commits, from the oldest to the newest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    repository: PathBuf,
    commits: Vec<Commit>,
}

impl History {
    /// The last commits of the present branch, without those that a merge brought.
    pub fn open(repository: &Path, count: usize) -> io::Result<Self> {
        let repository = path::absolute(repository)?;
        let count = format!("--max-count={count}");
        let list = read(git(&repository).args(["rev-list", "--first-parent", "--reverse", &count, "HEAD"]))?;
        let commits: Vec<_> = String::from_utf8_lossy(&list).lines().map(|name| Commit(name.into())).collect();
        if commits.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "there is no commit to build"));
        }
        Ok(Self { repository, commits })
    }

    /// What some objects hold, in the same order.
    fn contents(&self, objects: &[&str]) -> io::Result<Vec<Vec<u8>>> {
        let mut git = git(&self.repository);
        let mut child = git.args(["cat-file", "--batch"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
        let (Some(mut questions), Some(answers)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        let contents = thread::scope(|scope| {
            // Git answers while we ask, so doing one after the other could leave both waiting.
            scope.spawn(move || objects.iter().try_for_each(|object| writeln!(questions, "{object}")));
            let mut answers = BufReader::new(answers);
            objects.iter().map(|_| next_object(&mut answers)).collect()
        });
        child.wait()?;
        contents
    }
}

/// `<name> <type> <size>`, a line end, the content and another line end.
fn next_object(answers: &mut impl BufRead) -> io::Result<Vec<u8>> {
    let mut head = String::new();
    answers.read_line(&mut head)?;
    let size = head.trim_end().rsplit(' ').next().and_then(|size| size.parse::<usize>().ok());
    let mut content = vec![0; size.ok_or_else(|| io::Error::other(format!("Git has no such object: {head}")))? + 1];
    answers.read_exact(&mut content)?;
    content.pop();
    Ok(content)
}

impl Project for History {
    type Version = Commit;
    type Edit = Commit;

    fn start(&self) -> Commit {
        self.commits.first().cloned().unwrap_or(Commit("HEAD".into()))
    }

    fn after(&self, _: &Commit, edit: &Commit) -> Commit {
        edit.clone()
    }

    fn tree(&self, version: &Commit) -> io::Result<Tree> {
        let list = read(git(&self.repository).args(["ls-tree", "-r", "-z", "--full-tree", &version.0]))?;
        // `<mode> <type> <object>`, a tab and the path. What is not a blob is another repository.
        let entries = list.split(|byte| *byte == 0).filter_map(|entry| {
            let tab = entry.iter().position(|byte| *byte == b'\t')?;
            let mut words = str::from_utf8(&entry[..tab]).ok()?.split(' ');
            let (mode, kind, object) = (words.next()?, words.next()?, words.next()?);
            (kind == "blob").then(|| (mode, object, PathBuf::from(OsStr::from_bytes(&entry[tab + 1..]))))
        });
        let entries: Vec<_> = entries.collect();
        let contents = self.contents(&entries.iter().map(|(_, object, _)| *object).collect::<Vec<_>>())?;
        let files = entries.into_iter().zip(contents).map(|((mode, _, path), content)| match mode {
            "120000" => (path, Entry::Link(OsStr::from_bytes(&content).into())),
            "100755" => (path, Entry::Program(content)),
            _ => (path, Entry::File(content)),
        });
        Ok(files.collect())
    }

    fn propose(&self, seen: &[Commit], rng: &mut Rng) -> Commit {
        let now = self.commits.iter().position(|commit| Some(commit) == seen.last());
        let next = now.and_then(|now| self.commits.get(now + 1)).filter(|_| rng.below(4) > 0);
        let others: Vec<_> = self.commits.iter().filter(|commit| Some(*commit) != seen.last()).collect();
        next.or_else(|| rng.pick(&others).copied()).cloned().unwrap_or_else(|| self.start())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::Command;

    use super::*;

    /// A repository with this many commits, each with its number in a file.
    fn repository(count: usize) -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        let path = |name: &str| directory.path().join(name);
        let git = |arguments: &[&str]| {
            let mut git = Command::new("git");
            git.arg("-C").arg(directory.path()).args(["-c", "user.name=nobody", "-c", "user.email=nobody@example.com"]);
            git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            assert!(git.args(arguments).output().unwrap().status.success(), "{arguments:?}");
        };
        git(&["init", "-q"]);
        fs::create_dir(path("deep")).unwrap();
        fs::write(path("deep/with a space\n"), [0, 159, 146, 150]).unwrap();
        fs::write(path("run.sh"), "#!/bin/sh").unwrap();
        fs::set_permissions(path("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        symlink("run.sh", path("link")).unwrap();
        for number in 1..=count {
            fs::write(path("number"), number.to_string()).unwrap();
            git(&["add", "-A"]);
            git(&["commit", "-q", "-m", "one more"]);
        }
        fs::write(path("number"), "not committed").unwrap();
        directory
    }

    fn number(history: &History, commit: &Commit) -> String {
        match &history.tree(commit).unwrap()[Path::new("number")] {
            Entry::File(content) => String::from_utf8(content.clone()).unwrap(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_version_is_what_was_committed() {
        let repository = repository(2);
        let history = History::open(repository.path(), 1).unwrap();
        let tree = history.tree(&history.start()).unwrap();
        let expected = Tree::from([
            ("deep/with a space\n".into(), Entry::File(vec![0, 159, 146, 150])),
            ("link".into(), Entry::Link("run.sh".into())),
            ("number".into(), Entry::File(b"2".into())),
            ("run.sh".into(), Entry::Program(b"#!/bin/sh".into())),
        ]);
        assert_eq!(tree, expected);
    }

    #[test]
    fn it_goes_from_the_oldest_to_the_newest_and_jumps_sometimes() {
        let repository = repository(6);
        let history = History::open(repository.path(), 5).unwrap();
        assert_eq!(number(&history, &history.start()), "2");
        let (mut seen, mut rng) = (vec![history.start()], Rng::new(3));
        for _ in 0..60 {
            seen.push(history.propose(&seen, &mut rng));
        }
        assert!(seen.windows(2).all(|pair| pair[0] != pair[1]));
        let known: Vec<_> = history.commits.iter().map(|commit| (commit, number(&history, commit))).collect();
        let number = |commit| known.iter().find(|(known, _)| *known == commit).unwrap().1.parse::<u8>().unwrap();
        let numbers: Vec<_> = seen.iter().map(number).collect();
        let next = numbers.windows(2).filter(|pair| pair[1] == pair[0] + 1).count();
        assert!((25..58).contains(&next), "{numbers:?}");
        assert!((2..=6).all(|number| numbers.contains(&number)), "{numbers:?}");
    }

    #[test]
    fn a_directory_that_is_no_repository_is_a_mistake() {
        let directory = tempfile::tempdir().unwrap();
        assert!(History::open(directory.path(), 5).is_err());
        assert!(History::open(repository(1).path(), 0).is_err());
    }

    #[test]
    fn a_commit_is_written_as_its_name() {
        let commit = Commit("0123456789abcdef".into());
        assert_eq!(serde_json::to_string(&commit).unwrap(), r#""0123456789abcdef""#);
        assert_eq!(commit.to_string(), "commit 0123456789ab");
    }
}
