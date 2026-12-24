//! Files where every line is a fact, and facts are only added.
//!
//! Many processes may write at once, and any of them may die in the middle of a line. Each line is written in one
//! call, at the end of the file, which the system does not mix with others. It also begins with a line break of its
//! own: if whoever came before left half a line, only that half is lost. No lock is needed.

use std::io::{self, Write};
use std::path::Path;

use serde::Serialize;
use serde::de::{DeserializeOwned, IgnoredAny};

use crate::disk;

/// Adds one line. The file, and its directory if there was none, are for this user only.
pub fn append(file: &Path, line: &impl Serialize) -> io::Result<()> {
    file.parent().map_or(Ok(()), disk::folder)?;
    let mut bytes = vec![b'\n'];
    serde_json::to_writer(&mut bytes, line)?;
    bytes.push(b'\n');
    disk::open(file, |it| it.append(true))?.write_all(&bytes)
}

/// Every complete line, the oldest first. A file that is not there has none.
///
/// Half a line is skipped. A complete one that means nothing to us comes from a newer version, and then nothing is
/// returned: guessing without it could be worse than not knowing.
pub fn read<T: DeserializeOwned>(file: &Path) -> io::Result<Vec<T>> {
    let bytes = disk::read(file)?.unwrap_or_default();
    let mut lines = Vec::new();
    for line in bytes.split(|it| *it == b'\n').filter(|it| !it.is_empty()) {
        match serde_json::from_slice(line) {
            Ok(it) => lines.push(it),
            // Half an object is never valid, so this is a whole one that we do not understand.
            Err(_) if serde_json::from_slice::<IgnoredAny>(line).is_ok() => {
                let reason = format!("a newer version has written in {}", file.display());
                return Err(io::Error::new(io::ErrorKind::InvalidData, reason));
            }
            Err(_) => {}
        }
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::os::unix::fs::PermissionsExt;
    use std::thread;

    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Fact {
        Spark { from: usize, number: usize },
    }

    fn facts(file: &Path) -> Vec<usize> {
        read(file).unwrap().into_iter().map(|Fact::Spark { number, .. }| number).collect()
    }

    fn add(file: &Path, number: usize) {
        append(file, &Fact::Spark { from: 0, number }).unwrap();
    }

    #[test]
    fn what_is_added_is_read_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new/facts");
        assert_eq!(facts(&file), [0; 0], "there is no file yet");
        (1..4).for_each(|it| add(&file, it));
        assert_eq!(facts(&file), [1, 2, 3]);
    }

    #[test]
    fn nothing_comes_back_after_somebody_has_taken_it_away() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let file = home.join("new/facts");
        fs::create_dir(&home).unwrap();
        add(&file, 1);
        fs::remove_dir_all(&home).unwrap();
        assert_eq!(append(&file, &Fact::Spark { from: 0, number: 2 }).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert!(!home.exists());
    }

    #[test]
    fn half_a_line_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("facts");
        add(&file, 1);
        File::options().append(true).open(&file).unwrap().write_all(b"\n{\"spark\":{\"from\":0,\"num").unwrap();
        assert_eq!(facts(&file), [1], "it is at the end");
        add(&file, 3);
        assert_eq!(facts(&file), [1, 3], "it is in the middle");
    }

    #[test]
    fn a_line_from_the_future_is_not_guessed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("facts");
        add(&file, 1);
        append(&file, &serde_json::json!({"flame": {}})).unwrap();
        let error = read::<Fact>(&file).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("newer version"), "{error}");
    }

    #[test]
    fn many_can_write_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("facts");
        thread::scope(|scope| {
            for from in 0..8 {
                let file = &file;
                scope.spawn(move || (0..200).for_each(|number| append(file, &Fact::Spark { from, number }).unwrap()));
            }
        });
        let facts: Vec<Fact> = read(&file).unwrap();
        for who in 0..8 {
            let theirs = facts.iter().filter(|Fact::Spark { from, .. }| *from == who);
            let numbers: Vec<_> = theirs.map(|Fact::Spark { number, .. }| *number).collect();
            assert_eq!(numbers, (0..200).collect::<Vec<_>>(), "all of them, in order");
        }
    }

    #[test]
    fn nobody_else_can_read_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new/facts");
        add(&file, 1);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
    }
}
