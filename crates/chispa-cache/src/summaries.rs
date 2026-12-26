//! What `chispa-edge` read in the files of a crate, so that after an edit it only reads the ones that changed.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;

use chispa_edge::{RULES, Summary};
use chispa_store::Digest;

use crate::beside;

/// By what is in each file.
pub(crate) type Summaries = BTreeMap<Digest, Summary>;

/// The summaries of some files, given what is in each of them. They are kept in a file for the next time, with the
/// name of the rules that made them.
pub(crate) fn of(files: &[(Digest, PathBuf)], kept: &Path) -> io::Result<Summaries> {
    let mut known = read_kept(kept).unwrap_or_default();
    let before = known.len();
    known.retain(|digest, _| files.iter().any(|it| it.0 == *digest));
    let missing: Vec<_> = files.iter().filter(|it| !known.contains_key(&it.0)).collect();
    if missing.is_empty() && known.len() == before {
        return Ok(known);
    }
    let threads = thread::available_parallelism().map_or(1, |it| it.get()).min(missing.len()).max(1);
    let read = thread::scope(|scope| {
        let work = missing.chunks(missing.len().div_ceil(threads).max(1));
        let work: Vec<_> =
            work.map(|files| scope.spawn(move || files.iter().map(|it| read(it)).collect::<Vec<_>>())).collect();
        work.into_iter().flat_map(|it| it.join().unwrap_or_default()).collect::<io::Result<Vec<_>>>()
    })?;
    known.extend(read);
    // Without it they would be read again, and that is all.
    let _ = beside::write(kept, serde_json::to_vec(&(RULES, &known))?);
    Ok(known)
}

/// Those of the last time, if other rules would not say something else.
fn read_kept(kept: &Path) -> Option<Summaries> {
    let (rules, summaries): (String, Summaries) = serde_json::from_slice(&fs::read(kept).ok()?).ok()?;
    (rules == RULES).then_some(summaries)
}

fn read((digest, file): &(Digest, PathBuf)) -> io::Result<(Digest, Summary)> {
    let contents = fs::read(file)?;
    if Digest::of(&contents) != *digest {
        return Err(io::Error::other(format!("{} has just changed", file.display())));
    }
    Ok((*digest, Summary::of(&contents)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changed_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join("kept");
        let write = |name: &str, text: &str| {
            fs::write(dir.path().join(name), text).unwrap();
            (Digest::of(text.as_bytes()), dir.path().join(name))
        };
        let [one, two] = [write("one.rs", "fn one() {}"), write("two.rs", "fn two() {}")];
        let first = of(&[one.clone(), two.clone()], &kept).unwrap();
        assert_eq!(first.len(), 2);
        // If it were read, it would not be there.
        fs::remove_file(&two.1).unwrap();
        let other = write("one.rs", "fn other() {}");
        let second = of(&[other.clone(), two.clone()], &kept).unwrap();
        assert_eq!(second.keys().collect::<Vec<_>>().len(), 2);
        assert_eq!(second[&two.0], first[&two.0]);
        assert!(!second.contains_key(&one.0), "nobody asks for it any more");
        assert!(of(&[one], &kept).is_err(), "that is not what is in the file now");
        assert_eq!(of(&[other], &kept).unwrap().len(), 1);
    }

    #[test]
    fn what_other_rules_said_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let (kept, file) = (dir.path().join("kept"), dir.path().join("one.rs"));
        fs::write(&file, "fn one() {}").unwrap();
        let (one, other) = (Summary::of(b"fn one() {}"), Summary::of(b"fn other() {}"));
        let digest = Digest::of(b"fn one() {}");
        let ask = |rules: &str| {
            fs::write(&kept, serde_json::to_vec(&(rules, Summaries::from([(digest, other.clone())]))).unwrap())
                .unwrap();
            of(&[(digest, file.clone())], &kept).unwrap().remove(&digest).unwrap()
        };
        assert_eq!(ask(RULES), other, "nobody reads again what these rules have read");
        assert_eq!(ask("others"), one);
        assert_eq!(of(&[(digest, file.clone())], &kept).unwrap()[&digest], one, "and it is kept");
    }
}
