//! Paths as people ask for them, which may start in the folder of the program or in one that is open.

use core::ffi::{CStr, c_int};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::hash::hash;
use super::line::Event;
use super::log;
use super::system::{self, HERE, LONGEST, Status};

/// Room for a path.
type Name = [u8; LONGEST];

/// A path that somebody gives to a function of the system.
#[derive(Clone, Copy)]
pub struct Asked<'a> {
    /// The open folder where it starts, or `HERE`.
    folder: c_int,
    /// Without the zero at its end. It is empty if there is none: then there is nothing to say, because the system
    /// answers the same everywhere.
    path: &'a [u8],
}

impl<'a> Asked<'a> {
    pub fn new(folder: c_int, path: &'a CStr) -> Self {
        Self { folder, path: path.to_bytes() }
    }

    /// A path made of several pieces, unless it is too long. `name` keeps it.
    pub fn joined(pieces: &[&[u8]], name: &'a mut Name) -> Option<Self> {
        let mut size = 0;
        for piece in pieces {
            name.get_mut(size..)?.get_mut(..piece.len())?.copy_from_slice(piece);
            size += piece.len();
        }
        *name.get_mut(size)? = 0;
        Some(Self { folder: HERE, path: name.get(..size)? })
    }

    /// Something that is open.
    pub fn open(file: c_int) -> Self {
        Self { folder: file, path: b"." }
    }

    /// The folder where the program is.
    pub fn here() -> Self {
        Self::open(HERE)
    }

    /// What comes before its last part. It is only good to write it down, because no zero comes after it.
    pub fn parent(self) -> Self {
        let end = self.path.iter().rposition(|it| *it == b'/').unwrap_or(0);
        Self { path: self.path.get(..end).unwrap_or_default(), ..self }
    }

    pub fn is_absolute(self) -> bool {
        self.path.first() == Some(&b'/')
    }

    /// Whether there is anything there. It follows links.
    pub fn is_there(self) -> bool {
        const JUST_THERE: c_int = 0;
        // SAFETY: the path has a zero right after it, as `new`, `joined` and `open` got it.
        unsafe { system::faccessat(self.folder, self.path.as_ptr().cast(), JUST_THERE, 0) == 0 }
    }

    /// Whether it is a program, and this one may start it.
    pub fn can_be_run(self) -> bool {
        const TO_RUN: c_int = 1;
        // SAFETY: see `is_there`.
        let is_allowed = unsafe { system::faccessat(self.folder, self.path.as_ptr().cast(), TO_RUN, 0) == 0 };
        is_allowed && self.target().is_some_and(|it| it.is_file())
    }

    /// What there is, without following links.
    pub fn itself(self) -> Option<Status> {
        const DO_NOT_FOLLOW: c_int = 0x20;
        self.status(DO_NOT_FOLLOW)
    }

    /// What there is, where it leads.
    pub fn target(self) -> Option<Status> {
        self.status(0)
    }

    fn status(self, how: c_int) -> Option<Status> {
        let mut found = Status::new();
        // SAFETY: see `is_there`, and there is room for what the system writes.
        let result = unsafe { system::fstatat(self.folder, self.path.as_ptr().cast(), &mut found, how) };
        (result == 0).then_some(found)
    }

    /// Opens it, for whoever will close it.
    pub fn open_to_read(self) -> Option<c_int> {
        const NOT_FOR_CHILDREN: c_int = 0x100_0000;
        // SAFETY: see `is_there`.
        let file = unsafe { system::openat(self.folder, self.path.as_ptr().cast(), NOT_FOR_CHILDREN) };
        (file >= 0).then_some(file)
    }

    /// Writes down something about it, unless this process has done it already.
    pub fn note(self, event: Event, detail: u8, since: u32) {
        let seed = u64::from(event as u8) | u64::from(detail) << 8 | log::turns() << 16;
        if self.path.is_empty() {
        } else if self.is_absolute() {
            log::write_once(hash(seed, self.path), || self.write(event, detail, since));
        } else if self.folder == HERE {
            // Whoever does not move is always in the same folder, and we do not need to know in which one.
            let moves = u64::from(MOVES.load(Ordering::Acquire)) + 1;
            log::write_once(hash(seed ^ moves << 32, self.path), || self.write(event, detail, since));
        } else if let Some(folder) = path_of(self.folder, &mut [0; LONGEST]) {
            log::write_once(hash(hash(seed, folder), self.path), || self.write(event, detail, since));
        }
    }

    /// Writes down something about it, every time.
    pub fn write(self, event: Event, detail: u8, since: u32) {
        self.write_with(b"", None, event, detail, since);
    }

    /// Writes down something about it, with something else right before and another thing after a zero.
    pub fn write_with(self, before: &[u8], after: Option<&[u8]>, event: Event, detail: u8, since: u32) {
        if let Some(folder) = self.starts_in(&mut [0; LONGEST]) {
            let zero: &[u8] = if after.is_some() { b"\0" } else { b"" };
            let text = [before, folder, self.slash(), self.path, zero, after.unwrap_or_default()];
            log::write(event, detail, since, &text);
        }
    }

    /// Writes down something about it and another path, with a zero in between.
    pub fn write_both(self, other: Asked, event: Event, detail: u8, since: u32) {
        let (mut first, mut second) = ([0; LONGEST], [0; LONGEST]);
        if let (Some(folder), Some(others)) = (self.starts_in(&mut first), other.starts_in(&mut second)) {
            let text = [folder, self.slash(), self.path, b"\0", others, other.slash(), other.path];
            log::write(event, detail, since, &text);
        }
    }

    /// The folder where it starts. It is empty if the path says it all, and there is none if there is no path.
    fn starts_in(self, name: &mut Name) -> Option<&[u8]> {
        if self.path.is_empty() {
            return None;
        }
        if self.is_absolute() {
            return Some(b"");
        }
        let folder = if self.folder == HERE { here(name) } else { path_of(self.folder, name) };
        if folder.is_none() {
            log::lose("looks inside a folder that is not there any more");
        }
        folder
    }

    /// What goes between the folder and the path.
    fn slash(self) -> &'static [u8] {
        if self.is_absolute() { b"" } else { b"/" }
    }
}

/// The path of something that is open, if it has one.
fn path_of(file: c_int, name: &mut Name) -> Option<&[u8]> {
    const PATH: c_int = 50;
    // SAFETY: it writes a text of C that is never longer than this.
    (unsafe { system::fcntl(file, PATH, name.as_mut_ptr()) } == 0).then(|| until_zero(name))
}

fn until_zero(name: &Name) -> &[u8] {
    CStr::from_bytes_until_nul(name).map_or(b"", CStr::to_bytes)
}

/// How many times the program has moved to another folder.
static MOVES: AtomicU32 = AtomicU32::new(0);

/// The folder where the program is, since asking the system for it is slow. Nobody waits here: whoever finds that
/// another one is writing it asks the system.
static FOLDER: [AtomicU64; LONGEST / 8] = [const { AtomicU64::new(0) }; LONGEST / 8];
/// For how many moves `FOLDER` is right, plus `KNOWN`. Or one of the other two.
static STATE: AtomicU32 = AtomicU32::new(NOBODY_ASKED);
const NOBODY_ASKED: u32 = 0;
const BEING_WRITTEN: u32 = 1;
const KNOWN: u32 = 2;

/// Says that the program is in another folder now.
pub fn has_moved() {
    MOVES.fetch_add(1, Ordering::AcqRel);
}

/// The folder where the program is, if it still exists.
fn here(name: &mut Name) -> Option<&[u8]> {
    // Somebody may have moved the folder too, with the program inside.
    let moves = MOVES.load(Ordering::Acquire).wrapping_add(log::turns() as u32);
    let state = STATE.load(Ordering::Acquire);
    if state == moves.wrapping_add(KNOWN) {
        for (known, word) in FOLDER.iter().zip(name.as_chunks_mut().0) {
            *word = known.load(Ordering::Relaxed).to_ne_bytes();
        }
        core::sync::atomic::fence(Ordering::Acquire);
        if STATE.load(Ordering::Relaxed) == state {
            return Some(until_zero(name));
        }
    }
    // SAFETY: it writes a text of C, and never past the size.
    if unsafe { system::getcwd(name.as_mut_ptr().cast(), LONGEST) }.is_null() {
        return None;
    }
    let is_ours = |state| state != BEING_WRITTEN;
    if is_ours(state) && STATE.compare_exchange(state, BEING_WRITTEN, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
        core::sync::atomic::fence(Ordering::Release);
        for (known, word) in FOLDER.iter().zip(name.as_chunks().0) {
            known.store(u64::from_ne_bytes(*word), Ordering::Relaxed);
        }
        STATE.store(moves.wrapping_add(KNOWN), Ordering::Release);
    }
    Some(until_zero(name))
}
