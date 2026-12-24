//! Goes into build scripts to write down what they look at, because Cargo does not ask. Where they write, and which
//! programs they start, is the business of `script`.
//!
//! The system loads this library before the program starts, and gives us the calls that anybody makes to some of its
//! functions. We pass them all on. If the caller is the script or one of its libraries, we also write a line in a log.
//!
//! There is no standard library here: this runs inside somebody else's program, before it has started, and it has to be
//! small because every script loads it.
//!
//! What this does not see: scripts that call the kernel by themselves, and what a script learns from chance, from the
//! size or the date of a file, or from what the system functions that it calls read on their own. Nor what the loader
//! tells it: where its program is (`dladdr`, which is also how a panic finds its symbols), and its arguments, if it takes
//! them when it is loaded and not with `std::env::args`.

#![no_std]

use core::arch::naked_asm;
use core::ffi::{CStr, c_char, c_int, c_void};
use core::ptr;
use core::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

/// The variable with the file to write in. The other side has the same name.
const LOG_VARIABLE: &CStr = c"CHISPA_WATCHER_LOG";
/// The variable that the system reads to load us.
const INSERTED: &CStr = c"DYLD_INSERT_LIBRARIES";

/// What a line in the log says. The other side knows these letters too.
mod event {
    /// We are here. It is the first line of every log.
    pub const WATCHING: u8 = b'w';
    /// The script was loaded, or one of its libraries.
    pub const LOADED: u8 = b'm';
    pub const READ: u8 = b'r';
    pub const LISTED: u8 = b'l';
    /// It is there, and nobody looked inside.
    pub const EXISTS: u8 = b'e';
    /// The same, and it matters whether it is a link and where it leads.
    pub const FOLLOWED: u8 = b'f';
    pub const ABSENT: u8 = b'a';
    pub const VARIABLE: u8 = b'v';
    /// Something else that has consequences we cannot follow.
    pub const OTHER: u8 = b'x';
}

#[link(name = "System")]
unsafe extern "C" {
    fn abort() -> !;
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn openat(folder: c_int, path: *const c_char, flags: c_int, ...) -> c_int;
    fn stat(path: *const c_char, found: *mut c_void) -> c_int;
    fn lstat(path: *const c_char, found: *mut c_void) -> c_int;
    fn fstatat(folder: c_int, path: *const c_char, found: *mut c_void, flags: c_int) -> c_int;
    fn access(path: *const c_char, mode: c_int) -> c_int;
    fn faccessat(folder: c_int, path: *const c_char, mode: c_int, flags: c_int) -> c_int;
    fn opendir(path: *const c_char) -> *mut c_void;
    fn fopen(path: *const c_char, mode: *const c_char) -> *mut c_void;
    fn readlink(path: *const c_char, target: *mut c_char, size: usize) -> isize;
    #[link_name = "realpath$DARWIN_EXTSN"]
    fn realpath(path: *const c_char, found: *mut c_char) -> *mut c_char;
    fn chdir(path: *const c_char) -> c_int;
    fn fclonefileat(from: c_int, folder: c_int, to: *const c_char, flags: c_int) -> c_int;
    fn getenv(name: *const c_char) -> *mut c_char;
    fn unsetenv(name: *const c_char) -> c_int;
    fn _NSGetEnviron() -> *mut c_void;
    fn _NSGetArgv() -> *mut c_void;
    fn fork() -> c_int;
    fn posix_spawn(
        id: *mut c_int,
        file: *const c_char,
        actions: *const c_void,
        attributes: *const c_void,
        words: *const *const c_char,
        variables: *const c_void,
    ) -> c_int;
    fn posix_spawnp(
        id: *mut c_int,
        file: *const c_char,
        actions: *const c_void,
        attributes: *const c_void,
        words: *const *const c_char,
        variables: *const c_void,
    ) -> c_int;
    fn connect(socket: c_int, address: *const c_void, size: u32) -> c_int;
    fn clock_gettime(clock: c_int, found: *mut c_void) -> c_int;
    fn gettimeofday(found: *mut c_void, zone: *mut c_void) -> c_int;
    fn time(found: *mut c_void) -> isize;

    fn ftruncate(file: c_int, size: i64) -> c_int;
    fn writev(file: c_int, pieces: *const Piece, count: c_int) -> isize;
    fn __error() -> *mut c_int;
    fn dladdr(address: *const c_void, found: *mut Found) -> c_int;
    fn _dyld_register_func_for_add_image(tell: extern "C" fn(*const Header, isize));
}

/// A piece of a line, for `writev`.
#[repr(C)]
struct Piece {
    start: *const c_void,
    size: usize,
}

/// What `dladdr` says about an address.
#[repr(C)]
struct Found {
    library: *const c_char,
    start: *const c_void,
    name: *const c_char,
    address: *const c_void,
}

/// How every library starts in memory.
#[repr(C)]
struct Header {
    magic: u32,
    processor: [u32; 2],
    kind: u32,
    commands: u32,
    size_of_commands: u32,
    flags: u32,
    reserved: u32,
}

/// The part of a library that is code and constants, among what its header describes.
#[repr(C)]
struct Segment {
    command: u32,
    size: u32,
    name: [u8; 16],
    address: u64,
    size_in_memory: u64,
}

/// What stands for the folder where the program is, among the folders that are open.
const HERE: c_int = -2;

const SEGMENT: u32 = 0x19;
/// The library is one of those that the system has always in memory.
const IS_OF_THE_SYSTEM: u32 = 0x8000_0000;

/// The file to write in, or -1.
static LOG: AtomicI32 = AtomicI32::new(-1);

/// More than anybody uses at once.
const MOST: usize = 2048;
/// Where the script and each of its libraries start and end in memory.
static PARTS: [[AtomicUsize; 2]; MOST] = [const { [const { AtomicUsize::new(0) }; 2] }; MOST];
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// The system calls this before the program starts.
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static START: extern "C" fn() = start;

extern "C" fn start() {
    const APPEND: c_int = 0x1 | 0x8 | 0x100_0000;
    // SAFETY: the names are texts of C, and nobody else is running yet.
    unsafe {
        let log = getenv(LOG_VARIABLE.as_ptr());
        if log.is_null() {
            return;
        }
        LOG.store(open(log, APPEND), Ordering::Release);
        write(event::WATCHING, c"1".as_ptr());
        script::remember_way();
        // It tells us first of all those that are here already.
        _dyld_register_func_for_add_image(loaded);
        // The script does not see our variables. And we do not go into what it starts, unless `script` says so.
        unsetenv(LOG_VARIABLE.as_ptr());
        unsetenv(INSERTED.as_ptr());
    }
    script::start();
}

/// Hears of every library.
extern "C" fn loaded(header: *const Header, _: isize) {
    // SAFETY: the system gives us the start of a library that is in memory.
    if unsafe { (*header).flags } & IS_OF_THE_SYSTEM != 0 || is_ours(header) {
        return;
    }
    let mut found = Found { library: ptr::null(), start: ptr::null(), name: ptr::null(), address: ptr::null() };
    // SAFETY: it only looks at the address, and writes in `found`.
    unsafe { dladdr(header.cast(), &mut found) };
    remember(header, found.library);
}

/// Whether a library is this one, which nobody has to watch.
fn is_ours(header: *const Header) -> bool {
    let mut found = Found { library: ptr::null(), start: ptr::null(), name: ptr::null(), address: ptr::null() };
    // SAFETY: it only looks at the address of a function, and writes in `found`.
    unsafe { dladdr(is_ours as *const c_void, &mut found) };
    found.start == header.cast()
}

/// Writes down where a part of the script is in memory.
fn remember(header: *const Header, name: *const c_char) {
    // SAFETY: the commands come right after the header, and each one says how long it is.
    let size = unsafe {
        let mut segment: *const Segment = header.add(1).cast();
        let mut size = 0;
        for _ in 0..(*header).commands {
            if (*segment).command == SEGMENT && (*segment).name.starts_with(b"__TEXT\0") {
                size = (*segment).size_in_memory as usize;
            }
            segment = segment.byte_add((*segment).size as usize);
        }
        size
    };
    let place = COUNT.fetch_add(1, Ordering::AcqRel);
    let Some([start, end]) = PARTS.get(place) else { return write(event::OTHER, c"is one too many".as_ptr()) };
    // The end goes first, so that nobody sees half of it.
    end.store(header as usize + size, Ordering::Release);
    start.store(header as usize, Ordering::Release);
    write(event::LOADED, name);
}

fn contains(text: *const c_char, part: &[u8]) -> bool {
    // SAFETY: it is null, or a text of C.
    !text.is_null() && unsafe { CStr::from_ptr(text) }.to_bytes().windows(part.len()).any(|it| it == part)
}

/// Whether a call comes from the script, given where it returns to.
fn is_script(caller: usize) -> bool {
    let count = COUNT.load(Ordering::Acquire).min(MOST);
    PARTS[..count].iter().any(|[start, end]| {
        let start = start.load(Ordering::Acquire);
        start != 0 && (start..end.load(Ordering::Acquire)).contains(&caller)
    })
}

/// Adds a line to the log: a letter, a text and a zero.
fn write(event: u8, text: *const c_char) {
    let text = if text.is_null() {
        c""
    } else {
        // SAFETY: it is what somebody gave to a function that expects a text of C.
        unsafe { CStr::from_ptr(text) }
    };
    let text = text.to_bytes_with_nul();
    let pieces =
        [Piece { start: (&raw const event).cast(), size: 1 }, Piece { start: text.as_ptr().cast(), size: text.len() }];
    write_together(&pieces);
}

/// Adds something to the log in one go, and the system keeps it together. If there is no room for it, the log loses its
/// beginning, because nobody could tell that something is not there.
fn write_together(pieces: &[Piece]) {
    let log = LOG.load(Ordering::Relaxed);
    let size: usize = pieces.iter().map(|it| it.size).sum();
    // SAFETY: all of them are there until it returns, and the file is ours.
    unsafe {
        if log >= 0 && writev(log, pieces.as_ptr(), pieces.len() as c_int) != size as isize {
            ftruncate(log, 0);
        }
    }
}

/// Runs something without changing what the caller will find in `errno`.
fn quietly(work: impl FnOnce(c_int)) {
    // SAFETY: it is always a valid address, and it belongs to this thread.
    unsafe {
        let error = *__error();
        work(error);
        *__error() = error;
    }
}

/// Writes down that the script looked for a path, if it did.
fn looked_for(caller: usize, path: *const c_char, event: u8, was_found: bool) {
    const NO_ENTRY: c_int = 2;
    const INTERRUPTED: c_int = 4;
    const NOT_A_FOLDER: c_int = 20;
    const TOO_LONG: c_int = 63;
    if is_script(caller) && !script::goes_on(caller) {
        quietly(|error| match error {
            _ if was_found => write(event, path),
            NO_ENTRY | NOT_A_FOLDER => write(event::ABSENT, path),
            // It will try again.
            INTERRUPTED => {}
            // This is about the name, which says the same everywhere.
            TOO_LONG => {}
            _ => {
                write(event::OTHER, c"cannot look at a file".as_ptr());
            }
        });
    }
}

/// The same for functions that look inside a folder that is open.
fn looked_inside(caller: usize, folder: c_int, path: *const c_char, event: u8, was_found: bool) {
    // SAFETY: whoever calls gave us a path.
    if folder == HERE || unsafe { *path } == b'/' as c_char {
        looked_for(caller, path, event, was_found);
    } else {
        script::inside(folder, path, |path| looked_for(caller, path, event, was_found));
    }
}

/// Writes down that the script did something that we cannot follow, if it did.
fn did(caller: usize, what: &CStr) {
    if is_script(caller) {
        quietly(|_| write(event::OTHER, what.as_ptr()));
    }
}

/// Whether somebody only reads a file that is there.
fn only_reads(flags: c_int) -> bool {
    const HOW: c_int = 3;
    flags & (HOW | CREATES | EMPTIES) == 0
}

const CREATES: c_int = 0x200;
/// The system does this too for somebody who only wants to read.
const EMPTIES: c_int = 0x400;

unsafe extern "C" fn our_open(path: *const c_char, flags: c_int, caller: usize, mut more: ...) -> c_int {
    // SAFETY: the call goes on as it came. The mode is only there if it can create a file.
    let file =
        unsafe { if flags & CREATES == 0 { open(path, flags) } else { open(path, flags, more.next_arg::<c_int>()) } };
    match only_reads(flags) {
        true => looked_for(caller, path, event::READ, file >= 0),
        false => script::writes(caller, HERE, path),
    }
    file
}

unsafe extern "C" fn our_openat(
    folder: c_int,
    path: *const c_char,
    flags: c_int,
    caller: usize,
    mut more: ...
) -> c_int {
    // SAFETY: as in `our_open`.
    let file = unsafe {
        if flags & CREATES == 0 {
            openat(folder, path, flags)
        } else {
            openat(folder, path, flags, more.next_arg::<c_int>())
        }
    };
    match only_reads(flags) {
        true => looked_inside(caller, folder, path, event::READ, file >= 0),
        false => script::writes(caller, folder, path),
    }
    file
}

unsafe extern "C" fn our_stat(path: *const c_char, found: *mut c_void, caller: usize) -> c_int {
    // SAFETY: the call goes on as it came, here and in all the functions below.
    let result = unsafe { stat(path, found) };
    looked_for(caller, path, event::EXISTS, result == 0);
    result
}

unsafe extern "C" fn our_lstat(path: *const c_char, found: *mut c_void, caller: usize) -> c_int {
    // SAFETY: see `our_stat`.
    let result = unsafe { lstat(path, found) };
    looked_for(caller, path, event::FOLLOWED, result == 0);
    result
}

unsafe extern "C" fn our_fstatat(
    folder: c_int,
    path: *const c_char,
    found: *mut c_void,
    flags: c_int,
    caller: usize,
) -> c_int {
    const NOT_FURTHER: c_int = 0x20;
    // SAFETY: see `our_stat`.
    let result = unsafe { fstatat(folder, path, found, flags) };
    let event = if flags & NOT_FURTHER == 0 { event::EXISTS } else { event::FOLLOWED };
    looked_inside(caller, folder, path, event, result == 0);
    result
}

unsafe extern "C" fn our_access(path: *const c_char, mode: c_int, caller: usize) -> c_int {
    // SAFETY: see `our_stat`.
    let result = unsafe { access(path, mode) };
    looked_for(caller, path, event::EXISTS, result == 0);
    result
}

unsafe extern "C" fn our_faccessat(
    folder: c_int,
    path: *const c_char,
    mode: c_int,
    flags: c_int,
    caller: usize,
) -> c_int {
    // SAFETY: see `our_stat`.
    let result = unsafe { faccessat(folder, path, mode, flags) };
    looked_inside(caller, folder, path, event::EXISTS, result == 0);
    result
}

unsafe extern "C" fn our_opendir(path: *const c_char, caller: usize) -> *mut c_void {
    // SAFETY: see `our_stat`.
    let folder = unsafe { opendir(path) };
    looked_for(caller, path, event::LISTED, !folder.is_null());
    folder
}

unsafe extern "C" fn our_fopen(path: *const c_char, mode: *const c_char, caller: usize) -> *mut c_void {
    // SAFETY: see `our_stat`.
    let (file, how) = unsafe { (fopen(path, mode), CStr::from_ptr(mode).to_bytes()) };
    match how.starts_with(b"r") && !how.contains(&b'+') {
        true => looked_for(caller, path, event::READ, !file.is_null()),
        false => script::writes(caller, HERE, path),
    }
    file
}

unsafe extern "C" fn our_readlink(path: *const c_char, target: *mut c_char, size: usize, caller: usize) -> isize {
    const NOT_A_LINK: c_int = 22;
    // SAFETY: see `our_stat`.
    let result = unsafe { readlink(path, target, size) };
    // SAFETY: it is always a valid address.
    let is_there = result >= 0 || unsafe { *__error() } == NOT_A_LINK;
    looked_for(caller, path, event::FOLLOWED, is_there);
    result
}

unsafe extern "C" fn our_realpath(path: *const c_char, found: *mut c_char, caller: usize) -> *mut c_char {
    // SAFETY: see `our_stat`.
    let result = unsafe { realpath(path, found) };
    looked_for(caller, path, event::FOLLOWED, !result.is_null());
    result
}

unsafe extern "C" fn our_chdir(path: *const c_char, caller: usize) -> c_int {
    // The copy of a script goes where the next program has to be, and that one says where it is.
    if !script::is_copy() {
        did(caller, c"goes to another folder");
    }
    // SAFETY: see `our_stat`.
    unsafe { chdir(path) }
}

unsafe extern "C" fn our_fclonefileat(
    from: c_int,
    folder: c_int,
    to: *const c_char,
    flags: c_int,
    caller: usize,
) -> c_int {
    script::writes(caller, folder, to);
    // SAFETY: see `our_stat`.
    unsafe { fclonefileat(from, folder, to, flags) }
}

unsafe extern "C" fn our_getenv(name: *const c_char, caller: usize) -> *mut c_char {
    if is_script(caller) {
        quietly(|_| write(event::VARIABLE, name));
    }
    // SAFETY: see `our_stat`.
    unsafe { getenv(name) }
}

unsafe extern "C" fn our_environ(caller: usize, stack: *const usize) -> *mut c_void {
    if !script::is_known_to_ask(caller, stack) {
        did(caller, c"looks at all the variables");
    }
    // SAFETY: see `our_stat`.
    unsafe { _NSGetEnviron() }
}

/// It would hear where Cargo builds.
unsafe extern "C" fn our_argv(caller: usize) -> *mut c_void {
    did(caller, c"looks at how its program was started");
    // SAFETY: see `our_stat`.
    unsafe { _NSGetArgv() }
}

unsafe extern "C" fn our_fork(_: usize) -> c_int {
    // SAFETY: see `our_stat`.
    script::copy(|| unsafe { fork() })
}

unsafe extern "C" fn our_posix_spawn(
    id: *mut c_int,
    file: *const c_char,
    actions: *const c_void,
    attributes: *const c_void,
    words: *const *const c_char,
    variables: *const c_void,
    caller: usize,
) -> c_int {
    // SAFETY: see `our_stat`.
    let start = |variables| unsafe { posix_spawn(id, file, actions, attributes, words, variables) };
    script::starts(caller, file, words, variables, start)
}

unsafe extern "C" fn our_posix_spawnp(
    id: *mut c_int,
    file: *const c_char,
    actions: *const c_void,
    attributes: *const c_void,
    words: *const *const c_char,
    variables: *const c_void,
    caller: usize,
) -> c_int {
    // SAFETY: see `our_stat`.
    let start = |variables| unsafe { posix_spawnp(id, file, actions, attributes, words, variables) };
    script::starts(caller, file, words, variables, start)
}

unsafe extern "C" fn our_connect(socket: c_int, address: *const c_void, size: u32, caller: usize) -> c_int {
    did(caller, c"uses the network");
    // SAFETY: see `our_stat`.
    unsafe { connect(socket, address, size) }
}

const ASKS_FOR_THE_TIME: &CStr = c"asks for the time";

unsafe extern "C" fn our_clock_gettime(clock: c_int, found: *mut c_void, caller: usize) -> c_int {
    /// The one that people use. The others only say how long something took.
    const OF_THE_WALL: c_int = 0;
    if clock == OF_THE_WALL {
        did(caller, ASKS_FOR_THE_TIME);
    }
    // SAFETY: see `our_stat`.
    unsafe { clock_gettime(clock, found) }
}

unsafe extern "C" fn our_gettimeofday(found: *mut c_void, zone: *mut c_void, caller: usize) -> c_int {
    did(caller, ASKS_FOR_THE_TIME);
    // SAFETY: see `our_stat`.
    unsafe { gettimeofday(found, zone) }
}

unsafe extern "C" fn our_time(found: *mut c_void, caller: usize) -> isize {
    did(caller, ASKS_FOR_THE_TIME);
    // SAFETY: see `our_stat`.
    unsafe { time(found) }
}

/// Our function in the place of another. The system reads a list of these.
#[repr(C)]
struct Replacement {
    ours: unsafe extern "C" fn(),
    theirs: *const c_void,
}

// SAFETY: they are addresses of functions, and nobody writes in them.
unsafe impl Sync for Replacement {}

/// Puts each function in the place of another one. It gets one more argument than whoever calls it gave, in
/// the register that comes after them: where the call returns to. That says who calls. And if we ask for it, one more
/// with the stack of whoever calls.
macro_rules! replace {
    ($($theirs:ident with $ours:ident and caller in $register:literal $(and stack in $stack:literal)?;)*) => {
        #[used]
        #[unsafe(link_section = "__DATA,__interpose")]
        static REPLACEMENTS: [Replacement; [$($register),*].len()] = [$(Replacement {
            ours: {
                #[unsafe(naked)]
                unsafe extern "C" fn enter() {
                    naked_asm!(concat!("mov ", $register, ", x30"), $(concat!("mov ", $stack, ", x29"),)? "b {}", sym $ours)
                }
                enter
            },
            theirs: $theirs as *const c_void,
        }),*];
    };
}

replace! {
    open with our_open and caller in "x2";
    openat with our_openat and caller in "x3";
    stat with our_stat and caller in "x2";
    lstat with our_lstat and caller in "x2";
    fstatat with our_fstatat and caller in "x4";
    access with our_access and caller in "x2";
    faccessat with our_faccessat and caller in "x4";
    opendir with our_opendir and caller in "x1";
    fopen with our_fopen and caller in "x2";
    readlink with our_readlink and caller in "x3";
    realpath with our_realpath and caller in "x2";
    chdir with our_chdir and caller in "x1";
    fclonefileat with our_fclonefileat and caller in "x4";
    getenv with our_getenv and caller in "x1";
    _NSGetEnviron with our_environ and caller in "x0" and stack in "x1";
    _NSGetArgv with our_argv and caller in "x0";
    fork with our_fork and caller in "x0";
    posix_spawn with our_posix_spawn and caller in "x6";
    posix_spawnp with our_posix_spawnp and caller in "x6";
    connect with our_connect and caller in "x3";
    clock_gettime with our_clock_gettime and caller in "x2";
    gettimeofday with our_gettimeofday and caller in "x2";
    time with our_time and caller in "x1";
}

mod script;

/// Nothing here panics, but the language wants an answer. A program that ends like this can run again without us, and one
/// that never ends cannot.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it ends the program, whatever there is in memory.
    unsafe { abort() }
}
