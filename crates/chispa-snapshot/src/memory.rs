//! What we know of some files, to see later what somebody did to them.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chispa_process::files::if_there;

use crate::content::Oid;
use crate::stat::{Stat, Time};

/// The first line. With another way to write it, it will have another number.
const START: &[u8] = b"chispa files 1\n";

/// What we know of some files.
#[derive(Debug, Default)]
pub(crate) struct Memory {
    /// Sorted by path.
    pub files: Vec<Written>,
    /// When it was written down.
    at: Time,
}

/// A file that we wrote or read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Written {
    pub path: Vec<u8>,
    pub what: What,
    /// What the system said of it then.
    pub stat: Stat,
}

/// Where the content of a file came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum What {
    /// This is what it says.
    Content(Oid),
    /// This is where the link leads.
    Link(Oid),
    /// Git wrote it from what it keeps with this name.
    Converted(Oid),
    /// It was a file that Git ignores, and the system said this of it.
    Ignored(Stat),
    /// It was a folder with nothing in it.
    Empty,
    /// We were about to write it, and nobody knows whether we did.
    Unknown,
}

impl Memory {
    /// Reads what was written down, together with what was about to be written if somebody stopped us. Nothing, if it
    /// is not exactly what we wrote.
    pub fn read_with(path: &Path, pending: &Path) -> io::Result<Option<Self>> {
        let Some(mut memory) = Self::read(path)? else { return Ok(None) };
        if pending.exists() {
            let Some(unknown) = Self::read(pending)? else { return Ok(None) };
            let known = memory.files.into_iter().map(|it| (it.path.clone(), it));
            let mut files: BTreeMap<_, _> = known.collect();
            for file in unknown.files {
                files.entry(file.path.clone()).or_insert(file);
            }
            memory.files = files.into_values().collect();
        }
        Ok(Some(memory))
    }

    /// Reads what was written down. Nothing, if it is not exactly what we wrote.
    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        let Some(mut file) = if_there(File::open(path))? else { return Ok(None) };
        let mut text = Vec::new();
        file.read_to_end(&mut text)?;
        // Of the same file. By its path it could be the time of the next one.
        let about = file.metadata()?;
        let files = files(&text);
        Ok(files.map(|files| Self { files, at: (about.mtime(), about.mtime_nsec() as u32) }))
    }

    /// Writes it down again, if it says something else now or could not vouch for all of it. Says whether it did.
    pub fn renew(&self, path: &Path, files: &[Written]) -> io::Result<bool> {
        let is_good = files == self.files && files.iter().all(|it| self.vouches(it, &it.stat));
        if !is_good {
            Self::write(path, files)?;
        }
        Ok(!is_good)
    }

    /// Writes it down, all or nothing.
    pub fn write(path: &Path, files: &[Written]) -> io::Result<()> {
        let mut text = START.to_vec();
        for file in files {
            file.append_to(&mut text);
        }
        text.extend_from_slice(blake3::hash(&text).as_bytes());
        // Always with the same name, because nobody takes away what somebody leaves in a copy when they are killed.
        let unfinished = path.with_extension("new");
        let mut file = File::options().write(true).create(true).truncate(true).mode(0o600).open(&unfinished)?;
        file.write_all(&text)?;
        fs::rename(unfinished, path)
    }

    /// When it was written down. Without a memory, that was long ago.
    pub fn written(&self) -> SystemTime {
        UNIX_EPOCH + Duration::new(self.at.0.max(0) as u64, self.at.1)
    }

    pub fn find(&self, path: &[u8]) -> Option<&Written> {
        self.files.binary_search_by(|it| it.path[..].cmp(path)).ok().map(|at| &self.files[at])
    }

    /// Whether there is something with this path, or below it.
    pub fn has(&self, path: &[u8]) -> bool {
        let below = [path, b"/"].concat();
        let next = self.files.partition_point(|it| it.path < below);
        self.find(path).is_some() || self.files.get(next).is_some_and(|it| it.path.starts_with(&below))
    }

    /// Whether a file is still as we left it or read it. If it changed in the instant when that was written down,
    /// nobody can say.
    pub fn vouches(&self, file: &Written, now: &Stat) -> bool {
        file.stat == *now && now.is_older_than(self.at)
    }
}

impl Written {
    fn append_to(&self, text: &mut Vec<u8>) {
        text.extend_from_slice(&(self.path.len() as u32).to_le_bytes());
        text.extend_from_slice(&self.path);
        let (kind, content): (_, &[u8]) = match &self.what {
            What::Content(name) => (b'c', &name.0),
            What::Link(name) => (b'l', &name.0),
            What::Converted(name) => (b'g', &name.0),
            What::Ignored(stat) => (b'i', &bytes(stat)),
            What::Empty => (b'e', &[]),
            What::Unknown => (b'u', &[]),
        };
        text.push(kind);
        text.extend_from_slice(content);
        text.extend_from_slice(&bytes(&self.stat));
    }
}

/// How long [`bytes`] are.
const STAT: usize = 44;

fn bytes(stat: &Stat) -> [u8; STAT] {
    let mut bytes = [0; STAT];
    bytes[..4].copy_from_slice(&stat.mode.to_le_bytes());
    bytes[4..12].copy_from_slice(&stat.size.to_le_bytes());
    bytes[12..20].copy_from_slice(&stat.inode.to_le_bytes());
    for (at, time) in [(20, stat.modified), (32, stat.changed)] {
        bytes[at..at + 8].copy_from_slice(&time.0.to_le_bytes());
        bytes[at + 8..at + 12].copy_from_slice(&time.1.to_le_bytes());
    }
    bytes
}

fn files(text: &[u8]) -> Option<Vec<Written>> {
    let (text, sum) = text.split_last_chunk::<{ blake3::OUT_LEN }>()?;
    let mut rest = text.strip_prefix(START).filter(|_| blake3::hash(text) == *sum)?;
    let mut files = Vec::new();
    while !rest.is_empty() {
        let length = u32::from_le_bytes(take(&mut rest)?) as usize;
        let (path, after) = rest.split_at_checked(length)?;
        rest = after;
        let what = match take::<1>(&mut rest)?[0] {
            b'c' => What::Content(Oid(take(&mut rest)?)),
            b'l' => What::Link(Oid(take(&mut rest)?)),
            b'g' => What::Converted(Oid(take(&mut rest)?)),
            b'i' => What::Ignored(stat(&mut rest)?),
            b'e' => What::Empty,
            b'u' => What::Unknown,
            _ => return None,
        };
        files.push(Written { path: path.into(), what, stat: stat(&mut rest)? });
    }
    Some(files)
}

fn stat(rest: &mut &[u8]) -> Option<Stat> {
    let mode = u32::from_le_bytes(take(rest)?);
    let (size, inode) = (u64::from_le_bytes(take(rest)?), u64::from_le_bytes(take(rest)?));
    let mut time = || Some((i64::from_le_bytes(take(rest)?), u32::from_le_bytes(take(rest)?)));
    Some(Stat { mode, size, inode, modified: time()?, changed: time()? })
}

fn take<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
    let (taken, after) = rest.split_first_chunk()?;
    *rest = after;
    Some(*taken)
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;
    use tempfile::TempDir;

    use super::*;
    use crate::content::Format;

    fn some_files() -> Vec<Written> {
        let stat = |it: u32| Stat {
            mode: 0o100_644 + it,
            size: u64::MAX - u64::from(it),
            inode: 1 << 40,
            modified: (-1, 999_999_999),
            changed: (i64::from(it), it),
        };
        let name = Format::Sha256.name_bytes(b"x");
        let of_files = [What::Content(name), What::Link(name), What::Converted(name), What::Ignored(stat(9))];
        let what = of_files.into_iter().chain([What::Empty, What::Unknown]);
        (0..).zip(what).map(|(at, what)| Written { path: format!("d/{at}").into(), what, stat: stat(at) }).collect()
    }

    #[test]
    fn it_remembers_everything_and_what_was_about_to_be_written() {
        let dir = TempDir::new().unwrap();
        let (path, pending) = (dir.path().join("memory"), dir.path().join("pending"));
        assert!(Memory::read_with(&path, &pending).unwrap().is_none());
        let files = some_files();
        Memory::write(&path, &files[..3]).unwrap();
        assert_eq!(Memory::read_with(&path, &pending).unwrap().unwrap().files, files[..3]);
        let mut unknown = files[2..].to_vec();
        unknown[0].what = What::Unknown;
        Memory::write(&pending, &unknown).unwrap();
        let memory = Memory::read_with(&path, &pending).unwrap().unwrap();
        assert_eq!(memory.files, files);
        assert_eq!((memory.find(b"d/3"), memory.find(b"d/9")), (Some(&files[3]), None));
    }

    #[test]
    fn a_memory_that_changed_in_any_way_is_none() {
        let dir = TempDir::new().unwrap();
        let (path, pending) = (dir.path().join("memory"), dir.path().join("pending"));
        Memory::write(&path, &some_files()).unwrap();
        let text = fs::read(&path).unwrap();
        for at in 0..text.len() {
            let mut broken = text.clone();
            broken[at] ^= 1;
            assert!(files(&broken).is_none(), "byte {at}");
            assert!(files(&text[..at]).is_none(), "{at} bytes");
        }
        assert_eq!(files(&text), Some(some_files()));
        fs::write(&pending, "half of it").unwrap();
        assert!(Memory::read_with(&path, &pending).unwrap().is_none());
    }

    #[test]
    fn a_damaged_memory_breaks_nothing() {
        let mut text = START.to_vec();
        some_files().iter().for_each(|it| it.append_to(&mut text));
        // As if somebody had written it on purpose, its sum is right.
        read_damaged(&[text], |bytes| _ = files(&[bytes, blake3::hash(bytes).as_bytes()].concat()));
    }

    #[test]
    fn it_vouches_only_for_what_cannot_have_changed_since() {
        let file = &some_files()[1];
        let memory = |at| Memory { files: Vec::new(), at };
        assert!(memory((2, 0)).vouches(file, &file.stat));
        assert!(!memory((1, 1)).vouches(file, &file.stat), "it changed in the same instant");
        assert!(!memory((2, 0)).vouches(file, &Stat { inode: 7, ..file.stat }));
    }

    #[test]
    fn it_is_written_again_only_if_that_helps() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("memory");
        let files = some_files();
        let is_written = |at, known: &[Written], now: &[Written]| {
            Memory { files: known.to_vec(), at }.renew(&path, now).unwrap();
            fs::remove_file(&path).is_ok()
        };
        assert!(!is_written((9, 0), &files, &files));
        assert!(is_written((9, 0), &files, &files[1..]));
        assert!(is_written((2, 0), &files, &files), "the last ones changed at that moment or later");
    }
}
