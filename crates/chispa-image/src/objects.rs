//! The object files that a program was linked from, as they are on disk now.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use object::read::ReadCache;
use object::read::archive::ArchiveFile;

/// Knows when the object files were written. The debug map has their times, and debuggers ignore those that do
/// not match.
pub trait Objects {
    /// The time of the one at a path, in seconds since 1970, or at a place of an archive, as `lib.a(member.o)`.
    /// An archive can have several with the same name. None if it is not there.
    fn times(&mut self, path: &[u8]) -> Vec<u64>;
}

/// Those on disk. It reads each archive once, and only the names and times of what it has inside.
#[derive(Debug, Default)]
pub struct ObjectFiles {
    archives: HashMap<PathBuf, HashMap<Vec<u8>, Vec<u64>>>,
}

impl Objects for ObjectFiles {
    fn times(&mut self, path: &[u8]) -> Vec<u64> {
        let file = Path::new(OsStr::from_bytes(path));
        if let Ok(metadata) = fs::metadata(file) {
            let written = metadata.modified().ok().and_then(|it| it.duration_since(UNIX_EPOCH).ok());
            return written.map(|it| it.as_secs()).into_iter().collect();
        }
        let Some((archive, member)) = member(path) else { return Vec::new() };
        let archive = Path::new(OsStr::from_bytes(archive));
        if !self.archives.contains_key(archive) {
            self.archives.insert(archive.to_owned(), read(archive).unwrap_or_default());
        }
        self.archives[archive].get(member).cloned().unwrap_or_default()
    }
}

/// The two parts of `lib.a(member.o)`.
fn member(path: &[u8]) -> Option<(&[u8], &[u8])> {
    let path = path.strip_suffix(b")")?;
    let place = path.iter().rposition(|it| *it == b'(')?;
    Some((&path[..place], &path[place + 1..]))
}

/// The times of everything in an archive, by name. `None` if it cannot be read to the end.
fn read(path: &Path) -> Option<HashMap<Vec<u8>, Vec<u64>>> {
    // Opening anything else could wait forever.
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let file = ReadCache::new(File::open(path).ok()?);
    let mut times: HashMap<Vec<u8>, Vec<u64>> = HashMap::new();
    for member in ArchiveFile::parse(&file).ok()?.members() {
        let member = member.ok()?;
        times.entry(member.name().to_vec()).or_default().push(member.date()?);
    }
    Some(times)
}

#[cfg(test)]
mod tests {
    use std::fs::FileTimes;
    use std::time::Duration;

    use super::*;

    /// An archive as the two tools of Apple and LLVM write it: long names go before the content.
    fn archive(members: &[(&str, u64)]) -> Vec<u8> {
        let mut archive = b"!<arch>\n".to_vec();
        for (name, time) in members {
            let content = b"content!";
            let header = format!("#1/{:<13}{time:<12}{:<6}{:<6}{:<8}{:<10}`\n", name.len(), 0, 0, 644, name.len() + 8);
            archive.extend(header.as_bytes());
            archive.extend(name.as_bytes());
            archive.extend(content);
            archive.resize(archive.len().next_multiple_of(2), b'\n');
        }
        archive
    }

    #[test]
    fn a_file_has_its_own_time() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("one.o");
        let file = File::create(&path).unwrap();
        file.set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_millis(1_700_000_000_900))).unwrap();
        let mut objects = ObjectFiles::default();
        assert_eq!(objects.times(path.as_os_str().as_bytes()), [1_700_000_000]);
        assert_eq!(objects.times(b"/no/such/file.o"), [0; 0]);
    }

    #[test]
    fn a_member_has_the_time_that_its_archive_says() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("lib(1).a");
        fs::write(&path, archive(&[("one.o", 7), ("two.o", 8), ("one.o", 9)])).unwrap();
        let mut objects = ObjectFiles::default();
        let mut times = |member: &str| objects.times(format!("{}{member}", path.display()).as_bytes());
        assert_eq!(times("(one.o)"), [7, 9]);
        assert_eq!(times("(two.o)"), [8]);
        assert_eq!(times("(three.o)"), [0; 0]);
        assert_eq!(times("(one.o"), [0; 0]);
    }

    #[test]
    fn something_that_is_not_an_archive_has_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let mut objects = ObjectFiles::default();
        assert_eq!(objects.times(format!("{}(one.o)", directory.path().display()).as_bytes()), [0; 0]);
        let path = directory.path().join("damaged.a");
        let mut damaged = archive(&[("one.o", 7)]);
        damaged.truncate(40);
        fs::write(&path, damaged).unwrap();
        assert_eq!(objects.times(format!("{}(one.o)", path.display()).as_bytes()), [0; 0]);
    }
}
