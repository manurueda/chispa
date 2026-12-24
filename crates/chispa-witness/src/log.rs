//! The file where the programs write. `library/shared/line.rs` says how it is.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::iter;
use std::mem::offset_of;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use crate::Blind;
use crate::line::{EVENTS, Event, Head, Line, MAGIC, SIZE, STEP, detail};

/// The number of the first process, and of whoever starts it.
pub(crate) const FIRST: u32 = 0;
const NOBODY: u32 = u32::MAX;

/// A line of the log.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Entry<'a> {
    pub process: u32,
    pub event: Event,
    pub detail: u8,
    /// Where the line is. It was written after what it says.
    pub at: u32,
    /// Where the log ended before what it says. The lines before that say what had already happened.
    pub since: u32,
    pub text: &'a [u8],
}

/// A log, after the programs are over.
#[derive(Debug)]
pub(crate) struct Log {
    all: Vec<u8>,
    /// Where the next line would go. If something did not fit, it is after the end of `all`.
    end: usize,
}

/// Prepares a log for a program, and writes that it starts.
pub(crate) fn create(path: &Path, program: &Path, is_seen: bool) -> io::Result<()> {
    let detail = if is_seen { 0 } else { detail::UNSEEN };
    let first =
        line(NOBODY, Event::Starts, detail, 0, &[&FIRST.to_ne_bytes(), program.as_os_str().as_bytes()].concat());
    let end = size_of::<Head>() + first.len();
    let mut all = [MAGIC, end as u64, u64::from(FIRST) + 1].map(u64::to_ne_bytes).concat();
    all.resize(size_of::<Head>(), 0);
    all.extend(first);
    // It may be a link, and nobody has to write where it leads.
    let _ = fs::remove_file(path);
    let mut file = File::create_new(path)?;
    file.write_all(&all)?;
    // The rest is a hole, which takes no room.
    file.set_len(SIZE as u64)
}

/// A line as the library writes it.
fn line(process: u32, event: Event, detail: u8, since: u32, text: &[u8]) -> Vec<u8> {
    let mut line = Vec::new();
    for number in [text.len() as u32 + 1, process, since] {
        line.extend(number.to_ne_bytes());
    }
    line.extend([event as u8, detail, 0, 0]);
    line.extend(text);
    line.resize(line.len().next_multiple_of(STEP), 0);
    line
}

/// Nobody should ever see this.
pub(crate) const DAMAGED: &str = "left a log that nobody understands";

/// Reads a log. Not everything has to be there: see [`Log::entries`].
pub(crate) fn read(path: &Path) -> Result<Log, Blind> {
    let unreadable = |error| Blind::unseen(format!("left a log that cannot be read: {error}"));
    let mut file = File::open(path).map_err(unreadable)?;
    let mut head = [0; size_of::<Head>()];
    file.read_exact(&mut head).map_err(unreadable)?;
    let number = |at: usize| u64::from_ne_bytes(*head[at..].first_chunk().expect("the head has numbers of 8 bytes"));
    let end = usize::try_from(number(offset_of!(Head, end))).unwrap_or(usize::MAX);
    if number(offset_of!(Head, magic)) != MAGIC || end < size_of::<Head>() {
        return Err(Blind::unseen(DAMAGED));
    }
    let mut log = head.to_vec();
    let size = end.min(SIZE) - log.len();
    // Memory for what there is, and not for what the head says.
    if file.take(size as u64).read_to_end(&mut log).map_err(unreadable)? < size {
        return Err(unreadable(ErrorKind::UnexpectedEof.into()));
    }
    Ok(Log { all: log, end })
}

impl Log {
    /// All the lines, in order. If some are missing, the last thing that comes says why.
    pub fn entries(&self) -> impl Iterator<Item = Result<Entry<'_>, Blind>> {
        let mut at = size_of::<Head>();
        iter::from_fn(move || {
            if at >= self.end {
                return None;
            }
            let entry = self.entry(at);
            at = match &entry {
                Ok(it) => at + (size_of::<Line>() + it.text.len()).next_multiple_of(STEP),
                Err(_) => self.end,
            };
            Some(entry)
        })
    }

    fn entry(&self, at: usize) -> Result<Entry<'_>, Blind> {
        if self.end > SIZE && self.size_at(at).is_none_or(|it| it == 0) {
            return Err(Blind::unseen("looks at more things than we can write down"));
        }
        let damaged = || Blind::unseen(DAMAGED);
        let line = self.all.get(at..at + size_of::<Line>()).ok_or_else(damaged)?;
        let number = |at: usize| u32::from_ne_bytes([line[at], line[at + 1], line[at + 2], line[at + 3]]);
        let size = match number(offset_of!(Line, size)) {
            // Somebody was killed there. We do not know how long the line was going to be, nor what comes after.
            0 => return Err(Blind::unseen("was stopped while it was writing what it had just done")),
            size => size as usize - 1,
        };
        let text = at + size_of::<Line>();
        Ok(Entry {
            process: number(offset_of!(Line, process)),
            event: *EVENTS.get(usize::from(line[offset_of!(Line, event)])).ok_or_else(damaged)?,
            detail: line[offset_of!(Line, detail)],
            at: at as u32,
            since: number(offset_of!(Line, since)),
            text: self.all.get(text..text + size).ok_or_else(damaged)?,
        })
    }

    fn size_at(&self, line: usize) -> Option<u32> {
        let size = self.all.get(line + offset_of!(Line, size)..)?.first_chunk()?;
        Some(u32::from_ne_bytes(*size))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    impl Log {
        /// One where the first program is already there.
        pub(crate) fn started() -> Self {
            let mut log = Self { all: vec![0; size_of::<Head>()], end: size_of::<Head>() };
            log.add_with(NOBODY, Event::Starts, 0, 0, &[&FIRST.to_ne_bytes()[..], b"/program"].concat());
            log.arrives(FIRST, "/program");
            log
        }

        /// Adds a line, as a process would do, and says where the next one goes.
        pub(crate) fn add_with(&mut self, process: u32, event: Event, detail: u8, since: u32, text: &[u8]) -> u32 {
            self.all.extend(line(process, event, detail, since, text));
            self.end = self.all.len();
            self.end as u32
        }

        /// The same, for something that happened after all the others.
        pub(crate) fn add(&mut self, process: u32, event: Event, text: impl AsRef<[u8]>) -> u32 {
            self.add_with(process, event, 0, self.end as u32, text.as_ref())
        }

        /// The file where the programs would have written this.
        pub(crate) fn written(&self) -> Vec<u8> {
            let head = [MAGIC, self.end as u64, 1, 0].map(u64::to_ne_bytes);
            [head.as_flattened(), &self.all[size_of::<Head>()..]].concat()
        }

        /// A process says that it is there. Nobody has that pid.
        pub(crate) fn arrives(&mut self, process: u32, program: &str) {
            let who = [&(-1_i32).to_ne_bytes()[..], &0_u64.to_ne_bytes(), program.as_bytes()].concat();
            self.add(process, Event::Arrives, who);
        }
    }

    /// Writes a log in a file, changes it, and reads it.
    fn read_after(change: impl FnOnce(&mut Vec<u8>)) -> Result<Log, Blind> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("log");
        create(&path, Path::new("/program"), true).unwrap();
        let mut log = fs::read(&path).unwrap();
        assert_eq!(log.len(), SIZE);
        log.truncate(size_of::<Head>() + 100);
        change(&mut log);
        fs::write(&path, log).unwrap();
        read(&path)
    }

    fn why(result: Result<Vec<Entry>, Blind>) -> String {
        let blind = result.unwrap_err();
        assert!(!blind.is_restless);
        blind.why
    }

    #[test]
    fn a_new_log_says_that_the_program_starts() {
        let log = read_after(|_| {}).unwrap();
        let entries: Vec<_> = log.entries().map(Result::unwrap).collect();
        let [Entry { process: NOBODY, event: Event::Starts, detail: 0, at, since: 0, text }] = entries[..] else {
            panic!("{entries:?}");
        };
        assert_eq!((at as usize, text), (size_of::<Head>(), &b"\0\0\0\0/program"[..]));
    }

    #[test]
    fn a_link_in_its_place_goes_away() {
        let folder = tempfile::tempdir().unwrap();
        let (theirs, path) = (folder.path().join("theirs"), folder.path().join("log"));
        fs::write(&theirs, "not ours").unwrap();
        symlink(&theirs, &path).unwrap();
        create(&path, Path::new("/program"), true).unwrap();
        assert_eq!(fs::read_to_string(theirs).unwrap(), "not ours");
        assert!(read(&path).is_ok());
    }

    #[test]
    fn a_log_of_another_version_is_not_read() {
        assert_eq!(read_after(|log| log[7] += 1).unwrap_err().why, DAMAGED);
        assert_eq!(read_after(|log| log[8..16].fill(0)).unwrap_err().why, DAMAGED);
        assert!(read_after(Vec::clear).unwrap_err().why.starts_with("left a log that cannot be read: "));
        // The end is after what there is.
        let is_shorter = read_after(|log| {
            let end = log.len() as u64 + 1;
            log[8..16].copy_from_slice(&end.to_ne_bytes());
        });
        assert!(is_shorter.unwrap_err().why.starts_with("left a log that cannot be read: "));
    }

    #[test]
    fn a_line_without_an_end_is_the_last_one() {
        let mut log = Log::started();
        let at = log.end;
        log.add(0, Event::Reads, "/a");
        log.add(0, Event::Reads, "/b");
        assert_eq!(log.entries().count(), 4);
        log.all[at..at + 4].fill(0);
        let mut entries = log.entries().skip(2);
        assert_eq!(why(entries.by_ref().collect()), "was stopped while it was writing what it had just done");
        assert!(entries.next().is_none());
    }

    #[test]
    fn a_line_that_is_longer_than_the_log_is_damaged() {
        let mut log = Log::started();
        let at = log.end;
        log.add(0, Event::Reads, "/a");
        log.all[at..at + 4].copy_from_slice(&1000_u32.to_ne_bytes());
        assert_eq!(why(log.entries().collect()), DAMAGED);
        log.all[at..at + 4].copy_from_slice(&1_u32.to_ne_bytes());
        log.all[at + 12] = u8::MAX;
        assert_eq!(why(log.entries().collect()), DAMAGED);
    }

    #[test]
    fn a_log_that_is_full_says_so_after_all_that_it_has() {
        let mut log = Log::started();
        log.end = SIZE + 1;
        let entries: Vec<_> = log.entries().collect();
        assert_eq!(entries.len(), 3);
        assert_eq!(why(entries.into_iter().collect()), "looks at more things than we can write down");
        log.all.resize(log.all.len() + 100, 0);
        assert_eq!(why(log.entries().collect()), "looks at more things than we can write down");
    }
}
