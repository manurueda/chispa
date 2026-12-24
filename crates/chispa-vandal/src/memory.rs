//! How much memory somebody takes.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::io::{self, Write};
use std::thread;

/// Nobody gets more than this while we count. The machine has other things to do.
const LIMIT: isize = 1 << 30;

/// The allocator of every test program that uses this crate. It counts, and the one of the system does the work.
struct Counting;

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[derive(Clone, Copy)]
struct Count {
    /// What a thread has now. It can be less than nothing, if it frees what another one had.
    now: isize,
    /// The most that it has had.
    most: isize,
    limit: isize,
}

thread_local! {
    static COUNT: Cell<Count> = const { Cell::new(Count { now: 0, most: 0, limit: isize::MAX }) };
}

/// The most that this thread has at once while it does something.
pub fn most(work: impl FnOnce()) -> usize {
    COUNT.set(Count { now: 0, most: 0, limit: LIMIT });
    work();
    let count = COUNT.replace(Count { now: 0, most: 0, limit: isize::MAX });
    count.most.unsigned_abs()
}

/// Counts what a thread asks for, or what it gives back. False if that is too much.
fn count(change: isize) -> bool {
    // A thread that is ending does not count any more.
    let is_fine = COUNT.try_with(|it| {
        let Count { now, most, limit } = it.get();
        let after = now.saturating_add(change);
        if after > limit {
            it.set(Count { now, most, limit: isize::MAX });
            return false;
        }
        it.set(Count { now: after, most: most.max(after), limit });
        true
    });
    is_fine.unwrap_or(true) || {
        // This ends everything, so nobody else can say who it was.
        let thread = thread::current();
        let _ = writeln!(io::stderr(), "\n{} takes too much memory", thread.name().unwrap_or("somebody"));
        false
    }
}

// SAFETY: the allocator of the system does everything, with the same words. If we refuse, nobody has got anything.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !count(layout.size() as isize) {
            return std::ptr::null_mut();
        }
        // SAFETY: whoever calls us keeps the same rules.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if !count(layout.size() as isize) {
            return std::ptr::null_mut();
        }
        // SAFETY: whoever calls us keeps the same rules.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if !count(size as isize - layout.size() as isize) {
            return std::ptr::null_mut();
        }
        // SAFETY: whoever calls us keeps the same rules, and `memory` came from there.
        unsafe { System.realloc(memory, layout, size) }
    }

    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        // SAFETY: whoever calls us keeps the same rules, and `memory` came from there.
        unsafe { System.dealloc(memory, layout) }
    }
}
