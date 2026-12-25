//! Git's index: what a commit would contain, and what Git saw of each file when it read it.

use std::fs::File;
use std::io::{self, Read};
use std::ops::Range;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fs::FileType;

use crate::Error;
use crate::content::{Format, Oid};
use crate::stat::{Stat, Time};

pub(crate) const LINK: u32 = 0o120_000;
pub(crate) const SUBMODULE: u32 = 0o160_000;

/// An entry never takes less than this in the file: ten numbers, the name of the content and some flags.
const SMALLEST: usize = 62;

/// No system has longer paths. Since version 4, a few bytes can say a path as long as the one before.
const LONGEST: usize = 4096;

/// Git's index.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Index {
    /// Sorted by path, each path once.
    pub entries: Vec<Entry>,
    /// When it was written.
    written: Time,
}

/// A file in the index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Entry {
    pub path: Vec<u8>,
    pub mode: u32,
    pub oid: Oid,
    seen: Seen,
    /// Git was told that it does not have to be on disk, as in a sparse worktree.
    pub optional: bool,
    /// Git was told that nobody changes it, with `--assume-unchanged`.
    pub assumed: bool,
    /// Somebody said that it will be added, with `git add -N`. A commit does not contain it.
    pub intended: bool,
    /// A merge left more than one version of it.
    pub in_conflict: bool,
}

/// What Git saw of a file, with the 32 bits that the index keeps of each number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Seen {
    changed: [u32; 2],
    modified: [u32; 2],
    inode: u32,
    size: u32,
}

impl Index {
    /// Reads an index that Git wrote in the usual way. The others are nothing here, and Git has to
    /// be asked. Without a file, the index is empty.
    pub fn read(path: &Path, format: Format) -> Result<Option<Self>, Error> {
        let read = || {
            let mut file = File::open(path)?;
            let about = file.metadata()?;
            let mut bytes = Vec::with_capacity(about.len() as usize);
            file.read_to_end(&mut bytes)?;
            io::Result::Ok((bytes, (about.mtime(), about.mtime_nsec() as u32)))
        };
        match read() {
            Ok((bytes, written)) => Ok(entries(&bytes, format).map(|entries| Self { entries, written })),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Some(Self::default())),
            Err(error) => Err(Error::io(path)(error)),
        }
    }

    /// Reads what `git ls-files -z --stage --debug` says. Nothing in it is trusted without reading
    /// the file again.
    pub fn from_git(listing: &[u8]) -> Option<Self> {
        let mut entries = Vec::new();
        let mut rest = listing;
        while !rest.is_empty() {
            let end = rest.iter().position(|it| *it == 0)?;
            let (file, after) = (&rest[..end], &rest[end + 1..]);
            // Five lines about it, and then the next one.
            let end = after.iter().enumerate().filter(|(_, it)| **it == b'\n').nth(4)?.0;
            push(&mut entries, listed(file, std::str::from_utf8(&after[..end]).ok()?)?);
            rest = &after[end + 1..];
        }
        Some(Self { entries, written: Time::default() })
    }

    /// One that only knows which paths there are, sorted.
    pub fn of<'a>(paths: impl Iterator<Item = &'a [u8]>) -> Self {
        let entry = |path: &[u8]| Entry { path: path.into(), ..Entry::default() };
        Self { entries: paths.map(entry).collect(), written: Time::default() }
    }

    /// Reads what `git ls-tree -r -z` says of a commit.
    pub fn from_commit(listing: &[u8]) -> Option<Self> {
        let files = listing.split(|it| *it == 0).filter(|it| !it.is_empty());
        let entries = files.map(|file| {
            let (columns, path) = columns(file)?;
            let [mode, _kind, oid] = columns[..] else { return None };
            Entry::new(path, mode, oid)
        });
        Some(Self { entries: entries.collect::<Option<_>>()?, written: Time::default() })
    }

    /// Whether the file is still the one that Git read, so that nobody has to read it again.
    pub fn vouches(&self, entry: &Entry, stat: &Stat) -> bool {
        let cut = |time: Time| [time.0 as u32, time.1];
        let now = Seen {
            changed: cut(stat.changed),
            modified: cut(stat.modified),
            inode: stat.inode as u32,
            size: stat.size as u32,
        };
        let is_link = stat.kind() == FileType::Symlink;
        // Git writes a size of zero when a file changed while it was looking.
        let is_known = now == entry.seen && now.size != 0 && stat.size <= u64::from(u32::MAX);
        // What changed at the very moment when the index was written could have changed again.
        let is_settled = stat.is_older_than(self.written);
        is_known && is_settled && is_link == (entry.mode == LINK) && !entry.intended && !entry.in_conflict
    }

    /// Where a path is, among some of the entries.
    pub fn find(&self, among: &Range<usize>, path: &[u8]) -> Option<usize> {
        let found = self.entries[among.clone()].binary_search_by(|it| it.path[..].cmp(path));
        found.ok().map(|it| among.start + it)
    }

    /// The entries whose paths start with this, among some.
    pub fn under(&self, among: &Range<usize>, prefix: &[u8]) -> Range<usize> {
        let among_them = &self.entries[among.clone()];
        let start = among_them.partition_point(|it| it.path[..] < *prefix);
        let count = among_them[start..].partition_point(|it| it.path.starts_with(prefix));
        among.start + start..among.start + start + count
    }
}

/// Whether a path stays below the top and out of what belongs to Git. Git writes no others on disk, but it lists those
/// of a commit that somebody has made like that.
fn is_inside(path: &[u8]) -> bool {
    let is_name = |it: &[u8]| !matches!(it, b"" | b"." | b"..") && !it.eq_ignore_ascii_case(b".git");
    path.split(|it| *it == b'/').all(is_name)
}

/// Adds an entry. The versions of a file in conflict come together, and count as one.
fn push(entries: &mut Vec<Entry>, entry: Entry) {
    if entries.last().is_none_or(|last| last.path != entry.path) {
        entries.push(entry);
    }
}

/// Reads Git's file, if it has nothing that we do not know.
/// <https://git-scm.com/docs/index-format>
fn entries(bytes: &[u8], format: Format) -> Option<Vec<Entry>> {
    let (content, sum) = bytes.split_at_checked(bytes.len().checked_sub(format.len())?)?;
    // Git can be told to leave zeros there.
    if sum.iter().any(|it| *it != 0) && format.sum(content) != Oid::from_bytes(sum) {
        return None;
    }
    let mut reader = Reader(content);
    if reader.take(4)? != b"DIRC" {
        return None;
    }
    let version = reader.number()?;
    let count = reader.number()?;
    if !(2..=4).contains(&version) {
        return None;
    }
    // Whoever believes the number takes as much memory as it says. There are no more entries than fit in the file.
    let mut entries = Vec::with_capacity((count as usize).min(content.len() / SMALLEST));
    let mut path = Vec::new();
    for _ in 0..count {
        let before = reader.0.len();
        let mut entry = reader.entry(format)?;
        // Since version 4, a path says only how it differs from the one before.
        let kept = if version == 4 { path.len().checked_sub(reader.variable_number()?)? } else { 0 };
        path.truncate(kept);
        path.extend_from_slice(reader.until_zero()?);
        if version < 4 {
            // At least one zero, and as many as it takes to reach a multiple of eight.
            let read = before - reader.0.len();
            reader.take(read.next_multiple_of(8) - read)?;
        }
        if !is_inside(&path) || path.len() > LONGEST {
            return None;
        }
        entry.path.clone_from(&path);
        push(&mut entries, entry);
    }
    while !reader.0.is_empty() {
        let name = reader.take(4)?;
        let length = reader.number()?;
        reader.take(length as usize)?;
        // Without the extensions that start with a small letter, the entries are not all that there is.
        if !name[0].is_ascii_uppercase() {
            return None;
        }
    }
    Some(entries)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self) -> Option<u32> {
        self.take(4).map(|it| u32::from_be_bytes([it[0], it[1], it[2], it[3]]))
    }

    fn short_number(&mut self) -> Option<u16> {
        self.take(2).map(|it| u16::from_be_bytes([it[0], it[1]]))
    }

    /// Seven bits in each byte, and one more is added for each byte that follows.
    fn variable_number(&mut self) -> Option<usize> {
        let mut byte = self.take(1)?[0];
        let mut number = usize::from(byte & 127);
        while byte & 128 != 0 {
            byte = self.take(1)?[0];
            number = number.checked_add(1)?.checked_mul(128)? | usize::from(byte & 127);
        }
        Some(number)
    }

    fn until_zero(&mut self) -> Option<&'a [u8]> {
        let end = self.0.iter().position(|it| *it == 0)?;
        let text = self.take(end)?;
        self.take(1)?;
        Some(text)
    }

    /// Everything but the path.
    fn entry(&mut self, format: Format) -> Option<Entry> {
        let mut numbers = [0; 10];
        for number in &mut numbers {
            *number = self.number()?;
        }
        let [changed, changed_nanos, modified, modified_nanos, _device, inode, mode, _user, _group, size] = numbers;
        let oid = Oid::from_bytes(self.take(format.len())?);
        let flags = self.short_number()?;
        let more = if flags & 1 << 14 != 0 { self.short_number()? } else { 0 };
        let seen = Seen { changed: [changed, changed_nanos], modified: [modified, modified_nanos], inode, size };
        Some(Entry {
            path: Vec::new(),
            mode,
            oid,
            seen,
            optional: more & 1 << 14 != 0,
            assumed: flags & 1 << 15 != 0,
            intended: more & 1 << 13 != 0,
            in_conflict: flags & 3 << 12 != 0,
        })
    }
}

/// Reads what `git ls-files` says of one file.
fn listed(file: &[u8], about: &str) -> Option<Entry> {
    let (columns, path) = columns(file)?;
    let [mode, oid, stage] = columns[..] else { return None };
    let value = |name: &str| about.split_whitespace().skip_while(|it| *it != name).nth(1);
    let number = |name| value(name)?.parse::<u32>().ok();
    let time = |name| {
        let (seconds, nanos) = value(name)?.split_once(':')?;
        Some([seconds.parse().ok()?, nanos.parse().ok()?])
    };
    let flags = u32::from_str_radix(value("flags:")?, 16).ok()?;
    let mut entry = Entry::new(path, mode, oid)?;
    entry.seen =
        Seen { changed: time("ctime:")?, modified: time("mtime:")?, inode: number("ino:")?, size: number("size:")? };
    entry.optional = flags & 1 << 30 != 0;
    entry.assumed = flags & 1 << 15 != 0;
    entry.intended = flags & 1 << 29 != 0;
    entry.in_conflict = stage != "0";
    Some(entry)
}

/// Splits what Git lists of a file: some columns, a tab and the path.
fn columns(file: &[u8]) -> Option<(Vec<&str>, &[u8])> {
    let (columns, path) = file.split_at_checked(file.iter().position(|it| *it == b'\t')?)?;
    Some((std::str::from_utf8(columns).ok()?.split(' ').collect(), &path[1..]))
}

impl Entry {
    /// One that Git printed. We do not know what it saw on disk.
    fn new(path: &[u8], mode: &str, oid: &str) -> Option<Self> {
        is_inside(path).then_some(())?;
        Some(Self {
            path: path.into(),
            mode: u32::from_str_radix(mode, 8).ok()?,
            oid: Oid::from_hex(oid.as_bytes())?,
            ..Self::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;
    use crate::tests::Repo;

    fn both(repo: &Repo, format: Format) -> (Index, Index) {
        let path = repo.dir.join(".git/index");
        let ours = Index::read(&path, format).unwrap().unwrap();
        let listing = repo.asked([]).ask(&repo.dir, ["ls-files", "-z", "--stage", "--debug"]).unwrap();
        (ours, Index::from_git(&listing).unwrap())
    }

    fn assert_same(repo: &Repo, format: Format, version: u32) {
        let bytes = fs::read(repo.dir.join(".git/index")).unwrap();
        assert_eq!(bytes[4..8], version.to_be_bytes());
        let (ours, git) = both(repo, format);
        assert!(!ours.entries.is_empty());
        assert_eq!(ours.entries, git.entries);
    }

    fn some_files(repo: &Repo) {
        for path in ["a", "a-b", "a.b", "a.d/b", "a.d/b.c/d", "crates/one/src/lib.rs", "crates/one/src/main.rs"] {
            repo.write(path, path);
        }
        repo.write(&format!("{}file", "long/".repeat(30)), "");
    }

    #[test]
    fn every_version_says_what_git_says() {
        for (name, format) in [("sha1", Format::Sha1), ("sha256", Format::Sha256)] {
            let repo = Repo::with_format(name);
            some_files(&repo);
            repo.commit();
            assert_same(&repo, format, 2);
            repo.write("later", "not yet");
            repo.git(["add", "-N", "later"]);
            repo.git(["update-index", "--skip-worktree", "a"]);
            repo.git(["update-index", "--assume-unchanged", "a.b"]);
            assert_same(&repo, format, 3);
            repo.git(["update-index", "--index-version", "4"]);
            assert_same(&repo, format, 4);
        }
    }

    #[test]
    fn a_conflict_is_one_entry() {
        let repo = Repo::new();
        repo.write("file", "one");
        repo.commit();
        repo.git(["checkout", "-q", "-b", "other"]);
        repo.write("file", "two");
        repo.commit();
        repo.git(["checkout", "-q", "main"]);
        repo.write("file", "three");
        repo.commit();
        assert!(repo.try_git(["merge", "-q", "other"]).is_err());
        let (ours, git) = both(&repo, Format::Sha1);
        assert_eq!(ours.entries, git.entries);
        assert!(ours.entries.len() == 1 && ours.entries[0].in_conflict);
    }

    #[test]
    fn what_we_cannot_read_is_left_to_git() {
        let repo = Repo::new();
        some_files(&repo);
        repo.commit();
        let path = repo.dir.join(".git/index");
        let good = fs::read(&path).unwrap();
        let read = |bytes: &[u8]| {
            let other = repo.beside("index");
            fs::write(&other, bytes).unwrap();
            Index::read(&other, Format::Sha1).unwrap()
        };
        assert!(read(&good).is_some());
        for at in [0, 7, 11, 40, good.len() / 2, good.len() - 1] {
            let mut bad = good.clone();
            bad[at] ^= 1;
            assert!(read(&bad).is_none(), "a flipped bit in byte {at} goes unnoticed");
        }
        assert!(read(&good[..good.len() / 2]).is_none() && read(b"").is_none());

        repo.git(["update-index", "--split-index"]);
        assert!(Index::read(&path, Format::Sha1).unwrap().is_none());
        assert!(!both_from_git(&repo).entries.is_empty());
    }

    fn both_from_git(repo: &Repo) -> Index {
        let listing = repo.asked([]).ask(&repo.dir, ["ls-files", "-z", "--stage", "--debug"]).unwrap();
        Index::from_git(&listing).unwrap()
    }

    #[test]
    fn no_path_leads_outside() {
        for (path, is_fine) in [
            ("a/..b/.gitignore", true),
            ("a/.git.d/c", true),
            ("../a", false),
            ("a/../../b", false),
            ("a/./b", false),
            ("/a", false),
            ("a//b", false),
            ("a/", false),
            ("", false),
            (".git/config", false),
            ("a/.GIT", false),
        ] {
            let listing = format!("100644 blob {}\t{path}\0", "0".repeat(40));
            assert_eq!(Index::from_commit(listing.as_bytes()).is_some(), is_fine, "{path}");
        }
    }

    #[test]
    fn an_index_without_a_sum_is_fine_and_no_index_is_empty() {
        let repo = Repo::new();
        some_files(&repo);
        repo.git(["-c", "index.skipHash=true", "add", "-A"]);
        // Older versions of Git do not know how to leave it out.
        let mut bytes = fs::read(repo.dir.join(".git/index")).unwrap();
        bytes.last_chunk_mut::<20>().unwrap().fill(0);
        fs::write(repo.dir.join(".git/index"), bytes).unwrap();
        assert_same(&repo, Format::Sha1, 2);
        let nowhere = PathBuf::from("/nowhere/index");
        assert_eq!(Index::read(&nowhere, Format::Sha1).unwrap(), Some(Index::default()));
    }

    #[test]
    fn it_finds_files_and_directories() {
        let repo = Repo::new();
        some_files(&repo);
        repo.commit();
        let (index, _) = both(&repo, Format::Sha1);
        let all = 0..index.entries.len();
        let under = |prefix: &[u8]| -> Vec<_> {
            let found = index.under(&all, prefix);
            index.entries[found].iter().map(|it| String::from_utf8_lossy(&it.path).into_owned()).collect()
        };
        assert_eq!(under(b"a.d/"), ["a.d/b", "a.d/b.c/d"]);
        assert_eq!(under(b"a/"), [""; 0]);
        assert_eq!(index.find(&all, b"a.b").map(|it| &index.entries[it].path[..]), Some(&b"a.b"[..]));
        assert_eq!(index.find(&all, b"a.d"), None);
    }

    #[test]
    fn it_vouches_only_for_files_that_cannot_have_changed() {
        let repo = Repo::new();
        repo.write("file", "same size");
        repo.write("empty", "");
        repo.commit();
        let (mut index, _) = both(&repo, Format::Sha1);
        let stat = |path: &str| {
            let cwd = rustix::fs::CWD;
            Stat::from(rustix::fs::statat(cwd, repo.dir.join(path), rustix::fs::AtFlags::SYMLINK_NOFOLLOW).unwrap())
        };
        let (empty, file) = (index.entries[0].clone(), index.entries[1].clone());
        assert!(index.vouches(&file, &stat("file")));
        // Git writes a size of zero for a file that changed while it was looking.
        assert!(!index.vouches(&empty, &stat("empty")));
        for change in [
            |it: &mut Stat| it.size += 1,
            |it: &mut Stat| it.size += 1 << 32,
            |it: &mut Stat| it.inode += 1,
            |it: &mut Stat| it.modified.1 ^= 1,
            |it: &mut Stat| it.changed.1 ^= 1,
            |it: &mut Stat| it.mode = LINK | 0o755,
        ] {
            let mut other = stat("file");
            change(&mut other);
            assert!(!index.vouches(&file, &other));
        }
        for change in [|it: &mut Entry| it.intended = true, |it: &mut Entry| it.in_conflict = true] {
            let mut other = file.clone();
            change(&mut other);
            assert!(!index.vouches(&other, &stat("file")));
        }
        // Written in the same instant as the file: it may have changed again after Git read it.
        index.written = stat("file").changed;
        assert!(!index.vouches(&file, &stat("file")));
    }
}
