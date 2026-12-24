//! Writes in the log, from any thread and without waiting for anybody.

use core::ffi::{CStr, c_int, c_void};
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, Ordering};

use super::hash::mix;
use super::line::{Event, Head, Line, MAGIC, SIZE, STEP};
use super::system;

/// The log in memory, or null.
static LOG: AtomicPtr<Head> = AtomicPtr::new(ptr::null_mut());
/// The number of this process.
static PROCESS: AtomicU32 = AtomicU32::new(0);

/// How many lines this process remembers.
const REMEMBERED: usize = 8192;
/// The last lines that it wrote, each as a number, so that it does not write them again. If two threads forget what
/// the other one remembered, a line is written twice, which changes nothing.
static WRITTEN: [AtomicU64; REMEMBERED] = [const { AtomicU64::new(0) }; REMEMBERED];

/// Takes a log into the memory of this process, which has this number in it. It leaves no file open.
pub fn open(path: &CStr, process: u32) -> bool {
    const TO_WRITE_AND_NOT_FOR_CHILDREN: c_int = 0x2 | 0x100_0000;
    const READ_AND_WRITE: c_int = 0x1 | 0x2;
    const SHARED: c_int = 0x1;
    // SAFETY: the path is a text of C. The memory is new, so nobody else has it, and stays until the end.
    let log = unsafe {
        let file = system::openat(system::HERE, path.as_ptr(), TO_WRITE_AND_NOT_FOR_CHILDREN);
        if file < 0 {
            return false;
        }
        let log = system::mmap(ptr::null_mut(), SIZE, READ_AND_WRITE, SHARED, file, 0);
        system::close(file);
        if log as isize == -1 || log.cast::<Head>().read_volatile().magic != MAGIC {
            return false;
        }
        log.cast()
    };
    PROCESS.store(process, Ordering::Relaxed);
    LOG.store(log, Ordering::Release);
    true
}

fn head() -> Option<&'static Head> {
    // SAFETY: it is null or a log, which nobody takes out of memory.
    unsafe { LOG.load(Ordering::Acquire).as_ref() }
}

/// Where the log ends now. What is written there already has happened before whatever comes next.
pub fn end() -> u32 {
    head().map_or(0, |head| head.end.load(Ordering::Acquire).min(SIZE as u64) as u32)
}

/// A number for another process.
pub fn new_process() -> u32 {
    head().map_or(0, |head| head.processes.fetch_add(1, Ordering::Relaxed) as u32)
}

/// This process is a copy, with a number of its own.
pub fn is_now(process: u32) {
    PROCESS.store(process, Ordering::Relaxed);
}

/// Says that some paths do not lead where they did, so that whoever looks there writes it down again.
pub fn paths_have_changed() {
    if let Some(head) = head() {
        head.turns.fetch_add(1, Ordering::AcqRel);
    }
}

/// Whether anybody has changed where a path leads, and how many times.
pub fn turns() -> u64 {
    head().map_or(0, |head| head.turns.load(Ordering::Acquire))
}

/// Whether one of these programs has looked in an image for what does not pass by us.
pub fn has_looked_in(number: u64) -> bool {
    head().is_some_and(|head| head.looked_in.iter().any(|it| it.load(Ordering::Relaxed) == number))
}

/// Says that this program has done it, once what it found is written.
pub fn looks_in(number: u64) {
    let Some(head) = head() else { return };
    let has_room = |it: &AtomicU64| it.compare_exchange(0, number, Ordering::Release, Ordering::Relaxed).is_ok();
    head.looked_in.iter().any(has_room);
}

/// Writes a line. `since` is where the log ended before what it says.
pub fn write(event: Event, detail: u8, since: u32, text: &[&[u8]]) {
    let Some(head) = head() else { return };
    let size = text.iter().fold(0, |size, it| size + it.len());
    let room = (size_of::<Line>() + size).next_multiple_of(STEP);
    // A program that never ends must not take the end so far that it starts again.
    if head.end.load(Ordering::Relaxed) > SIZE as u64 {
        return;
    }
    let start = head.end.fetch_add(room as u64, Ordering::AcqRel) as usize;
    // The end is now past the log, and that says that something is missing.
    if start + room > SIZE {
        return;
    }
    let process = PROCESS.load(Ordering::Relaxed);
    // SAFETY: from `start`, `room` bytes are inside the log, and only for this line. It is aligned, because every
    // size is a multiple of `STEP`.
    unsafe {
        let line = ptr::from_ref(head).byte_add(start).cast_mut().cast::<Line>();
        (&raw mut (*line).process).write(process);
        (&raw mut (*line).since).write(since);
        (&raw mut (*line).event).write(event as u8);
        (&raw mut (*line).detail).write(detail);
        let mut rest = line.add(1).cast::<u8>();
        for piece in text {
            ptr::copy_nonoverlapping(piece.as_ptr(), rest, piece.len());
            rest = rest.add(piece.len());
        }
        (*line).size.store(size as u32 + 1, Ordering::Release);
    }
}

/// Writes a line if this process has not written another one with the same key.
pub fn write_once(key: u64, line: impl FnOnce()) {
    /// Where to look for a key.
    const NEAR: usize = 4;
    let key = mix(key) | 1;
    let first = (key >> 32) as usize % (REMEMBERED - NEAR);
    let places = &WRITTEN[first..first + NEAR];
    if places.iter().any(|it| it.load(Ordering::Relaxed) == key) {
        return;
    }
    line();
    // Only now: if the program dies in between, the line is there.
    let free = places.iter().find(|it| it.load(Ordering::Relaxed) == 0);
    free.unwrap_or(&places[key as usize / 2 % NEAR]).store(key, Ordering::Relaxed);
}

/// Writes the name of something, once.
pub fn note(event: Event, text: &[u8], since: u32) {
    write_once(super::hash::hash(event as u64, text), || write(event, 0, since, &[text]));
}

/// Says why nobody can know all that the program looks at.
pub fn lose(why: &str) {
    note(Event::Loses, why.as_bytes(), end());
}

/// Says that the program does something whose answer can change although no file does.
pub fn depend(on: &str) {
    note(Event::Depends, on.as_bytes(), end());
}

/// Says that this process is here, and which program it runs.
pub fn arrive(program: &[u8]) {
    /// The number that no other process has.
    const IDENTITY: c_int = 17;
    let mut found = [0_u64; 7];
    // SAFETY: it writes at most as many bytes as there are.
    let pid = unsafe {
        let pid = system::getpid();
        system::proc_pidinfo(pid, IDENTITY, 1, found.as_mut_ptr().cast::<c_void>(), size_of_val(&found) as c_int);
        pid
    };
    write(Event::Arrives, 0, end(), &[&pid.to_ne_bytes(), &found[2].to_ne_bytes(), program]);
}
