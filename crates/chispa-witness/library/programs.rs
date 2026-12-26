//! The programs that a program starts, which we go into too.
//!
//! Between a `fork` and an `exec` almost nothing is allowed, and part of this runs there. So there is no memory
//! here but the stack.

use core::ffi::{CStr, c_char, c_int, c_void};
use core::mem::transmute;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use core::{ptr, slice};

use crate::elsewhere::{Folder, after_adding, folder_of};
use crate::entry::{self, INSERTED, Kind, LOG, LOG_OF_MACROS};
use crate::files::open;
use crate::shared::call::{Call, place_of, theirs};
use crate::shared::hash::hash;
use crate::shared::line::{Event, detail};
use crate::shared::log;
use crate::shared::paths::Asked;
use crate::shared::system::{self, HERE, LONGEST, Status, last_error, quietly, set_last_error};
use crate::variables;

/// A list of texts of C, which ends with a null address.
type List = *const *const c_char;

/// The variable that brought us here, as it was, for the programs that this one starts. It is null if we do not go with
/// them.
static LIBRARY: AtomicPtr<c_char> = AtomicPtr::new(ptr::null_mut());
/// The path of the log.
static LOG_PATH: AtomicPtr<c_char> = AtomicPtr::new(ptr::null_mut());
/// The variable that says where to write, as it was, if this program only passes it on. Then it has no log.
static PASSED_ON: AtomicPtr<c_char> = AtomicPtr::new(ptr::null_mut());

/// Whether somebody has told the system something about the next programs that changes which file is started, or for
/// which processor. We would not know what to look at, and our library could stop them.
static IS_NOT_CLEAR: AtomicBool = AtomicBool::new(false);

/// Whether a variable, with its value, has this name.
fn is_called(variable: &CStr, name: &str) -> bool {
    variable.to_bytes().strip_prefix(name.as_bytes()).is_some_and(|it| it.starts_with(b"="))
}

/// Our two variables, if this program has them: the one that brought us, and the one that has this name.
fn find_ours(variable: &str) -> Option<[&'static CStr; 2]> {
    // SAFETY: that is how the list of the program is, and nobody else is running yet.
    let find = |name| unsafe { variables::each(variables::all()) }.find(|it| is_called(it, name));
    Some([find(INSERTED)?, find(variable)?])
}

/// Takes ours away before the program can see them, and keeps them for those that it starts. Nothing if they are not
/// here.
pub fn pass_on(variable: &str) -> bool {
    let Some([library, log]) = find_ours(variable) else { return false };
    LIBRARY.store(library.as_ptr().cast_mut(), Ordering::Release);
    PASSED_ON.store(log.as_ptr().cast_mut(), Ordering::Release);
    // SAFETY: that is how the list of the program is, and nobody else is running yet.
    unsafe { take_ours_away(variables::all().cast_mut()) };
    true
}

/// Finds out where to write, from the variable that has this name, and takes ours away before the program can see them.
/// Nothing if nobody is watching.
pub fn arrive(variable: &str) -> bool {
    let Some([library, log]) = find_ours(variable) else { return false };
    let Some((process, path)) = number_and_path(log, variable.len() + 1) else { return false };
    if !log::open(path, process) {
        return false;
    }
    // What macros start could be anything, and to go with it is only for tests.
    if variable != LOG_OF_MACROS {
        LIBRARY.store(library.as_ptr().cast_mut(), Ordering::Release);
        LOG_PATH.store(path.as_ptr().cast_mut(), Ordering::Release);
    }
    // SAFETY: that is how the list of the program is, and nobody else is running yet.
    unsafe { take_ours_away(variables::all().cast_mut()) };
    // SAFETY: the system always knows which program this is, and its path is a text of C.
    let program =
        unsafe { CStr::from_ptr(system::dyld_image_path_containing_address(system::_NSGetMachExecuteHeader())) };
    log::arrive(program.to_bytes());
    true
}

/// Leaves a list of variables without ours.
///
/// # Safety
///
/// The list is the one that this program has now, and nobody else is looking at it.
unsafe fn take_ours_away(list: *mut *const c_char) {
    // SAFETY: the list only gets shorter, and it keeps its end.
    unsafe {
        let mut to = list;
        let mut from = list;
        while !(*from).is_null() {
            let variable = CStr::from_ptr(*from);
            if ![INSERTED, LOG, LOG_OF_MACROS].iter().any(|it| is_called(variable, it)) {
                *to = *from;
                to = to.add(1);
            }
            from = from.add(1);
        }
        *to = ptr::null();
        // When a program starts, the system leaves another list after this one, with the path of the program first.
        // What is written in Go looks for it there, one place after the end. Others have the address of that list,
        // so it does not move. We fill what is in between with what it has at the start.
        let is_as_the_system_left_it = (*system::_NSGetArgv()).add(*system::_NSGetArgc() as usize + 1) == list.cast();
        if is_as_the_system_left_it {
            let free = slice::from_raw_parts_mut(to.add(1), from.offset_from_unsigned(to));
            free.fill(ptr::null());
            for (to, other) in free.iter_mut().zip(variables::each(from.add(1))) {
                *to = other.as_ptr();
            }
        }
    }
}

/// Understands our variable, which says `number:path` from that place on.
fn number_and_path(variable: &'static CStr, start: usize) -> Option<(u32, &'static CStr)> {
    let bytes = variable.to_bytes_with_nul();
    let (mut number, mut at) = (0_u32, start);
    while let Some(digit) = bytes.get(at).filter(|it| it.is_ascii_digit()) {
        number = number.checked_mul(10)?.checked_add(u32::from(digit - b'0'))?;
        at += 1;
    }
    (bytes.get(at) == Some(&b':')).then_some(())?;
    Some((number, CStr::from_bytes_with_nul(bytes.get(at + 1..)?).ok()?))
}

/// Enough for our variable, whatever the log is called.
const LONGEST_VARIABLE: usize = LOG.len() + 16 + LONGEST;

/// Our variable for another process. `text` has room to write it.
fn variable_for(process: u32, text: &mut [u8; LONGEST_VARIABLE]) -> *const c_char {
    let passed_on = PASSED_ON.load(Ordering::Acquire);
    if !passed_on.is_null() {
        return passed_on;
    }
    let mut digits = [0; 10];
    let mut first = digits.len();
    let mut rest = process;
    while first == digits.len() || rest > 0 {
        first -= 1;
        digits[first] = b'0' + (rest % 10) as u8;
        rest /= 10;
    }
    // SAFETY: it is a text of C since this process arrived.
    let path = unsafe { CStr::from_ptr(LOG_PATH.load(Ordering::Acquire)) }.to_bytes();
    let pieces = [LOG.as_bytes(), b"=", &digits[first..], b":", path];
    // What is left of the text is zeros.
    for (to, from) in text.iter_mut().take(LONGEST_VARIABLE - 1).zip(pieces.into_iter().flatten()) {
        *to = *from;
    }
    text.as_ptr().cast()
}

/// More variables than this do not fit, and then we cannot go with the program.
const MOST_VARIABLES: usize = 1000;

/// The variables of a program that is about to start, with ours.
struct Variables {
    list: [*const c_char; MOST_VARIABLES + 3],
    ours: [u8; LONGEST_VARIABLE],
}

/// A program that is about to start.
struct Start<'a> {
    /// Where it is, if we know.
    program: Option<Asked<'a>>,
    /// What it is called, for when we do not.
    name: &'a CStr,
    words: List,
    variables: List,
    folder: Folder<'a>,
}

/// Whether this thread has as much stack left as it takes to go with a program. To start it, the system needs less.
fn has_enough_stack() -> bool {
    const ENOUGH: usize = 32 * 1024;
    let here = 0_u8;
    // SAFETY: they only say what this thread has.
    let (end, size) = unsafe {
        let thread = system::pthread_self();
        (system::pthread_get_stackaddr_np(thread) as usize, system::pthread_get_stacksize_np(thread))
    };
    // If somebody gave it another stack, nobody knows how much there is, and this is a very large number.
    (&raw const here as usize).wrapping_sub(end - size) >= ENOUGH
}

/// Goes with a program that is about to start. `run` starts it with the variables that it gets, and says whether it
/// could. If it puts the program in the place of this one, it only comes back when it could not.
///
/// # Safety
///
/// The lists of `start` are null, or end with a null address.
unsafe fn go_with(start: Start, run: impl FnOnce(List) -> bool) {
    if has_enough_stack() {
        // SAFETY: by the contract of this function.
        return unsafe { go_all_the_way_with(start, run) };
    }
    log::lose("starts a program from a thread that has very little stack");
    run(start.variables);
}

/// What it needs from the stack is only taken if this is called.
///
/// # Safety
///
/// The same as `go_with`.
#[inline(never)]
unsafe fn go_all_the_way_with(start: Start, run: impl FnOnce(List) -> bool) {
    let error = last_error();
    let since = log::end();
    let process = log::new_process();
    let number = process.to_ne_bytes();
    // SAFETY: by the contract of this function.
    let theirs = unsafe { variables::each(start.variables) };
    let mut with_ours = Variables { list: [ptr::null(); MOST_VARIABLES + 3], ours: [0; LONGEST_VARIABLE] };
    let has_room = theirs.clone().count() <= MOST_VARIABLES && !theirs.clone().any(|it| is_called(it, INSERTED));
    let is_seen = has_room && start.lets_us_in();
    if is_seen {
        let ours = [LIBRARY.load(Ordering::Acquire).cast_const(), variable_for(process, &mut with_ours.ours)];
        for (to, from) in with_ours.list.iter_mut().zip(ours.into_iter().chain(theirs.clone().map(CStr::as_ptr))) {
            *to = from;
        }
    } else {
        // Somebody may know what it does with this.
        // SAFETY: by the contract of this function.
        unsafe { variables::each(start.words) }
            .for_each(|word| log::write(Event::Passes, 0, since, &[&number, word.to_bytes()]));
        match start.folder {
            Folder::Here => Asked::here().write_with(&number, None, Event::StartsIn, 0, since),
            Folder::There(folder) => folder.write_with(&number, None, Event::StartsIn, 0, since),
            Folder::Unknown => {}
        }
    }
    if !ptr::eq(start.variables, variables::known()) {
        // SAFETY: that is how the list of this program is.
        let own = unsafe { variables::each(variables::known()) };
        each_difference(own, theirs, |name| log::write(Event::Gives, 0, since, &[&number, name]));
    }
    let detail = if is_seen { 0 } else { detail::UNSEEN };
    match start.program {
        Some(program) => program.write_with(&number, None, Event::Starts, detail, since),
        None => log::write(Event::Starts, detail, since, &[&number, start.name.to_bytes()]),
    }
    // Whatever we have asked the system for is over.
    set_last_error(error);
    if !run(if is_seen { with_ours.list.as_ptr() } else { start.variables }) {
        let error = last_error();
        log::write(Event::DoesNotStart, 0, since, &[&number]);
        if let Some(program) = start.program {
            program.note(if program.is_there() { Event::Measures } else { Event::Misses }, 0, since);
        }
        set_last_error(error);
    }
}

impl Start<'_> {
    /// Whether the system lets our library into the program, and the library is still there. Without it, no program
    /// would start.
    fn lets_us_in(&self) -> bool {
        let library = LIBRARY.load(Ordering::Acquire);
        let Some(program) = self.program.filter(|_| !library.is_null()) else { return false };
        // SAFETY: it is a text of C since this process arrived, and the path starts after the name and a sign.
        let library = unsafe { CStr::from_ptr(library.add(INSERTED.len() + 1)) };
        if IS_NOT_CLEAR.load(Ordering::Acquire) || !Asked::new(HERE, library).is_there() {
            return false;
        }
        if !matches!(self.folder, Folder::Here) && !program.is_absolute() {
            log::lose("starts a program that is in another folder");
            return false;
        }
        match kind_of(program) {
            // If there is nothing, it will not start. There are also programs that people can start and not read.
            None => !program.is_there(),
            Some(Kind::Open) => true,
            Some(Kind::Closed) => false,
            Some(Kind::Script(interpreter)) => {
                let interpreter = Asked::new(HERE, CStr::from_bytes_until_nul(&interpreter).unwrap_or_default());
                // It can be a link, and later we only hear where it leads.
                interpreter.note(if interpreter.is_there() { Event::Reads } else { Event::Misses }, 0, log::end());
                matches!(kind_of(interpreter), Some(Kind::Open))
            }
        }
    }
}

fn kind_of(program: Asked) -> Option<Kind> {
    let file = program.open_to_read()?;
    let read = |place: u64, bytes: &mut [u8]| {
        // SAFETY: it writes no more than there is room for.
        unsafe { system::pread(file, bytes.as_mut_ptr().cast(), bytes.len(), place as i64) }.max(0) as usize
    };
    let changes_user = Status::of_open(file).is_none_or(|it| it.changes_user());
    let kind = if changes_user { Kind::Closed } else { entry::kind(&read) };
    // SAFETY: nobody else has it.
    unsafe { system::close(file) };
    Some(kind)
}

/// Goes through the names of the variables that are only in one of two lists, or have other values.
fn each_difference<'a>(
    one: impl Iterator<Item = &'a CStr> + Clone,
    other: impl Iterator<Item = &'a CStr>,
    mut tell: impl FnMut(&[u8]),
) {
    /// More places than variables, unless this program has more than we go with.
    const ROOM: usize = 2048;
    // Each variable is half of a number. If two had the same one, we would think that the program did not change it,
    // and so that its value came from outside. That is one reason more to run it again, and never one less.
    let mut table = [0_u32; ROOM];
    let mut is_in_both = [false; ROOM];
    let find = |table: &[u32; ROOM], variable: &CStr| {
        let hash = hash(0, variable.to_bytes());
        let key = (hash as u32).max(1);
        let mut places = (0..ROOM).map(|it| ((hash >> 32) as usize + it) % ROOM);
        places.find(|it| table[*it] == key || table[*it] == 0).map(|it| (it, key))
    };
    for variable in one.clone() {
        if let Some((place, key)) = find(&table, variable) {
            table[place] = key;
        }
    }
    for variable in other {
        match find(&table, variable) {
            Some((place, key)) if table[place] == key => is_in_both[place] = true,
            _ => tell(variables::name(variable)),
        }
    }
    for variable in one {
        if find(&table, variable).is_none_or(|(place, _)| !is_in_both[place]) {
            tell(variables::name(variable));
        }
    }
}

/// Finds a program as the system does, in the folders of `PATH`, and writes down where it is not. `name` keeps the
/// path.
fn look_for<'a>(program: &'a CStr, path: &'a mut [u8; LONGEST]) -> Option<Asked<'a>> {
    if program.to_bytes().contains(&b'/') {
        return Some(Asked::new(HERE, program));
    }
    const IF_THERE_IS_NONE: &[u8] = b"/usr/bin:/bin";
    let since = log::end();
    log::note(Event::Asks, b"PATH", since);
    let folders = variables::value(b"PATH").unwrap_or(IF_THERE_IS_NONE);
    for folder in folders.split(|it| *it == b':') {
        let folder = if folder.is_empty() { b"." } else { folder };
        let Some(candidate) = Asked::joined(&[folder, b"/", program.to_bytes()], path) else { continue };
        if candidate.can_be_run() {
            return Asked::joined(&[folder, b"/", program.to_bytes()], path);
        }
        candidate.note(if candidate.is_there() { Event::Measures } else { Event::Misses }, 0, since);
    }
    None
}

type Spawn = unsafe extern "C" fn(*mut c_int, *const c_char, *const c_void, *const c_void, List, List) -> c_int;

pub unsafe extern "C" fn posix_spawn(
    pid: *mut c_int,
    file: *const c_char,
    actions: *const c_void,
    attributes: *const c_void,
    words: List,
    variables: List,
) -> c_int {
    // SAFETY: the call goes on as it came, but for the variables, which are the same ones and ours.
    unsafe {
        let theirs: Spawn = transmute(theirs(const { place_of("posix_spawn") }));
        let (name, mut folder) = (text(file), [0; LONGEST]);
        let (program, folder) = (Some(Asked::new(HERE, name)), folder_of(actions, &mut folder));
        spawn(Start { program, name, words, variables, folder }, pid, |variables| {
            theirs(pid, file, actions, attributes, words, variables)
        })
    }
}

pub unsafe extern "C" fn posix_spawnp(
    pid: *mut c_int,
    file: *const c_char,
    actions: *const c_void,
    attributes: *const c_void,
    words: List,
    variables: List,
) -> c_int {
    // SAFETY: see `posix_spawn`.
    unsafe {
        let theirs: Spawn = transmute(theirs(const { place_of("posix_spawnp") }));
        let (name, mut path, mut folder) = (text(file), [0; LONGEST], [0; LONGEST]);
        let program = quietly(|| look_for(name, &mut path));
        let folder = folder_of(actions, &mut folder);
        spawn(Start { program, name, words, variables, folder }, pid, |variables| {
            theirs(pid, file, actions, attributes, words, variables)
        })
    }
}

/// # Safety
///
/// The same as `go_with`, and `pid` is null or has room for one, where `run` writes.
unsafe fn spawn(start: Start, pid: *mut c_int, run: impl FnOnce(List) -> c_int) -> c_int {
    let mut result = 0;
    // SAFETY: by the contract of this function.
    unsafe {
        go_with(start, |variables| {
            result = run(variables);
            result == 0
        });
        if let Some(pid) = pid.as_ref().filter(|_| result == 0) {
            log::write(Event::Runs, 0, log::end(), &[&pid.to_ne_bytes()]);
        }
    }
    result
}

pub unsafe extern "C" fn execve(file: *const c_char, words: List, variables: List) -> c_int {
    let mut result = 0;
    // SAFETY: see `posix_spawn`.
    unsafe {
        let theirs: unsafe extern "C" fn(*const c_char, List, List) -> c_int =
            transmute(theirs(const { place_of("execve") }));
        let name = text(file);
        let program = Some(Asked::new(HERE, name));
        go_with(Start { program, name, words, variables, folder: Folder::Here }, |variables| {
            result = theirs(file, words, variables);
            false
        });
    }
    result
}

pub unsafe extern "C" fn execv(file: *const c_char, words: List) -> c_int {
    // SAFETY: see `posix_spawn`.
    unsafe { exec_with_own_variables(place_of("execv"), Some(Asked::new(HERE, text(file))), file, words) }
}

pub unsafe extern "C" fn execvp(file: *const c_char, words: List) -> c_int {
    // SAFETY: see `posix_spawn`.
    unsafe { exec_with_own_variables(place_of("execvp"), look_for(text(file), &mut [0; LONGEST]), file, words) }
}

/// For the functions that take the variables from this program. They get the others while they run, and if they come
/// back, everything is as it was.
///
/// # Safety
///
/// In that place of the list there is one of those functions, and the rest is what it takes.
unsafe fn exec_with_own_variables(place: usize, program: Option<Asked>, file: *const c_char, words: List) -> c_int {
    let mut result = 0;
    // SAFETY: by the contract of this function. The list of this program is a list of variables, and so is the other.
    unsafe {
        let theirs: unsafe extern "C" fn(*const c_char, List) -> c_int = transmute(theirs(place));
        let (name, variables) = (text(file), variables::all());
        go_with(Start { program, name, words, variables, folder: Folder::Here }, |variables| {
            let place = system::_NSGetEnviron();
            let own = place.replace(variables.cast_mut().cast());
            result = theirs(file, words);
            *place = own;
            false
        });
    }
    result
}

/// A text of C, or an empty one if there is none.
///
/// # Safety
///
/// `text` is null, or a text of C that is there for as long as it is used.
unsafe fn text<'a>(text: *const c_char) -> &'a CStr {
    // SAFETY: by the contract of this function.
    if text.is_null() { c"" } else { unsafe { CStr::from_ptr(text) } }
}

pub fn before_fork(call: &mut Call) {
    let process = log::new_process();
    call.note = process as usize;
    log::write(Event::Starts, detail::COPY, call.since, &[&process.to_ne_bytes()]);
}

/// `vfork` promises less than `fork`, and today it is the same. In case that changes: nobody could come back twice to
/// the function that calls us if both processes used the same memory.
pub fn before_vfork(call: &mut Call) {
    before_fork(call);
    call.function = system::fork as *const c_void;
}

/// This runs in both processes, and only one of them has a zero.
pub fn after_fork(call: &mut Call) {
    let process = call.note as u32;
    match call.result as c_int {
        0 => {
            log::is_now(process);
            log::arrive(b"");
            variables::have_been_copied();
        }
        -1 => log::write(Event::DoesNotStart, 0, call.since, &[&process.to_ne_bytes()]),
        _ => {}
    }
}

/// `system` and `popen` start a shell from inside the system, where we do not see it.
pub fn before_shell(call: &mut Call) {
    let number = log::new_process().to_ne_bytes();
    if call.number(0) != 0 {
        for word in [c"sh", c"-c", call.text(0)] {
            log::write(Event::Passes, 0, call.since, &[&number, word.to_bytes()]);
        }
        Asked::here().write_with(&number, None, Event::StartsIn, 0, call.since);
        log::write(Event::Starts, detail::UNSEEN, call.since, &[&number, b"/bin/sh"]);
    }
}

/// Somebody says for which processor they want a program, if it has several versions.
pub fn after_choosing_a_processor(call: &mut Call) {
    const ANY: c_int = -1;
    let wanted: *const c_int = call.address(2);
    // SAFETY: whoever calls says that there are that many.
    let first = (call.number(1) > 0).then(|| unsafe { *wanted });
    if first.is_some_and(|it| it != ANY && it != entry::ARM as c_int) {
        IS_NOT_CLEAR.store(true, Ordering::Release);
    }
}

pub fn after_choosing_a_kind_of_processor(_: &mut Call) {
    IS_NOT_CLEAR.store(true, Ordering::Release);
}

/// A program is going to find a file open, and this is all that we hear of it.
pub fn after_addopen(call: &mut Call) {
    const CHANGES: c_int = open::ACCESS | open::CREATES | open::EMPTIES;
    after_adding(call);
    let path = Asked::new(HERE, call.text(2));
    let only_reads = call.int(3) & CHANGES == 0;
    if only_reads && path.is_absolute() {
        path.note(if path.is_there() { Event::Reads } else { Event::Misses }, 0, call.since);
    } else if call.text(2) != c"/dev/null" {
        log::lose("opens a file for a program that it starts");
    }
}

/// After a function that takes the number of a process first. For the system, zero is the one that calls.
pub fn after_reaching_a_process(call: &mut Call) {
    // To reach all those of a group, people write its number with a sign. It is the one of its first process.
    let pid = call.int(0).wrapping_abs();
    if pid != 0 {
        log::note(Event::Reaches, &pid.to_ne_bytes(), call.since);
    }
}

pub fn after_sending_a_signal(call: &mut Call) {
    // Whoever started the first program can be in the same group.
    if call.int(0) == 0 {
        log::depend("sends a signal to all those of its group");
    }
    after_reaching_a_process(call);
}
