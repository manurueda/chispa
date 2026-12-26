//! Which tests of a program go together, and the name of all that each group of them can reach (`chispa-reach`).
//!
//! That is in the files that the program was linked from (`chispa-link`), and to read all of them takes a while. So
//! what comes out stays next to the program, and so does how long it took: after an edit we only look again if that can
//! save more than it takes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chispa_reach::{Part, RULES};
use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use super::{beside, millis};
use crate::arguments::Reason;
use crate::key::Key;
use crate::stamp::{Moment, Stamp};

/// Tests that run together or not at all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Group {
    /// The name of all that they can reach, and of how it was put together.
    pub name: Digest,
    pub tests: Vec<String>,
}

/// What is written about a program.
#[derive(Serialize, Deserialize)]
struct Note {
    rules: String,
    /// How the program was.
    stamp: Stamp,
    /// Or why nobody can tell.
    groups: Result<Vec<Group>, Reason>,
    /// How long it took to find that out, in milliseconds.
    took: u64,
}

/// To look at what the tests of a program reach pays only if all of them take this many times as long. An edit does not
/// leave out all of them, and whoever asks waits for both.
const TIMES: u64 = 3;
/// What is as short as this, in milliseconds, nobody notices.
const LITTLE: u64 = 50;
/// How many bytes of the files of a large program we read in a millisecond, at best, on the Linux machines of GitHub.
const SPEED: u64 = 400_000;
/// How long we remember that it does not pay. Then somebody can have changed what all the tests shared.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// From this size on, in bytes, only one program is read at a time, because each one takes much memory.
const LARGE: u64 = 50_000_000;

type Read = fn(&Path, u64) -> Result<Vec<Group>, Reason>;

impl Note {
    /// Whether it pays to look at the next program with this name, if all of it takes `whole` milliseconds. When all
    /// the tests are together there is nothing to leave out.
    fn pays(&self, whole: u64) -> bool {
        let is_apart = self.groups.as_ref().is_ok_and(|it| it.len() > 1);
        self.took <= LITTLE || (is_apart && self.took.saturating_mul(TIMES) <= whole)
    }
}

/// The groups of the program that is there now, all of which takes `whole` milliseconds. It is an error if it takes too
/// long to see them.
pub(super) fn groups(program: &Path, whole: u64) -> Result<Vec<Group>, Reason> {
    groups_by(program, whole, read)
}

fn groups_by(program: &Path, whole: u64, read: Read) -> Result<Vec<Group>, Reason> {
    let stamp = || Stamp::of(program).map_err(|error| format!("{}: {error}", program.display()));
    let (before, begin, file) = (stamp()?, Moment::now(), place(program));
    let note = fs::read(&file).ok().and_then(|it| serde_json::from_slice::<Note>(&it).ok());
    if let Some(note) = note.filter(|it| it.rules == RULES) {
        if note.stamp == before {
            return note.groups;
        }
        if !note.pays(whole) && is_of_today(&file) {
            return Err("to see what its tests reach takes longer than it saves".into());
        }
    }
    let alone = alone(program);
    let started = Instant::now();
    let groups = read(program, whole);
    let took = millis(started.elapsed());
    drop(alone);
    if stamp()? != before {
        return Err(format!("{} changed while we read it", program.display()));
    }
    // One that is as new as this can change again and not show it.
    if before.is_older_than(begin)
        && let Ok(note) = serde_json::to_vec(&Note { rules: RULES.into(), stamp: before, groups: groups.clone(), took })
    {
        // Without it we read everything again the next time.
        let _ = crate::beside::write(&file, note);
    }
    groups
}

/// The file for what we know of a program. The next one with its name has to find it, although Cargo may delete all
/// that was next to this one.
fn place(program: &Path) -> PathBuf {
    let file = beside(program, "groups");
    match (program.parent(), file.file_name()) {
        (Some(folder), Some(name)) => crate::beside::ours(folder).join(name),
        _ => file,
    }
}

/// Whether somebody wrote a file less than a day ago.
fn is_of_today(file: &Path) -> bool {
    let age = fs::metadata(file).and_then(|it| it.modified()).ok().and_then(|it| it.elapsed().ok());
    age.is_some_and(|it| it < DAY)
}

/// Waits until nobody else in this process reads a large program, if this is one.
fn alone(program: &Path) -> Option<MutexGuard<'static, ()>> {
    static ONE: Mutex<()> = Mutex::new(());
    let is_large = fs::metadata(program).is_ok_and(|it| it.len() >= LARGE);
    is_large.then(|| ONE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Whether files of that many bytes can be read in time.
fn is_in_time(size: u64, whole: u64) -> bool {
    (size / SPEED).saturating_mul(TIMES) <= whole
}

/// Reads all that a program is made of.
fn read(program: &Path, whole: u64) -> Result<Vec<Group>, Reason> {
    let environment = crate::environment(std::env::vars_os());
    let made = chispa_link::made_of(program, &environment)?;
    let size = made.files.iter().filter_map(|it| Some(fs::metadata(it).ok()?.len())).sum();
    if !is_in_time(size, whole) {
        return Err("it is too large to see in time what its tests reach".into());
    }
    let content = |it: &PathBuf| chispa_reach::content(it).map_err(|error| format!("{}: {error}", it.display()));
    let contents = made.files.iter().map(content).collect::<Result<Vec<_>, _>>()?;
    let parts: Vec<_> = made.files.iter().zip(&contents).map(|(path, bytes)| Part { path, bytes }).collect();
    let groups = chispa_reach::groups(&parts)?;
    if chispa_link::made_of(program, &environment)? != made {
        return Err(format!("what {} is made of changed while we read it", program.display()));
    }
    let name = |key: &[u8]| {
        let mut name = Key::new("group");
        name.add("reaches", &Digest::of(key).to_string());
        made.how.iter().for_each(|it| name.add("linked with", it));
        name.digest()
    };
    Ok(groups.into_iter().map(|it| Group { name: name(&it.key), tests: it.tests }).collect())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs::File;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::thread::{scope, sleep};
    use std::time::SystemTime;

    use super::*;

    thread_local!(static READ: Cell<u32> = const { Cell::new(0) });

    /// Takes every line of a program for the name of a test.
    fn lines(program: &Path, _: u64) -> Result<Vec<Group>, Reason> {
        READ.set(READ.get() + 1);
        let text = fs::read_to_string(program).unwrap();
        if text == "?" { Err("nobody can tell".into()) } else { Ok(text.lines().map(group).collect()) }
    }

    fn group(test: &str) -> Group {
        Group { name: Digest::of(test.as_bytes()), tests: vec![test.into()] }
    }

    #[test]
    fn a_program_is_read_once() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("leaf");
        for (text, groups) in [("a\nb", Ok(vec![group("a"), group("b")])), ("?", Err("nobody can tell".to_owned()))] {
            fs::write(&program, text).unwrap();
            sleep(Duration::from_millis(20));
            READ.set(0);
            assert_eq!([(); 2].map(|()| groups_by(&program, 0, lines)), [groups.clone(), groups]);
            assert_eq!(READ.get(), 1, "{text}");
        }
        fs::write(dir.path().join("leaf.groups"), "{}").unwrap();
        assert!(groups_by(&program, 0, lines).is_err() && READ.get() == 2, "somebody else wrote that");
    }

    #[test]
    fn one_that_changes_meanwhile_is_not_known() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("leaf");
        fs::write(&program, "a").unwrap();
        let changes = |program: &Path, whole| {
            let groups = lines(program, whole);
            fs::write(program, "another").unwrap();
            groups
        };
        assert!(groups_by(&program, 0, changes).unwrap_err().contains("changed while"));
        assert!(!dir.path().join("leaf.groups").exists());
        assert!(groups(&program, u64::MAX).unwrap_err().contains("leaf"), "nobody has linked it");
    }

    /// Whether somebody reads the next program with a name, if it took this long to see the groups of the last one,
    /// this many hours ago, and all of it takes `whole`.
    fn is_read_again(took: u64, tests: &str, hours: u64, whole: u64) -> bool {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("leaf");
        fs::write(&program, tests).unwrap();
        let groups = lines(&program, whole);
        let note = Note { rules: RULES.into(), stamp: Stamp::of(&program).unwrap(), groups, took };
        let file = dir.path().join("leaf.groups");
        fs::write(&file, serde_json::to_vec(&note).unwrap()).unwrap();
        let written = SystemTime::now() - Duration::from_secs(hours * 60 * 60);
        File::options().write(true).open(file).unwrap().set_modified(written).unwrap();
        fs::write(&program, "another\nprogram").unwrap();
        READ.set(0);
        assert_eq!(groups_by(&program, whole, lines).is_ok(), READ.get() == 1);
        READ.get() == 1
    }

    #[test]
    fn after_an_edit_nobody_looks_where_it_takes_longer_than_it_saves() {
        for (took, tests, hours, whole, expected) in [
            (1000, "a\nb", 0, 3000, true),
            (1000, "a\nb", 0, 2999, false),
            (1000, "a\nb", 25, 2999, true),
            (1000, "a", 0, 60_000, false),
            (1000, "?", 0, 60_000, false),
            (1000, "a", 25, 60_000, true),
            (LITTLE, "a", 0, 1000, true),
        ] {
            assert_eq!(is_read_again(took, tests, hours, whole), expected, "{took} {tests:?} {hours} {whole}");
        }
    }

    #[test]
    fn a_program_that_is_too_large_is_not_even_read_once() {
        assert!(is_in_time(400_000_000, 3000) && !is_in_time(400_000_000, 2999));
        assert!(is_in_time(0, 0) && !is_in_time(u64::MAX, 60_000));
    }

    #[test]
    fn what_we_know_of_a_program_is_there_for_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("1/out/leaf");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::create_dir(dir.path().join("1/fingerprint")).unwrap();
        fs::write(&program, "a").unwrap();
        sleep(Duration::from_millis(20));
        groups_by(&program, 0, lines).unwrap();
        // As Cargo does since 1.102.
        fs::remove_dir_all(program.parent().unwrap()).unwrap();
        assert!(place(&program).exists());
    }

    #[test]
    fn only_one_large_program_is_read_at_a_time() {
        static NOW: AtomicU32 = AtomicU32::new(0);
        static MOST: AtomicU32 = AtomicU32::new(0);
        let slow: Read = |program, _| {
            MOST.fetch_max(NOW.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            // Two small ones have to meet, and on a busy machine the second one can come late.
            let patience = if fs::metadata(program).unwrap().len() == LARGE { 10 } else { 1000 };
            let is_alone = |_: &i32| MOST.load(Ordering::SeqCst) < 2;
            (0..patience).take_while(is_alone).for_each(|_| sleep(Duration::from_millis(10)));
            NOW.fetch_sub(1, Ordering::SeqCst);
            Ok(vec![group("a")])
        };
        for (size, most) in [(LARGE, 1), (1, 2)] {
            let dir = tempfile::tempdir().unwrap();
            MOST.store(0, Ordering::SeqCst);
            scope(|scope| {
                for name in ["one", "two"] {
                    let program = dir.path().join(name);
                    File::create(&program).unwrap().set_len(size).unwrap();
                    scope.spawn(move || groups_by(&program, 0, slow).unwrap());
                }
            });
            assert_eq!(MOST.load(Ordering::SeqCst), most, "{size}");
        }
    }
}
