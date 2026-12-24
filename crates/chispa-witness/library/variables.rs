//! Which variables a program asks for.

use core::ffi::{CStr, c_char};
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};

use crate::libraries::function_at;
use crate::shared::call::Call;
use crate::shared::hash::hash;
use crate::shared::line::Event;
use crate::shared::{log, system};
use crate::std_names::{Asker, who_is};

pub fn after_getenv(call: &mut Call) {
    log::note(Event::Asks, call.text(0).to_bytes(), call.since);
}

pub fn after_setenv(call: &mut Call) {
    let keeps_what_there_is = call.int(2) == 0;
    if keeps_what_there_is {
        after_getenv(call);
    }
    after_unsetenv(call);
}

pub fn after_unsetenv(call: &mut Call) {
    sets(call, call.text(0).to_bytes());
}

pub fn after_putenv(call: &mut Call) {
    sets(call, name(call.text(0)));
}

fn sets(call: &Call, name: &[u8]) {
    log::note(Event::Sets, name, call.since);
    // The system may have changed the list, or thrown it away.
    BEFORE_FORK.store(ptr::null_mut(), Ordering::Release);
}

/// The variables that this process had when it was born as a copy of another one. To start a program, the standard
/// library of Rust can write another list over that one, without saying so to anybody.
static BEFORE_FORK: AtomicPtr<*const c_char> = AtomicPtr::new(ptr::null_mut());

pub fn have_been_copied() {
    BEFORE_FORK.store(all().cast_mut(), Ordering::Release);
}

/// The variables that this process has now, or those that it had, if nobody told us that they changed.
pub fn known() -> *const *const c_char {
    let before = BEFORE_FORK.load(Ordering::Acquire);
    if before.is_null() { all() } else { before }
}

/// The name of a variable, given all of it.
pub fn name(variable: &CStr) -> &[u8] {
    variable.to_bytes().split(|it| *it == b'=').next().unwrap_or_default()
}

/// The list with all of them, for whoever wants to go through it. The standard library of Rust does that when a
/// `Command` starts a program, to give it the same variables or almost, and tells nobody what it saw. So we look at
/// who asks.
pub fn after_environ(call: &mut Call) {
    /// What we look for is one step away, or two.
    const NEAR: usize = 3;
    let callers = Above { frame: call.frame.cast(), returns_to: call.caller }.take(NEAR);
    let key = callers.clone().fold(Event::AsksForAll as u64, |key, it| hash(key, &it.to_ne_bytes()));
    // It is always the same few places that ask, and looking for their names is slow.
    log::write_once(key, || {
        if !is_to_start_a_program(callers) {
            log::note(Event::AsksForAll, b"", call.since);
        }
    });
}

fn is_to_start_a_program(callers: impl Iterator<Item = usize>) -> bool {
    for caller in callers {
        let Some(name) = function_at(caller) else { return false };
        match who_is(name.to_bytes()) {
            Asker::ForAProgram => return true,
            Asker::ForWhoeverCalls => {}
            Asker::Anybody => return false,
        }
    }
    false
}

/// Who called whom, starting with the last one. Everybody in a Mac keeps where to return to in the same way.
#[derive(Clone, Copy)]
struct Above {
    frame: *const Frame,
    returns_to: usize,
}

/// The first one of a thread has nobody above.
#[repr(C)]
struct Frame {
    above: *const Frame,
    returns_to: usize,
}

impl Iterator for Above {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        let returns_to = self.returns_to;
        // SAFETY: it is null, or one of the frames of this thread, which is still there.
        let frame = unsafe { self.frame.as_ref() };
        (self.frame, self.returns_to) = frame.map_or((ptr::null(), 0), |it| (it.above, it.returns_to));
        (returns_to != 0).then_some(returns_to)
    }
}

/// All the variables that the program has now.
pub fn all() -> *const *const c_char {
    // SAFETY: it always gives the address of the list.
    unsafe { (*system::_NSGetEnviron()).cast_const().cast() }
}

/// Goes through a list of variables, which can be null.
///
/// # Safety
///
/// The list ends with a null address, and the others are texts of C.
pub unsafe fn each<'a>(list: *const *const c_char) -> impl Iterator<Item = &'a CStr> + Clone {
    let first = if list.is_null() { &raw const NOTHING.0 } else { list };
    // SAFETY: by the contract of this function, there is always another one after one that is not null.
    (0..).map_while(move |place| unsafe {
        let variable = *first.add(place);
        (!variable.is_null()).then(|| CStr::from_ptr(variable))
    })
}

struct Nothing(*const c_char);

// SAFETY: it is null, and nobody writes in it.
unsafe impl Sync for Nothing {}

static NOTHING: Nothing = Nothing(ptr::null());

/// The value of a variable, without writing down that anybody asked for it.
pub fn value(name: &[u8]) -> Option<&'static [u8]> {
    // SAFETY: that is how the list of the program is.
    unsafe { each(all()) }.find_map(|it| it.to_bytes().strip_prefix(name)?.strip_prefix(b"="))
}
