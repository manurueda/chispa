//! What Git ignores in a worktree. It is not part of the source, and tests read it all the same: a `.env`, data that
//! somebody has downloaded, what a script has made. So if it is not as it was, a question about the source is another
//! one.
//!
//! What changes whenever our tests run is an exception. They write in it, or a program does that never stops, as a
//! server with its log. If that made another question, nothing would ever be known. But a person can save a `.env` too
//! while the tests run, and then the answer may be wrong. So a file has to do it in two runs, one after the other,
//! unless it was not there before: what tests leave behind is new the first time.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::{fs, io, process};

use chispa_snapshot::LeftOut;
use chispa_verdict::verdict::Digest;
use serde::{Deserialize, Serialize};

/// What we remember of it in one worktree.
pub struct Surroundings {
    file: PathBuf,
}

/// How it was when our tests ran for the last time.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Last {
    /// Its name in the question that they were answering, or nothing if there was nothing.
    name: Option<Digest>,
    /// What changed meanwhile, as it does.
    restless: BTreeSet<String>,
    /// The name of the rest.
    rest: Option<Digest>,
    /// What changed meanwhile for the first time.
    suspects: BTreeSet<String>,
    /// Everything that has been restless.
    habits: BTreeSet<String>,
}

impl Surroundings {
    /// It is remembered in this file, which does not have to exist.
    pub fn open(file: PathBuf) -> Self {
        Self { file }
    }

    /// The name of what there is now, or nothing if there is nothing. In another worktree with the same it is the same.
    pub fn name(&self, now: &LeftOut) -> Option<Digest> {
        let last = self.last();
        if name(now, &last.restless) == last.rest { last.name } else { name(now, &BTreeSet::new()) }
    }

    /// The name that all this had in the last question.
    pub fn in_last_question(&self) -> Option<Digest> {
        self.last().name
    }

    /// Our tests have run, in answer to a question where all this had a name. This is how it was before and how it is
    /// now. Returns what changed meanwhile for the first time: the tests may have read it before or after.
    pub fn leave(&self, asked: Option<Digest>, before: &LeftOut, now: &LeftOut) -> io::Result<BTreeSet<String>> {
        let last = self.last();
        let is_usual = |it: &String| !before.has(it) || last.habits.contains(it) || last.suspects.contains(it);
        let (restless, suspects): (BTreeSet<_>, _) = now.changed_since(before).into_iter().partition(is_usual);
        let habits = last.habits.union(&restless).cloned().collect();
        let new = Last { name: asked, rest: name(before, &restless), restless, suspects, habits };
        if new != last {
            self.remember(&new)?;
        }
        Ok(new.suspects)
    }

    fn remember(&self, last: &Last) -> io::Result<()> {
        // Two may answer at once.
        let unfinished = self.file.with_extension(process::id().to_string());
        fs::write(&unfinished, serde_json::to_vec(last)?)?;
        fs::rename(unfinished, &self.file)
    }

    /// If it cannot be read, somebody will answer again.
    fn last(&self) -> Last {
        fs::read(&self.file).ok().and_then(|it| serde_json::from_slice(&it).ok()).unwrap_or_default()
    }
}

fn name(of: &LeftOut, except: &BTreeSet<String>) -> Option<Digest> {
    of.name_without(except).map(|it| it.to_string().parse().expect("a name has 64 hexadecimal digits"))
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use chispa_snapshot::Worktree;

    use super::*;

    #[test]
    fn only_what_somebody_else_changes_has_another_name() {
        let dir = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| fs::write(dir.path().join(file), text).unwrap();
        assert!(Command::new("git").args(["init", "-q"]).current_dir(&dir).status().unwrap().success());
        write(".gitignore", "/.env\n/log\n/state\n");
        let look = || Worktree::find(dir.path()).unwrap().snapshot().unwrap().look_at_left_out().unwrap();
        let memory = tempfile::tempdir().unwrap();
        let surroundings = Surroundings::open(memory.path().join("surroundings"));
        let answer = |meanwhile: &dyn Fn()| {
            let (before, asked) = (look(), surroundings.name(&look()));
            meanwhile();
            (asked, surroundings.leave(asked, &before, &look()).unwrap().into_iter().collect::<Vec<_>>())
        };

        assert_eq!(answer(&|| ()), (None, vec![]));
        assert!(!memory.path().join("surroundings").exists(), "most worktrees have nothing");
        write(".env", "PORT=1");
        let (one, first) = answer(&|| write("log", "once"));
        assert!(one.is_some() && first.is_empty(), "our tests leave something new");
        for text in ["twice", "three times"] {
            assert_eq!(surroundings.name(&look()), one, "our tests wrote in it");
            write("log", text);
        }
        assert_eq!(surroundings.name(&look()), one, "it never stops");
        write(".env", "PORT=2");
        assert_ne!(surroundings.name(&look()), one);
        assert_ne!(answer(&|| ()).0, one);
        write("log", "now it had stopped");
        write(".env", "PORT=1");
        assert_ne!(surroundings.name(&look()), one, "so it counts again");

        // Somebody saves it while the tests run.
        let (asked, first) = answer(&|| write(".env", "PORT=3"));
        assert_eq!(first, [".env"]);
        assert_ne!(surroundings.name(&look()), asked, "which one have they read?");
        write(".env", "PORT=1");
        assert_eq!(surroundings.name(&look()), asked);
        // A server that was there before us has to do it twice, and then nobody forgets it.
        write("state", "0");
        assert_eq!(answer(&|| write("state", "1")).1, ["state"]);
        assert!(answer(&|| write("state", "2")).1.is_empty());
        assert!(answer(&|| ()).1.is_empty());
        let (asked, first) = answer(&|| write("state", "3"));
        assert_eq!((surroundings.name(&look()), first), (asked, vec![]));
    }
}
