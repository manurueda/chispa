//! What Git ignores in a worktree. It is not part of the source, and tests read it all the same: a `.env`, data that
//! somebody has downloaded, what a script has made. So if it is not as it was, a question about the source is another
//! one.
//!
//! What changes whenever our tests run is an exception. They write in it, or a program does that never stops, as a
//! server with its log. If that made another question, nothing would ever be known. But a person can save a `.env` too
//! while the tests run, and then the answer may be wrong. So a file has to do it in two runs, one after the other. If
//! it was not there before, most often the tests leave it behind, and then it counts as they have left it: when
//! somebody changes it later, that is another question.
//!
//! What our tests leave makes no other question, or whoever waits would not find the one that they asked. But the tests
//! of another command can read it, and in another worktree it is not there. So it has a name of its own, and an answer
//! is only about a source with exactly the same.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::path::PathBuf;
use std::{fs, io};

use chispa_process::files::if_there;
use chispa_snapshot::LeftOut;
use chispa_verdict::verdict::Digest;
use serde::{Deserialize, Serialize};

use crate::notes;

/// What we remember of it in one worktree.
pub struct Surroundings {
    file: PathBuf,
}

/// How we call all this at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Named {
    /// Its name in a question, or nothing if there is nothing.
    pub name: Option<Digest>,
    /// The name of what has come and gone since then because of our tests, or nothing if nothing has.
    pub left: Option<Digest>,
    /// The number of the last [change](Last::change) by then.
    change: u64,
}

/// How it was when our tests ran for the last time.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Last {
    /// How many times this has been something else. If it is not the same number when a run begins and when it ends,
    /// another one has ended meanwhile.
    change: u64,
    /// Its name in the question that they were answering, or nothing if there was nothing.
    name: Option<Digest>,
    /// The name of what they, and those before them, had left at the end. An older file does not say it. Then it is as
    /// if it were not there, because they may have left something.
    #[serde(deserialize_with = "Option::deserialize")]
    left: Option<Digest>,
    /// What changed meanwhile, as it does.
    restless: BTreeSet<String>,
    /// The name of the rest.
    rest: Option<Digest>,
    /// What changed meanwhile for the first time.
    suspects: BTreeSet<String>,
    /// What was not there before, and how it was at the end.
    new: BTreeMap<String, String>,
    /// Everything that has changed in two runs, one after the other.
    habits: BTreeSet<String>,
}

impl Surroundings {
    /// It is remembered in this file, which does not have to exist.
    pub fn open(file: PathBuf) -> Self {
        Self { file }
    }

    /// The name of what there is now. In another worktree with the same it is the same.
    pub fn name(&self, now: &LeftOut) -> io::Result<Named> {
        let last = self.last()?;
        // Somebody may have taken it away, and then the question is the same as before our tests.
        let is_as_left = last.new.iter().all(|(path, how)| now.how(path).is_none_or(|it| it == *how));
        if !is_as_left || name(now, &last.restless) != last.rest {
            return Ok(Named { name: name(now, &BTreeSet::new()), left: None, change: last.change });
        }
        let gone: Vec<_> = last.new.keys().filter(|it| !now.has(it)).collect();
        let left = if gone.is_empty() { last.left } else { and(last.left, &gone) };
        Ok(Named { name: last.name, left, change: last.change })
    }

    /// The name that all this had when our tests ended for the last time.
    pub fn after_last_question(&self) -> io::Result<Named> {
        let Last { name, left, change, .. } = self.last()?;
        Ok(Named { name, left, change })
    }

    /// Our tests have run, in answer to a question where all this had a name. This is how it was before and how it is
    /// now. Returns the name of what is left by now, and what changed meanwhile for the first time: the tests may have
    /// read it before or after.
    pub fn leave(
        &self,
        asked: Named,
        before: &LeftOut,
        now: &LeftOut,
    ) -> io::Result<(Option<Digest>, BTreeSet<String>)> {
        let last = self.last()?;
        // Two that run at the same time see the same change, and that is not twice.
        let is_next = last.change == asked.change;
        let has_changed = |it: &String| last.suspects.contains(it) || last.new.contains_key(it);
        let is_habit = |it: &String| last.habits.contains(it) || is_next && has_changed(it);
        let changed = now.changed_since(before).into_iter();
        let (restless, suspects): (BTreeSet<_>, _) = changed.partition(|it| !before.has(it) || is_habit(it));
        let came_or_went: Vec<_> =
            restless.iter().filter(|it| before.has(it) != now.has(it)).map(|it| (it, now.how(it))).collect();
        let left = if came_or_went.is_empty() { asked.left } else { and(asked.left, &came_or_went) };
        let (habits, new): (BTreeSet<_>, _) = restless.iter().cloned().partition(is_habit);
        let new = new.into_iter().filter_map(|it| now.how(&it).map(|how| (it, how))).collect();
        let habits = habits.union(&last.habits).cloned().collect();
        let (rest, change) = (name(before, &restless), last.change);
        let mut this = Last { change, name: asked.name, left, restless, rest, suspects, new, habits };
        if this != last {
            this.change += 1;
            notes::write(&self.file, &this)?;
        }
        Ok((left, this.suspects))
    }

    /// If it is not whole, somebody will answer again.
    fn last(&self) -> io::Result<Last> {
        let failed = |error: io::Error| io::Error::new(error.kind(), format!("{}: {error}", self.file.display()));
        let text = if_there(fs::read(&self.file)).map_err(failed)?;
        Ok(text.and_then(|it| serde_json::from_slice(&it).ok()).unwrap_or_default())
    }
}

/// What was left all the time. If that is not the same before and after, nobody knows who saw what, and this is a name
/// that nobody will ask about.
pub fn throughout(before: Option<Digest>, after: Option<Digest>) -> Option<Digest> {
    if before == after { after } else { and(before, &after) }
}

/// The name of what was left, with what has happened since.
fn and(left: Option<Digest>, since: &impl Debug) -> Option<Digest> {
    Some(blake3::hash(format!("{left:?} {since:?}").as_bytes()).into())
}

fn name(of: &LeftOut, except: &BTreeSet<String>) -> Option<Digest> {
    of.name_without(except).map(|it| blake3::Hash::from(it).into())
}

#[cfg(test)]
mod tests {
    use chispa_snapshot::Worktree;

    use super::*;

    #[test]
    fn only_what_somebody_else_changes_has_another_name() {
        let dir = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| fs::write(dir.path().join(file), text).unwrap();
        assert!(chispa_process::command("git").args(["init", "-q"]).current_dir(&dir).status().unwrap().success());
        write(".gitignore", "/.env\n/log\n/state\n");
        let look = || Worktree::find(dir.path()).unwrap().snapshot().unwrap().look_at_left_out().unwrap();
        let memory = tempfile::tempdir().unwrap();
        let surroundings = Surroundings::open(memory.path().join("surroundings"));
        let named = || surroundings.name(&look()).unwrap().name;
        let answer = |meanwhile: &dyn Fn()| {
            let (before, asked) = (look(), surroundings.name(&look()).unwrap());
            meanwhile();
            let (_, first) = surroundings.leave(asked, &before, &look()).unwrap();
            (asked.name, first.into_iter().collect::<Vec<_>>())
        };

        assert_eq!(answer(&|| ()), (None, vec![]));
        assert!(!memory.path().join("surroundings").exists(), "most worktrees have nothing");
        write(".env", "PORT=1");
        let (one, first) = answer(&|| write("log", "once"));
        assert!(one.is_some() && first.is_empty(), "our tests leave something new");
        assert_eq!(named(), one, "it is as they have left it");
        write("log", "twice");
        assert_ne!(named(), one, "and now it was somebody else");
        fs::remove_file(dir.path().join("log")).unwrap();
        assert_eq!(named(), one, "all is as it was before");
        write("log", "once");
        assert!(answer(&|| write("log", "twice")).1.is_empty(), "two runs, one after the other");
        assert_eq!(named(), one);
        write("log", "three times");
        assert_eq!(named(), one, "it never stops");
        write(".env", "PORT=2");
        assert_ne!(named(), one);
        assert_ne!(answer(&|| ()).0, one);
        write("log", "now it had stopped");
        write(".env", "PORT=1");
        assert_ne!(named(), one, "so it counts again");

        // Somebody saves it while the tests run.
        let (asked, first) = answer(&|| write(".env", "PORT=3"));
        assert_eq!(first, [".env"]);
        assert_ne!(named(), asked, "which one have they read?");
        write(".env", "PORT=1");
        assert_eq!(named(), asked);
        // A server that was there before us has to do it twice, and then nobody forgets it.
        write("state", "0");
        assert_eq!(answer(&|| write("state", "1")).1, ["state"]);
        assert!(answer(&|| write("state", "2")).1.is_empty());
        assert!(answer(&|| ()).1.is_empty());
        let (asked, first) = answer(&|| write("state", "3"));
        assert_eq!((named(), first), (asked, vec![]));
    }

    #[test]
    fn what_our_tests_leave_has_a_name_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| fs::write(dir.path().join(file), text).unwrap();
        assert!(chispa_process::command("git").args(["init", "-q"]).current_dir(&dir).status().unwrap().success());
        write(".gitignore", "/data\n/more\n/latest\n");
        let look = || Worktree::find(dir.path()).unwrap().snapshot().unwrap().look_at_left_out().unwrap();
        let memory = tempfile::tempdir().unwrap();
        let file = memory.path().join("surroundings");
        let surroundings = Surroundings::open(file.clone());
        let named = || surroundings.name(&look()).unwrap();
        let after = |meanwhile: &dyn Fn()| {
            let (before, asked) = (look(), named());
            meanwhile();
            let (left, _) = surroundings.leave(asked, &before, &look()).unwrap();
            for now in [named(), surroundings.after_last_question().unwrap()] {
                assert_eq!((now.name, now.left), (asked.name, left), "it is the same question");
            }
            left
        };

        assert_eq!(after(&|| ()), None);
        let data = after(&|| write("data", "hello"));
        assert!(data.is_some());
        assert_eq!(after(&|| ()), data, "the next one has left nothing");
        let both = after(&|| write("more", "hello"));
        assert!(both.is_some() && both != data);
        fs::remove_file(dir.path().join("more")).unwrap();
        let gone = named().left;
        assert!(gone.is_some() && gone != both, "somebody has taken it away");
        assert_eq!(after(&|| ()), gone);
        let latest = after(&|| write("latest", "1"));
        assert_eq!(after(&|| write("latest", "2")), latest, "they write it again each time, and it was there already");
        assert_eq!(after(&|| write("latest", "3")), latest);

        // An older version did not write down whether they had left something.
        let mut older: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert!(older.as_object_mut().unwrap().remove("left").is_some());
        fs::write(&file, older.to_string()).unwrap();
        let all = named();
        assert!(all.name.is_some() && all.left.is_none(), "so what there is counts whole: {all:?}");
        write("data", "bye");
        assert_ne!(named(), all);
    }

    #[test]
    fn two_commands_at_the_same_time_are_not_one_after_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| fs::write(dir.path().join(file), text).unwrap();
        assert!(chispa_process::command("git").args(["init", "-q"]).current_dir(&dir).status().unwrap().success());
        write(".gitignore", "/.env\n/data\n");
        write(".env", "PORT=1");
        let look = || Worktree::find(dir.path()).unwrap().snapshot().unwrap().look_at_left_out().unwrap();
        let memory = tempfile::tempdir().unwrap();
        let surroundings = Surroundings::open(memory.path().join("surroundings"));
        let named = || surroundings.name(&look()).unwrap().name;

        // While both run, somebody saves a file once, and the tests of one of them leave another one.
        let (before, asked) = (look(), surroundings.name(&look()).unwrap());
        write(".env", "PORT=2");
        write("data", "hello");
        for _ in 0..2 {
            let (_, first) = surroundings.leave(asked, &before, &look()).unwrap();
            assert_eq!(first.into_iter().collect::<Vec<_>>(), [".env"], "which one have they read?");
        }
        assert_ne!(named(), asked.name);
        write(".env", "PORT=1");
        assert_eq!(named(), asked.name);
        write("data", "bye");
        assert_ne!(named(), asked.name, "and this was somebody else");
    }
}
