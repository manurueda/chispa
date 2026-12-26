//! In which folder a program is going to start, when whoever starts it tells the system beforehand.
//!
//! `posix_spawn` gets a list of things to do before the program starts, and one of them can be to go to a folder.
//! Nobody can read that list. So we remember what goes in, by where the list is, until somebody throws it away. What
//! programs have is only a variable with that address, and they can move it. The list itself moves when it grows.

use core::ffi::{CStr, c_void};
use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use crate::shared::call::Call;
use crate::shared::line::Event;
use crate::shared::paths::Asked;
use crate::shared::system::{HERE, LONGEST};

/// The folder of a program that is about to start.
#[derive(Clone, Copy)]
pub enum Folder<'a> {
    /// The same as this one.
    Here,
    /// Another one, as somebody wrote it.
    There(Asked<'a>),
    Unknown,
}

/// A list of things to do that says something about the folder.
struct List {
    /// Its address, or one of the other two.
    address: AtomicUsize,
    /// The folder, which ends with a zero. If it is empty, the list says something that we do not understand.
    folder: [AtomicU8; LONGEST],
}

const FREE: usize = 0;
const BEING_WRITTEN: usize = 1;

static LISTS: [List; 32] =
    [const { List { address: AtomicUsize::new(FREE), folder: [const { AtomicU8::new(0) }; LONGEST] } }; 32];
/// How many lists did not fit.
static LOST: AtomicUsize = AtomicUsize::new(0);

fn find(address: usize) -> Option<&'static List> {
    LISTS.iter().find(|it| it.address.load(Ordering::Acquire) == address)
}

/// Where the program of a list is going to start. `text` keeps the path.
///
/// # Safety
///
/// `variable` is null, or has the address of a list.
pub unsafe fn folder_of(variable: *const c_void, text: &mut [u8; LONGEST]) -> Folder<'_> {
    // SAFETY: by the contract of this function.
    let Some(address) = (unsafe { variable.cast::<usize>().as_ref() }) else { return Folder::Here };
    let Some(list) = find(*address) else {
        return if LOST.load(Ordering::Acquire) == 0 { Folder::Here } else { Folder::Unknown };
    };
    for (to, from) in text.iter_mut().zip(&list.folder) {
        *to = from.load(Ordering::Relaxed);
    }
    match CStr::from_bytes_until_nul(text) {
        Ok(path) if !path.is_empty() => Folder::There(Asked::new(HERE, path)),
        _ => Folder::Unknown,
    }
}

/// Where the list is that a function gets.
fn list_of(call: &Call) -> usize {
    // SAFETY: whoever calls gave it to a function that takes there a variable with the address of a list. It has
    // been filled, because this runs after the one that makes the list and before the one that throws it away.
    unsafe { *call.address(0) }
}

/// Somebody has made a list. There may have been another one in the same place.
pub fn after_making_a_list(call: &mut Call) {
    if !call.failed() {
        forget(list_of(call));
    }
}

pub fn before_throwing_a_list_away(call: &mut Call) {
    forget(list_of(call));
}

fn forget(address: usize) {
    if let Some(list) = find(address) {
        list.address.store(FREE, Ordering::Release);
    }
}

pub fn before_adding(call: &mut Call) {
    call.note = list_of(call);
}

/// The list may be in another place now.
pub fn after_adding(call: &mut Call) {
    if let Some(list) = find(call.note) {
        list.address.store(list_of(call), Ordering::Release);
    }
}

pub fn after_addchdir(call: &mut Call) {
    let path = Asked::new(HERE, call.text(1));
    path.note(if path.is_there() { Event::Finds } else { Event::Misses }, 0, call.since);
    after_adding(call);
    remember(list_of(call), call.text(1));
}

/// It could be any folder, because programs can close it and open another one before this one starts.
pub fn after_addfchdir(call: &mut Call) {
    after_adding(call);
    remember(list_of(call), c"");
}

fn remember(address: usize, folder: &CStr) {
    if let Some(list) = find(address) {
        // The second one starts from the first one.
        list.folder[0].store(0, Ordering::Release);
        return;
    }
    let is_free =
        |it: &&List| it.address.compare_exchange(FREE, BEING_WRITTEN, Ordering::AcqRel, Ordering::Relaxed).is_ok();
    let Some(list) = LISTS.iter().find(is_free) else {
        LOST.fetch_add(1, Ordering::AcqRel);
        return;
    };
    // If it is too long, there is no zero at the end, and the system will not take it either.
    for (to, from) in list.folder.iter().zip(folder.to_bytes_with_nul()) {
        to.store(*from, Ordering::Relaxed);
    }
    list.address.store(address, Ordering::Release);
}
