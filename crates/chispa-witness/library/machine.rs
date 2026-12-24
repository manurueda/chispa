//! What a program asks about the machine, its users, the date and the language.

use core::ffi::{CStr, c_int, c_void};
use core::mem::transmute;
use core::{ptr, slice};

use crate::files::after_asking_where_it_is;
use crate::programs::after_reaching_a_process;
use crate::shared::call::{Call, place_of, theirs};
use crate::shared::hash::hash;
use crate::shared::line::{Event, detail};
use crate::shared::log;
use crate::shared::paths::Asked;
use crate::shared::system::{self, HERE};

/// Programs ask what time it is very often, almost always to know how long something takes.
pub unsafe extern "C" fn clock_gettime(clock: c_int, found: *mut c_void) -> c_int {
    /// The one with the date.
    const OF_THE_WALL: c_int = 0;
    if clock == OF_THE_WALL {
        log::note(Event::AsksForTheDate, b"", log::end());
    }
    // SAFETY: the call goes on as it came.
    unsafe {
        let theirs: unsafe extern "C" fn(c_int, *mut c_void) -> c_int =
            transmute(theirs(const { place_of("clock_gettime") }));
        theirs(clock, found)
    }
}

pub fn after_clock_gettime_nsec(call: &mut Call) {
    const OF_THE_WALL: c_int = 0;
    if call.int(0) == OF_THE_WALL {
        after_date(call);
    }
}

pub fn after_date(call: &mut Call) {
    log::note(Event::AsksForTheDate, b"", call.since);
}

/// After a function that needs to know in which time zone this machine is.
pub fn after_time_zone(call: &mut Call) {
    log::note(Event::Asks, b"TZ", call.since);
    Asked::new(HERE, c"/etc/localtime").note(Event::Reads, 0, call.since);
}

/// After a function that also says what that time zone is called, which is in the path of what the link leads to.
pub fn after_name_of_time_zone(call: &mut Call) {
    after_time_zone(call);
    Asked::new(HERE, c"/etc/localtime").note(Event::Follows, detail::ITSELF, call.since);
}

/// After choosing a language, or the one that the variables say.
pub fn after_setlocale(call: &mut Call) {
    if call.number(1) != 0 {
        chosen(call, call.text(1).to_bytes());
    }
}

pub fn after_newlocale(call: &mut Call) {
    chosen(call, call.text(1).to_bytes());
}

fn chosen(call: &Call, language: &[u8]) {
    const VARIABLES: &str = "LC_ALL LC_COLLATE LC_CTYPE LC_MESSAGES LC_MONETARY LC_NUMERIC LC_TIME LANG PATH_LOCALE";
    if language.is_empty() {
        VARIABLES.split(' ').for_each(|it| log::note(Event::Asks, it.as_bytes(), call.since));
    }
}

pub fn after_asking_for_users(call: &mut Call) {
    log::note(Event::AsksAboutTheMachine, b"its users", call.since);
}

pub fn after_asking_for_its_name(call: &mut Call) {
    log::note(Event::AsksAboutTheMachine, b"its name", call.since);
}

pub fn after_uname(call: &mut Call) {
    log::note(Event::AsksAboutTheMachine, b"its system", call.since);
    after_asking_for_its_name(call);
}

pub fn after_asking_for_processors(call: &mut Call) {
    log::note(Event::AsksAboutTheMachine, b"its processors", call.since);
}

pub fn after_sysconf(call: &mut Call) {
    const PROCESSORS: [c_int; 2] = [57, 58];
    const MEMORY: c_int = 200;
    match call.int(0) {
        it if PROCESSORS.contains(&it) => after_asking_for_processors(call),
        MEMORY => log::note(Event::AsksAboutTheMachine, b"its memory", call.since),
        // The others are the same for a version of the system.
        _ => {}
    }
}

pub fn after_confstr(call: &mut Call) {
    /// The first of those that name folders of a user.
    const FOLDERS: c_int = 65536;
    if call.int(0) >= FOLDERS {
        after_asking_for_users(call);
    }
}

/// Most programs that ask want to know how much memory they have used themselves. That is not an answer that
/// anybody can expect twice.
pub fn after_proc_pidinfo(call: &mut Call) {
    /// Who is running it, among other things.
    const USERS: [c_int; 3] = [2, 3, 13];
    /// The files that it has in memory, its folder and its program.
    const PATHS: [c_int; 4] = [8, 9, 10, 11];
    after_reaching_a_process(call);
    if USERS.contains(&call.int(1)) {
        after_asking_for_users(call);
    } else if PATHS.contains(&call.int(1)) {
        after_asking_where_it_is(call);
    }
}

pub fn after_proc_pidpath(call: &mut Call) {
    after_reaching_a_process(call);
    after_asking_where_it_is(call);
}

/// After a function that understands options.
pub fn after_getopt(call: &mut Call) {
    log::note(Event::Asks, b"POSIXLY_CORRECT", call.since);
}

pub fn after_sysctlbyname(call: &mut Call) {
    asks_the_system_for(call.text(0).to_bytes(), call.since);
}

/// The same, but with numbers.
pub fn after_sysctl(call: &mut Call) {
    /// To ask for the name that goes with some numbers, and for the numbers that go with a name.
    const NAME_OF: [c_int; 2] = [0, 1];
    const NUMBERS_OF: [c_int; 2] = [0, 3];
    /// The system does not take more.
    const MOST: usize = 12;
    let (numbers, count): (*const c_int, _) = (call.address(0), call.number(1).min(MOST));
    // SAFETY: whoever calls gave it to a function that takes that many numbers there.
    let asked = if numbers.is_null() { &[] } else { unsafe { slice::from_raw_parts(numbers, count) } };
    if asked == NUMBERS_OF {
        return;
    }
    let mut question = [0; NAME_OF.len() + MOST];
    for (to, from) in question.iter_mut().zip(NAME_OF.iter().chain(asked)) {
        *to = *from;
    }
    let (mut name, count) = ([0_u8; 128], (NAME_OF.len() + count) as u32);
    let mut size = name.len();
    // SAFETY: the system writes no more than there is room for. It does not change anything.
    unsafe { system::sysctl(question.as_mut_ptr(), count, name.as_mut_ptr().cast(), &mut size, ptr::null_mut(), 0) };
    asks_the_system_for(CStr::from_bytes_until_nul(&name).unwrap_or_default().to_bytes(), call.since);
}

fn asks_the_system_for(what: &[u8], since: u32) {
    /// What does not change while the machine is on, by how it starts. The rest is what it is doing now.
    const LASTING: &str = "hw. machdep. security. sysctl.proc_ kern.os kern.version kern.max kern.argmax \
                           kern.ngroups kern.hostname kern.ipc. vm.pagesize user.";
    if what == b"kern.boottime" {
        log::note(Event::AsksForTheDate, b"", since);
    } else if what.starts_with(b"kern.procargs") {
        // These are the variables of a process, after its arguments.
        log::note(Event::AsksForAll, b"", since);
    } else if LASTING.split(' ').any(|it| what.starts_with(it.as_bytes())) {
        log::note(Event::AsksAboutTheMachine, what, since);
    } else {
        log::write_once(hash(Event::Depends as u64, what), || {
            let why: [&[u8]; 3] = [b"asks the system for `", what, b"`, which can change at any moment"];
            log::write(Event::Depends, 0, since, &why);
        });
    }
}
