//! Gets in between a program and the functions of the system that it calls.
//!
//! The program calls a function through an address that the system wrote in its memory, and `images` writes another
//! one there. If we watch that function, the new address leads to `watched`, which calls the real one and lets us
//! look at what it was given and what it gave back. If we know nothing about it, it leads to `unknown`, which
//! writes down its name the first time and gets out of the way.

use core::arch::naked_asm;
use core::ffi::{CStr, c_int, c_void};
use core::hint;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

use super::line::Event;
use super::log;
use super::names::{Known, Names};
use super::system::{last_error, quietly, set_last_error};
use crate::{NAMES, WATCHED};

/// A function that we watch.
pub struct Watched {
    /// As in C.
    pub name: &'static str,
    pub how: How,
}

/// What we do with the calls to a function. Those that return something other than a whole number or an address
/// cannot be here, and neither can those that take more than two arguments through the stack.
pub enum How {
    /// Look at what happened.
    After(fn(&mut Call)),
    /// Look also at what is going to happen.
    Around(fn(&mut Call), fn(&mut Call)),
    /// Another function takes its place, and calls it if it wants.
    Instead(*const c_void),
    /// The same as `After`, but another function decides first whether we can be in between.
    Through(*const c_void, fn(&mut Call)),
}

// SAFETY: they are addresses of functions, and nobody writes in them.
unsafe impl Sync for Watched {}

const HOW_MANY: usize = WATCHED.len();

/// What we know about each function of the system, once we say which ones we watch. The compiler works it out.
pub const fn names(watched: &[Watched]) -> Names {
    let mut names = Names::of_harmless();
    let mut at = 0;
    while at < watched.len() {
        names.add(watched[at].name, at as u16);
        at += 1;
    }
    names
}

/// Where each function that we watch is, once somebody has it.
static THEIRS: [AtomicUsize; HOW_MANY] = [const { AtomicUsize::new(0) }; HOW_MANY];

/// The real function in that place of the list.
pub fn theirs(place: usize) -> *const c_void {
    THEIRS.get(place).map_or(0, |it| it.load(Ordering::Relaxed)) as *const c_void
}

/// The place of a function in the list of those that we watch.
pub const fn place_of(name: &str) -> usize {
    let mut at = 0;
    while at < HOW_MANY {
        if is_same(WATCHED[at].name.as_bytes(), name.as_bytes()) {
            return at;
        }
        at += 1;
    }
    panic!("nobody watches that function")
}

const fn is_same(one: &[u8], other: &[u8]) -> bool {
    let mut at = 0;
    while at < one.len() && at < other.len() && one[at] == other[at] {
        at += 1;
    }
    at == one.len() && at == other.len()
}

/// A call to a function that we watch. `watched` keeps it in the stack, and knows where each thing is.
#[repr(C)]
pub struct Call {
    /// What it was given. Functions take fewer, and then the others mean nothing.
    given: [usize; 8],
    /// What functions like `open`, which take different numbers of arguments, have after the others.
    and_more: [usize; 2],
    /// What it gave back.
    pub result: usize,
    /// The way in that it took, which says which function it is.
    entrance: usize,
    /// Where whoever calls keeps where to return to.
    pub frame: *const usize,
    /// Where whoever calls goes on.
    pub caller: usize,
    /// Where the log ended before the call.
    pub since: u32,
    /// What the function said if it failed.
    pub error: c_int,
    /// For what is known before the call and matters after.
    pub note: usize,
    /// What is going to be called.
    pub function: *const c_void,
}

impl Call {
    /// What it was given in that place.
    pub fn number(&self, place: usize) -> usize {
        self.given[place]
    }

    /// The same, for functions that only take the lower half of it.
    pub fn int(&self, place: usize) -> c_int {
        self.given[place] as c_int
    }

    pub fn address<T>(&self, place: usize) -> *const T {
        self.given[place] as *const T
    }

    /// A text of C, or an empty one if there is none.
    pub fn text(&self, place: usize) -> &CStr {
        // SAFETY: whoever calls gave it to a function that takes a text of C there.
        if self.given[place] == 0 { c"" } else { unsafe { CStr::from_ptr(self.address(place)) } }
    }

    /// Gives the real function something else.
    pub fn give(&mut self, place: usize, what: usize) {
        self.given[place] = what;
    }

    /// Whether it said that it could not, for functions that return -1 then.
    pub fn failed(&self) -> bool {
        self.result as c_int == -1
    }

    fn place(&self) -> usize {
        (self.entrance - watched_entrances as *const () as usize) / SIZE_OF_ENTRANCE
    }
}

/// What goes in the place of the function in that place of the list, which really is at `theirs`.
pub fn ours(place: usize, theirs: usize) -> usize {
    THEIRS[place].store(theirs, Ordering::Relaxed);
    match WATCHED[place].how {
        How::Instead(ours) | How::Through(ours, _) => ours as usize,
        _ => watched_entrances as *const () as usize + place * SIZE_OF_ENTRANCE,
    }
}

const SIZE_OF_ENTRANCE: usize = 8;

/// One way in for each function that we watch. They leave in a register where they are, which says which one it is.
/// The language of the processor keeps that register for things like this.
#[unsafe(naked)]
unsafe extern "C" fn watched_entrances() {
    naked_asm!(".rept {}", "adr x16, #0", "b {}", ".endr", const HOW_MANY, sym watched)
}

/// Calls a function that we watch. It keeps in the stack what `Call` says, and gives the function the same as it got.
#[unsafe(naked)]
unsafe extern "C" fn watched() {
    naked_asm!(
        "stp x29, x30, [sp, #-16]!",
        "mov x29, sp",
        "sub sp, sp, #160",
        "stp x0, x1, [sp, #16]",
        "stp x2, x3, [sp, #32]",
        "stp x4, x5, [sp, #48]",
        "stp x6, x7, [sp, #64]",
        "ldp x9, x10, [x29, #16]",
        "stp x9, x10, [sp, #80]",
        "stp xzr, x16, [sp, #96]",
        "ldr x9, [x29]",
        "stp x9, x30, [sp, #112]",
        "add x0, sp, #16",
        "bl {before}",
        "mov x16, x0",
        "ldp x0, x1, [sp, #16]",
        "ldp x2, x3, [sp, #32]",
        "ldp x4, x5, [sp, #48]",
        "ldp x6, x7, [sp, #64]",
        "ldp x9, x10, [sp, #80]",
        "stp x9, x10, [sp]",
        "blr x16",
        "str x0, [sp, #96]",
        "add x0, sp, #16",
        "bl {after}",
        "ldr x0, [sp, #96]",
        "mov sp, x29",
        "ldp x29, x30, [sp], #16",
        "ret",
        before = sym before,
        after = sym after,
    )
}

/// Says which function to call, which is always the real one unless somebody knows better.
extern "C" fn before(call: &mut Call) -> *const c_void {
    let place = call.place();
    (call.since, call.note, call.function) = (log::end(), 0, theirs(place));
    if let Some(How::Around(before, _)) = WATCHED.get(place).map(|it| &it.how) {
        quietly(|| before(call));
    }
    call.function
}

extern "C" fn after(call: &mut Call) {
    call.error = last_error();
    if let Some(How::After(after) | How::Around(_, after) | How::Through(_, after)) =
        WATCHED.get(call.place()).map(|it| &it.how)
    {
        after(call);
    }
    set_last_error(call.error);
}

/// More than any program needs.
const MOST_UNKNOWN: usize = 1024;

/// A function that we know nothing about.
#[repr(C, align(16))]
struct Unknown {
    /// Where it is, or zero if this place is free.
    address: AtomicUsize,
    /// Whether we have written that somebody calls it.
    is_written: AtomicUsize,
}

static UNKNOWN: [Unknown; MOST_UNKNOWN] =
    [const { Unknown { address: AtomicUsize::new(0), is_written: AtomicUsize::new(0) } }; MOST_UNKNOWN];
/// The name of each one, which ends with a zero if there is room. The library that had it may go away.
static UNKNOWN_NAMES: [[AtomicU8; 64]; MOST_UNKNOWN] = [const { [const { AtomicU8::new(0) }; 64] }; MOST_UNKNOWN];

/// The same as `watched_entrances`, for those that we know nothing about.
#[unsafe(naked)]
unsafe extern "C" fn unknown_entrances() {
    naked_asm!(".rept {}", "adr x16, #0", "b {}", ".endr", const MOST_UNKNOWN, sym unknown)
}

/// Goes on to the real function as if we were not there. We do not know what it takes or returns, so the first time
/// it puts away everything that it could take.
#[unsafe(naked)]
unsafe extern "C" fn unknown() {
    naked_asm!(
        "adrp x17, {entrances}@PAGE",
        "add x17, x17, {entrances}@PAGEOFF",
        "sub x16, x16, x17",
        "adrp x17, {unknown}@PAGE",
        "add x17, x17, {unknown}@PAGEOFF",
        "add x17, x17, x16, lsl #1",
        "ldp x16, x17, [x17]",
        "cbz x17, 1f",
        "br x16",
        "1:",
        "stp x29, x30, [sp, #-16]!",
        "mov x29, sp",
        "sub sp, sp, #224",
        "stp x0, x1, [sp]",
        "stp x2, x3, [sp, #16]",
        "stp x4, x5, [sp, #32]",
        "stp x6, x7, [sp, #48]",
        "stp x8, x16, [sp, #64]",
        "stp q0, q1, [sp, #96]",
        "stp q2, q3, [sp, #128]",
        "stp q4, q5, [sp, #160]",
        "stp q6, q7, [sp, #192]",
        "mov x0, x16",
        "bl {first_call}",
        "ldp q0, q1, [sp, #96]",
        "ldp q2, q3, [sp, #128]",
        "ldp q4, q5, [sp, #160]",
        "ldp q6, q7, [sp, #192]",
        "ldp x8, x16, [sp, #64]",
        "ldp x6, x7, [sp, #48]",
        "ldp x4, x5, [sp, #32]",
        "ldp x2, x3, [sp, #16]",
        "ldp x0, x1, [sp]",
        "mov sp, x29",
        "ldp x29, x30, [sp], #16",
        "br x16",
        entrances = sym unknown_entrances,
        unknown = sym UNKNOWN,
        first_call = sym first_call,
    )
}

/// Looks for a function by its name. When somebody asks for the next one with that name, the system wants to know who
/// asks, and that has to be them and not us. So we get out of the way then, and say so.
#[unsafe(naked)]
pub unsafe extern "C" fn dlsym() {
    const PLACE: usize = place_of("dlsym") * SIZE_OF_ENTRANCE;
    naked_asm!(
        "cmn x0, #1",
        "b.eq 1f",
        "cmn x0, #3",
        "b.eq 1f",
        "adrp x16, {watched_entrances}@PAGE",
        "add x16, x16, {watched_entrances}@PAGEOFF",
        "add x16, x16, #{place}",
        "b {watched}",
        "1:",
        "adrp x16, {unknown_entrances}@PAGE",
        "add x16, x16, {unknown_entrances}@PAGEOFF",
        "b {unknown}",
        watched_entrances = sym watched_entrances,
        place = const PLACE,
        watched = sym watched,
        unknown_entrances = sym unknown_entrances,
        unknown = sym unknown,
    )
}

/// The place of `dlsym` among those that we know nothing about, for when we cannot be in between.
const DLSYM: usize = 0;

/// Remembers a function that we know nothing about, and says which way in is for it.
fn remember(place: usize, name: &[u8], address: usize) -> usize {
    for (to, from) in UNKNOWN_NAMES[place].iter().zip(name) {
        to.store(*from, Ordering::Relaxed);
    }
    UNKNOWN[place].address.store(address, Ordering::Release);
    unknown_entrances as *const () as usize + place * SIZE_OF_ENTRANCE
}

/// Writes down that somebody calls the function that is at `address`.
extern "C" fn first_call(address: usize) {
    if let Some(place) = UNKNOWN.iter().position(|it| it.address.load(Ordering::Acquire) == address) {
        let name = UNKNOWN_NAMES[place].each_ref().map(|it| it.load(Ordering::Relaxed));
        let size = name.iter().position(|it| *it == 0).unwrap_or(name.len());
        log::note(Event::Calls, name.get(..size).unwrap_or_default(), log::end());
        UNKNOWN[place].is_written.store(1, Ordering::Release);
    }
}

/// Where the replacements are, by the address of what they replace. It only has as many as fit, so whoever adds one
/// has to see whether it did.
static BY_ADDRESS: [[AtomicUsize; 2]; 2048] = [const { [const { AtomicUsize::new(0) }; 2] }; 2048];

/// What takes the place of the function that is at that address, if something does.
pub fn replacement_of(address: usize) -> Option<usize> {
    for [theirs, ours] in near(address) {
        match theirs.load(Ordering::Acquire) {
            0 => return None,
            it if it == address => return Some(ours.load(Ordering::Relaxed)),
            _ => {}
        }
    }
    None
}

fn replace(theirs: usize, ours: usize) -> Option<usize> {
    let free = near(theirs).find(|it| it[0].load(Ordering::Relaxed) == 0);
    let Some([address, replacement]) = free else {
        log::lose("calls too many functions that we do not know");
        return None;
    };
    replacement.store(ours, Ordering::Relaxed);
    address.store(theirs, Ordering::Release);
    Some(ours)
}

/// The places where a replacement can be, from the first to the last.
fn near(address: usize) -> impl Iterator<Item = &'static [AtomicUsize; 2]> {
    let first = super::hash::mix(address as u64) as usize % BY_ADDRESS.len();
    BY_ADDRESS[first..].iter().chain(&BY_ADDRESS[..first])
}

/// Whether some thread is adding a replacement.
static IS_ADDING: AtomicBool = AtomicBool::new(false);

/// Puts something in the place of a function that is at `theirs`, and says what. Nothing if it can stay. If we do not
/// know that name, it asks whether it is a function at all.
///
/// The system tells us of one library at a time, but any thread can look for a function by its name.
pub fn take_the_place_of(name: &[u8], theirs: usize, is_code: impl FnOnce() -> bool) -> Option<usize> {
    if let Some(ours) = replacement_of(theirs) {
        return Some(ours);
    }
    let watched = match NAMES.find(name) {
        Known::Harmless => return None,
        Known::Watched(place) => Some(usize::from(place)),
        Known::Nothing if !is_code() => return None,
        Known::Nothing => None,
    };
    if !may_add() {
        log::lose("looks for functions in several threads at once");
        return None;
    }
    let ours = add(name, watched, theirs);
    IS_ADDING.store(false, Ordering::Release);
    ours
}

/// Waits until no other thread is adding a replacement, which takes less than a microsecond, and says whether it is so.
/// If somebody made a copy of this process at that moment, in the copy it never is, because that thread is not there.
fn may_add() -> bool {
    const PATIENCE: usize = 10_000;
    for _ in 0..PATIENCE {
        if !IS_ADDING.swap(true, Ordering::Acquire) {
            return true;
        }
        hint::spin_loop();
    }
    false
}

/// Adds a replacement, for a function that has a place in the list of those that we watch or of which we know nothing.
/// Only one thread at a time can be here.
fn add(name: &[u8], watched: Option<usize>, theirs: usize) -> Option<usize> {
    // Another one may have looked for the same function, and be done with it.
    if let Some(ours) = replacement_of(theirs) {
        return Some(ours);
    }
    let ours = if let Some(place) = watched {
        if let How::Through(..) = WATCHED.get(place)?.how {
            remember(DLSYM, b"dlsym for the next library", theirs);
        }
        ours(place, theirs)
    } else {
        let mut free = (DLSYM + 1..MOST_UNKNOWN).filter(|it| UNKNOWN[*it].address.load(Ordering::Relaxed) == 0);
        let Some(place) = free.next() else {
            log::lose("calls too many functions that we do not know");
            return None;
        };
        remember(place, name, theirs)
    };
    replace(theirs, ours)
}
