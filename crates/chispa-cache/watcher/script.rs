//! What we write down of build scripts, besides what they look at: where they write, and which programs they start.
//!
//! Most of those programs belong to the system, which does not let us into them. So what a script tells a program is
//! all that anybody will know of what that one does. A few others let us in, and then this is in them too.

use core::ffi::{CStr, c_char, c_int, c_void};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use core::{ptr, slice};

use crate::{
    __error, _NSGetEnviron, Found, HERE, INSERTED, LOG, LOG_VARIABLE, Piece, Replacement, access, contains, did,
    dladdr, event, getenv, is_script, looked_for, looked_inside, naked_asm, open, quietly, stat, unsetenv, write,
    write_together,
};

#[path = "silent.rs"]
mod silent;

use silent::silent;

/// The variable with what has a C compiler write down which files it includes: another variable, and its value.
const REPORT_VARIABLE: &CStr = c"CHISPA_WATCHER_REPORT";
/// The same with what one that makes an object adds to its words.
const WORDS_VARIABLE: &CStr = c"CHISPA_WATCHER_WORDS";
/// With this a person can change the words of a C compiler.
const THEIR_WORDS: &CStr = c"CCC_OVERRIDE_OPTIONS";

/// What only a script has to say. The other side knows these letters too (`script/log.rs`).
mod said {
    /// A place where it writes.
    pub const WROTE: u8 = b'd';
    /// Where a link leads that it makes. The place of the link comes right before.
    pub const LEADS: u8 = b'i';
    /// A program that it starts. What belongs to that start comes right after it.
    pub const STARTED: u8 = b's';
    /// Where that program is, if there is one.
    pub const FOUND: u8 = b'n';
    /// The folder where the program starts, if it is another one.
    pub const THERE: u8 = b't';
    /// One of the words that the program gets.
    pub const WORD: u8 = b'o';
    /// A variable that the program gets from the script, and not from whoever started the script.
    pub const GIVEN: u8 = b'g';
    /// One of those that choose Apple's tools, if the program does not get it.
    pub const WITHOUT: u8 = b'z';
    /// One of those words, if it is a file in which a C compiler finds nothing but what it writes down.
    pub const PLAIN: u8 = b'y';
    /// The crate `cc` has a copy of all the variables.
    pub const COPIED: u8 = b'k';
}

/// The C compilers of the system, which can say what they include.
const COMPILERS: [&[u8]; 6] = [b"cc", b"c++", b"clang", b"clang++", b"g++", b"gcc"];
/// Programs that we go into.
const OPEN: [&[u8]; 2] = [b"pkg-config", b"pkgconf"];
/// The variables that choose among Apple's tools. The other side knows which ones the script has.
const CHOOSE: [&CStr; 2] = [c"DEVELOPER_DIR", c"SDKROOT"];
/// The variables that say which language somebody speaks, and where the system has what it knows of languages.
const LANGUAGE: [&CStr; 9] = [
    c"LANG",
    c"LC_ALL",
    c"LC_COLLATE",
    c"LC_CTYPE",
    c"LC_MESSAGES",
    c"LC_MONETARY",
    c"LC_NUMERIC",
    c"LC_TIME",
    c"PATH_LOCALE",
];

/// No path is longer for the system.
const LONGEST: usize = 1024;
/// More variables than anybody has, and more pieces than the system writes in one go.
const MOST: usize = 1024;

/// What functions give when they fail.
const FAILED: c_int = -1;

/// Whether this is the copy that a script makes of itself, to become another program.
static IS_COPY: AtomicBool = AtomicBool::new(false);
/// What the variable with the report says.
static REPORT: AtomicPtr<c_char> = AtomicPtr::new(ptr::null_mut());
/// What the one with more words says, if there is one.
static WORDS: AtomicPtr<c_char> = AtomicPtr::new(ptr::null_mut());
/// The variables with which we got in here, names included.
static WAY_IN: [AtomicPtr<c_char>; 2] = [const { AtomicPtr::new(ptr::null_mut()) }; 2];
/// The variables of the script when it started.
static VARIABLES: AtomicPtr<*const c_char> = AtomicPtr::new(ptr::null_mut());
/// A number that says how `PATH` was then. The system writes some variables again where they are.
static PATH: AtomicU64 = AtomicU64::new(0);

#[link(name = "System")]
unsafe extern "C" {
    fn chmod(path: *const c_char, mode: u16) -> c_int;
    fn close(file: c_int) -> c_int;
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dup2(from: c_int, to: c_int) -> c_int;
    fn execvp(file: *const c_char, words: *const *const c_char) -> c_int;
    fn fchmod(file: c_int, mode: u16) -> c_int;
    fn fcopyfile(from: c_int, to: c_int, state: *mut c_void, how: u32) -> c_int;
    fn linkat(from: c_int, old: *const c_char, to: c_int, new: *const c_char, flags: c_int) -> c_int;
    fn mkdir(path: *const c_char, mode: u16) -> c_int;
    fn newlocale(parts: c_int, name: *const c_char, before: *mut c_void) -> *mut c_void;
    fn rename(old: *const c_char, new: *const c_char) -> c_int;
    fn rmdir(path: *const c_char) -> c_int;
    fn symlink(to: *const c_char, link: *const c_char) -> c_int;
    fn unlink(path: *const c_char) -> c_int;
    fn unlinkat(folder: c_int, path: *const c_char, flags: c_int) -> c_int;

    // Programs in C have these two, and Rust has others.
    #[link_name = "fopen$DARWIN_EXTSN"]
    fn newer_fopen(path: *const c_char, mode: *const c_char) -> *mut c_void;
    fn readlinkat(folder: c_int, path: *const c_char, target: *mut c_char, size: usize) -> isize;

    fn fcntl(file: c_int, command: c_int, ...) -> c_int;
    fn getcwd(path: *mut c_char, size: usize) -> *mut c_char;
    fn lseek(file: c_int, offset: i64, from: c_int) -> i64;
    fn mmap(place: *mut c_void, size: usize, use_of: c_int, how: c_int, file: c_int, offset: i64) -> *mut c_void;
    fn munmap(place: *mut c_void, size: usize) -> c_int;
}

/// Looks at how we got in. The variables go away after this, but their texts stay where they are.
pub(crate) fn remember_way() {
    for (name, place) in [INSERTED, LOG_VARIABLE].into_iter().zip(&WAY_IN) {
        // SAFETY: the name is a text of C. The system keeps every value right after its name and a sign, all in one
        // text.
        unsafe {
            let value = getenv(name.as_ptr());
            if !value.is_null() {
                place.store(value.sub(name.count_bytes() + 1), Ordering::Relaxed);
            }
        }
    }
}

/// Looks at how everything is before the script does anything.
pub(crate) fn start() {
    for (name, place) in [(REPORT_VARIABLE, &REPORT), (WORDS_VARIABLE, &WORDS)] {
        // SAFETY: the name is a text of C, and nobody else is running yet.
        unsafe {
            place.store(getenv(name.as_ptr()), Ordering::Relaxed);
            unsetenv(name.as_ptr());
        }
    }
    let variables = variables();
    VARIABLES.store(variables.cast_mut(), Ordering::Relaxed);
    if let Some(path) = each(variables).find_map(path) {
        PATH.store(sum(path), Ordering::Relaxed);
    }
}

/// All the variables as they are now.
fn variables() -> *const *const c_char {
    // SAFETY: the system always says where the list is.
    unsafe { *_NSGetEnviron().cast::<*const *const c_char>() }
}

/// The texts of a list that ends with a null one.
fn each(list: *const *const c_char) -> impl Iterator<Item = *const c_char> {
    let mut next = list;
    core::iter::from_fn(move || {
        // SAFETY: we never go beyond the null one, so this is in the list, and what comes after a text is too.
        unsafe {
            let text = *next;
            next = next.add(usize::from(!text.is_null()));
            (!text.is_null()).then_some(text)
        }
    })
}

fn bytes<'a>(text: *const c_char) -> &'a [u8] {
    // SAFETY: whoever calls a function of the system gave it, and it is there until that one returns.
    unsafe { CStr::from_ptr(text) }.to_bytes()
}

/// The value of a variable, if it is `PATH`.
fn path<'a>(variable: *const c_char) -> Option<&'a [u8]> {
    value(variable, c"PATH")
}

/// The value of a variable, if it has that name.
fn value<'a>(variable: *const c_char, name: &CStr) -> Option<&'a [u8]> {
    bytes(variable).strip_prefix(name.to_bytes())?.strip_prefix(b"=")
}

/// A number that is another one if the text is.
fn sum(text: &[u8]) -> u64 {
    text.iter().fold(0xcbf2_9ce4_8422_2325, |sum, it| (sum ^ u64::from(*it)).wrapping_mul(0x100_0000_01b3))
}

/// Whether the script got a variable with this value when it started.
fn is_from_before(variable: *const c_char) -> bool {
    let is_same = |it: *const c_char| it == variable || bytes(it) == bytes(variable);
    match path(variable) {
        Some(path) => sum(path) == PATH.load(Ordering::Relaxed),
        None => each(VARIABLES.load(Ordering::Relaxed)).any(is_same),
    }
}

/// Writes down that a script writes in a place.
pub(crate) fn writes(caller: usize, folder: c_int, path: *const c_char) {
    if is_script(caller) && !goes_on(caller) {
        inside(folder, path, |path| quietly(|_| write(said::WROTE, path)));
    }
}

/// Some close everything that is open, also what they have not opened, and then our log is over. The next file that
/// they open can have its number, and nothing of ours may end up there.
fn closes(file: c_int) {
    if file == LOG.load(Ordering::Relaxed) {
        write(event::OTHER, c"closes files that are not its own".as_ptr());
        LOG.store(FAILED, Ordering::Relaxed);
    }
}

/// Writes down that a script changes a file that is open. To say who may read it, it is enough to have opened it to
/// read.
fn changes(caller: usize, file: c_int) {
    writes(caller, file, c"".as_ptr());
}

/// Finds out the path of something that is in an open folder, or of the folder itself if there is no name.
pub(crate) fn inside(folder: c_int, path: *const c_char, then: impl FnOnce(*const c_char)) {
    const PATH_OF: c_int = 50;
    let name = bytes(path);
    if folder == HERE || name.starts_with(b"/") {
        return then(path);
    }
    let mut whole = [0; 2 * LONGEST];
    let mut is_known = false;
    // SAFETY: there is room for any path, and it is a text of C.
    quietly(|_| is_known = unsafe { fcntl(folder, PATH_OF, whole.as_mut_ptr()) } != FAILED);
    let end = whole.iter().position(|it| *it == 0).unwrap_or(whole.len());
    // One more for the zero at the end, which is there already.
    match whole.get_mut(end..end + name.len() + 2) {
        Some([slash, rest @ ..]) if is_known => {
            *slash = if name.is_empty() { 0 } else { b'/' as c_char };
            rest.iter_mut().zip(name).for_each(|(to, from)| *to = *from as c_char);
            then(whole.as_ptr());
        }
        _ => write(event::OTHER, c"works in an open folder without a name".as_ptr()),
    }
}

/// Has a script make a copy of itself. The copy is still the script, until it becomes another program.
pub(crate) fn copy(fork: impl FnOnce() -> c_int) -> c_int {
    let id = fork();
    if id == 0 {
        IS_COPY.store(true, Ordering::Relaxed);
    }
    id
}

pub(crate) fn is_copy() -> bool {
    IS_COPY.load(Ordering::Relaxed)
}

/// Whether a copy does more than to become another program, and writes that down. It can be in another folder, and
/// there a path does not mean the same.
pub(crate) fn goes_on(caller: usize) -> bool {
    if is_copy() {
        did(caller, c"goes on in a copy of itself");
    }
    is_copy()
}

/// Writes down a program with all that it gets, and starts it. It goes to the log in one go, because several threads
/// can do this at once.
pub(crate) fn starts<T>(
    caller: usize,
    file: *const c_char,
    words: *const *const c_char,
    given: *const c_void,
    start: impl FnOnce(*const c_void) -> T,
) -> T {
    // To look for a program, the system calls its own functions.
    if !is_script(caller) {
        return start(given);
    }
    let variables = if given.is_null() { variables() } else { given.cast() };
    let (mut place, mut folder) = ([0; LONGEST], [0; LONGEST]);
    let mut line = Line::new();
    line.add(&said::STARTED, file);
    if finds(file, &mut place) {
        line.add(&said::FOUND, place.as_ptr());
    }
    // SAFETY: there is room for that many bytes.
    if is_copy() && unsafe { !getcwd(folder.as_mut_ptr(), LONGEST).is_null() } {
        line.add(&said::THERE, folder.as_ptr());
    }
    // The first word is its name again.
    each(words).skip(1).for_each(|it| line.add(&said::WORD, it));
    each(variables).filter(|it| !is_from_before(*it)).for_each(|it| line.add(&said::GIVEN, it));
    let is_missing = |name: &&&CStr| !each(variables).any(|it| value(it, name).is_some());
    CHOOSE.iter().filter(is_missing).for_each(|it| line.add(&said::WITHOUT, it.as_ptr()));
    let name = bytes(file).rsplit(|it| *it == b'/').next().unwrap_or_default();
    let is_compiler = COMPILERS.contains(&name);
    each(words).skip(1).filter(|_| is_compiler).for_each(|it| quietly(|_| looks_into(it, &mut line)));
    quietly(|_| line.write());
    let mut places = [ptr::null(); MOST];
    let variables = match name {
        _ if is_compiler => {
            let ours = [c"CC_PRINT_HEADERS=1".as_ptr(), kept(&REPORT), more_words(words, variables)];
            with(ours, variables, &mut places)
        }
        _ if OPEN.contains(&name) => with([kept(&WAY_IN[0]), kept(&WAY_IN[1])], variables, &mut places),
        _ => variables,
    };
    start(variables.cast())
}

/// Looks into a file that a C compiler is going to read. The script can take it away before anybody else sees it.
fn looks_into(word: *const c_char, line: &mut Line) {
    whole(word, |text| match silent(text) {
        Some(more) => write(event::OTHER, more.as_ptr()),
        None => line.add(&said::PLAIN, word),
    });
}

/// Shows somebody a whole file, if it is one. We have no memory for it, so the system lends us some.
fn whole(path: *const c_char, show: impl FnOnce(&[u8])) {
    const TO_READ: c_int = 0;
    const THE_END: c_int = 2;
    const READABLE: c_int = 1;
    const ONLY_FOR_US: c_int = 2;
    if !is_file(path) {
        return;
    }
    // SAFETY: the path is a text of C. The memory is as long as the file, and nobody has it after we give it back.
    unsafe {
        let file = open(path, TO_READ);
        let size = lseek(file, 0, THE_END);
        let place = mmap(ptr::null_mut(), size as usize, READABLE, ONLY_FOR_US, file, 0);
        close(file);
        // There is no memory for an empty file.
        if size == 0 {
            show(&[]);
        } else if place.addr() != usize::MAX {
            show(slice::from_raw_parts(place.cast(), size as usize));
            munmap(place, size as usize);
        }
    }
}

/// Looks for a program as the system does, and says where it is. A little later it can be another one, but nobody else
/// is closer to the moment in which it starts.
fn finds(file: *const c_char, place: &mut [c_char; LONGEST]) -> bool {
    /// Where the system looks if nobody says it.
    const USUAL: &CStr = c"/usr/bin:/bin";
    let file = bytes(file);
    if file.contains(&b'/') {
        return is_program([file, b"", b""], place);
    }
    // SAFETY: the name is a text of C.
    let path = unsafe { getenv(c"PATH".as_ptr()) };
    let path = if path.is_null() { USUAL.as_ptr() } else { path };
    bytes(path).split(|it| *it == b':').any(|folder| is_program([folder, b"/", file], place))
}

/// Whether there is a program where the parts of a path say, which end up together in `place`.
fn is_program(parts: [&[u8]; 3], place: &mut [c_char; LONGEST]) -> bool {
    const TO_RUN: c_int = 1;
    if parts.iter().map(|it| it.len()).sum::<usize>() >= LONGEST {
        return false;
    }
    let bytes = parts.into_iter().flatten().chain([&0]);
    place.iter_mut().zip(bytes).for_each(|(to, from)| *to = *from as c_char);
    let mut is_one = false;
    // SAFETY: the path is a text of C.
    quietly(|_| is_one = is_file(place.as_ptr()) && unsafe { access(place.as_ptr(), TO_RUN) } == 0);
    is_one
}

fn is_file(path: *const c_char) -> bool {
    const KIND: u32 = 0o17_0000;
    const FILE: u32 = 0o10_0000;
    // What the system says of a file. The second number has the kind.
    let mut found = [0_u32; 36];
    // SAFETY: the path is a text of C, and there is room for all that the system says.
    unsafe { stat(path, found.as_mut_ptr().cast()) == 0 && found[1] & KIND == FILE }
}

fn kept(text: &AtomicPtr<c_char>) -> *const c_char {
    text.load(Ordering::Relaxed)
}

/// The variable with which a C compiler gets more words, or a null one. Only what makes an object has a use for them:
/// when it links, the compiler complains, and scripts go by that. If somebody has changed its words already, that is
/// not ours.
fn more_words(words: *const *const c_char, variables: *const *const c_char) -> *const c_char {
    let makes_an_object = each(words).any(|it| bytes(it) == b"-c");
    let is_free = !each(variables).any(|it| value(it, THEIR_WORDS).is_some());
    if makes_an_object && is_free { kept(&WORDS) } else { ptr::null() }
}

/// Some variables of ours, without the null ones, and those of a program, in one list.
fn with<const N: usize>(
    ours: [*const c_char; N],
    theirs: *const *const c_char,
    place: &mut [*const c_char; MOST],
) -> *const *const c_char {
    let mut places = place.iter_mut();
    let ours = ours.into_iter().filter(|it| !it.is_null());
    ours.chain(each(theirs)).zip(&mut places).for_each(|(variable, place)| *place = variable);
    // The last one stays null, because that is where the list ends.
    if places.next().is_some() {
        return place.as_ptr();
    }
    write(event::OTHER, c"gives a program too many variables".as_ptr());
    theirs
}

/// Several texts that go to the log together.
struct Line {
    pieces: [Piece; MOST],
    count: usize,
}

impl Line {
    fn new() -> Self {
        Self { pieces: [const { Piece { start: ptr::null(), size: 0 } }; MOST], count: 0 }
    }

    fn add(&mut self, event: &'static u8, text: *const c_char) {
        let event = Piece { start: ptr::from_ref(event).cast(), size: 1 };
        let text = Piece { start: text.cast(), size: bytes(text).len() + 1 };
        if let Some(places) = self.pieces.get_mut(self.count..self.count + 2) {
            places.iter_mut().zip([event, text]).for_each(|(place, piece)| *place = piece);
        }
        self.count += 2;
    }

    fn write(&self) {
        match self.pieces.get(..self.count) {
            Some(pieces) => write_together(pieces),
            None => write(event::OTHER, c"tells a program too much".as_ptr()),
        }
    }
}

/// Whether we know why somebody asks for all the variables, given where the call returns to and the stack there. The
/// first function that is not on the way there tells.
///
/// The standard library does it to give them to a program, and then the start of that one says what it gets. The crate
/// `cc` looks for a few of them in a copy, and gives it to its compilers. We write that down.
pub(crate) fn is_known_to_ask(caller: usize, stack: *const usize) -> bool {
    let (mut address, mut stack) = (caller, stack);
    for _ in 0..8 {
        let mut found = Found { library: ptr::null(), start: ptr::null(), name: ptr::null(), address: ptr::null() };
        // SAFETY: it only looks at the address, and writes in `found`.
        unsafe { dladdr(address as *const c_void, &mut found) };
        let is = |part: &[u8]| contains(found.name, part);
        if is(b"3std3sys") && is(b"7process") {
            return true;
        }
        if is_of_cc(found.name) {
            quietly(|_| write(said::COPIED, c"".as_ptr()));
            return true;
        }
        let is_about_variables = is(b"3std3env") || (is(b"3std3sys") && is(b"7environ"));
        // Whatever is done only once goes through these.
        let is_on_the_way = is_about_variables || is(b"4sync4once");
        if !is_on_the_way || stack.is_null() {
            return false;
        }
        // SAFETY: on this system every function leaves these two there: the stack of its caller, and where it returns
        // to.
        unsafe { (stack, address) = (*stack as *const usize, *stack.add(1)) };
    }
    false
}

/// Whether a function belongs to the crate `cc`, or is there only for it.
///
/// That one takes its copy only once, and has the standard library see to that. If it is optimized, what takes the copy
/// becomes part of the function there that does something once. The names that newer versions of Rust give say for
/// which type of `cc` that is. The older ones do not, and then a function of `cc` is the first one behind those.
fn is_of_cc(name: *const c_char) -> bool {
    let is = |part: &[u8]| contains(name, part);
    is(b"2cc9build_env") || (is(b"2cc") && is(b"9build_env11EnvSnapshot")) || is(b"_ZN2cc")
}

unsafe extern "C" fn our_execvp(file: *const c_char, words: *const *const c_char, caller: usize) -> c_int {
    // SAFETY: there always is a list.
    let variables = unsafe { *_NSGetEnviron().cast::<*const c_void>() };
    starts(caller, file, words, variables, |variables| {
        // SAFETY: the program gets the variables that are there. If it does not start, they are again as they were.
        unsafe {
            let place = _NSGetEnviron().cast::<*const c_void>();
            let before = place.replace(variables);
            let result = execvp(file, words);
            *place = before;
            result
        }
    })
}

unsafe extern "C" fn our_dlsym(library: *mut c_void, name: *const c_char, caller: usize) -> *mut c_void {
    /// To start a program in another folder. Without this one the standard library makes a copy of the script, which
    /// goes there by itself, and then we see where.
    const ELSEWHERE: &[u8] = b"posix_spawn_file_actions_addchdir";
    if is_script(caller) && contains(name, ELSEWHERE) {
        return ptr::null_mut();
    }
    did(caller, c"asks for a function by its name");
    // SAFETY: the call goes on as it came, here and in all the functions below.
    unsafe { dlsym(library, name) }
}

unsafe extern "C" fn our_dlopen(path: *const c_char, mode: c_int, caller: usize) -> *mut c_void {
    did(caller, c"loads a library");
    // SAFETY: see `our_dlsym`.
    unsafe { dlopen(path, mode) }
}

unsafe extern "C" fn our_newer_fopen(path: *const c_char, mode: *const c_char, caller: usize) -> *mut c_void {
    // SAFETY: see `our_dlsym`.
    let file = unsafe { newer_fopen(path, mode) };
    match bytes(mode) {
        how if how.starts_with(b"r") && !how.contains(&b'+') => {
            looked_for(caller, path, event::READ, !file.is_null());
        }
        _ => writes(caller, HERE, path),
    }
    file
}

unsafe extern "C" fn our_readlinkat(
    folder: c_int,
    path: *const c_char,
    target: *mut c_char,
    size: usize,
    caller: usize,
) -> isize {
    // SAFETY: see `our_dlsym`.
    let result = unsafe { readlinkat(folder, path, target, size) };
    // Whatever is there, how it is now counts.
    looked_inside(caller, folder, path, event::FOLLOWED, true);
    result
}

unsafe extern "C" fn our_chmod(path: *const c_char, mode: u16, caller: usize) -> c_int {
    writes(caller, HERE, path);
    // SAFETY: see `our_dlsym`.
    unsafe { chmod(path, mode) }
}

unsafe extern "C" fn our_fchmod(file: c_int, mode: u16, caller: usize) -> c_int {
    changes(caller, file);
    // SAFETY: see `our_dlsym`.
    unsafe { fchmod(file, mode) }
}

unsafe extern "C" fn our_fcopyfile(from: c_int, to: c_int, state: *mut c_void, how: u32, caller: usize) -> c_int {
    changes(caller, to);
    // SAFETY: see `our_dlsym`.
    unsafe { fcopyfile(from, to, state, how) }
}

unsafe extern "C" fn our_close(file: c_int, _: usize) -> c_int {
    closes(file);
    // SAFETY: see `our_dlsym`.
    unsafe { close(file) }
}

unsafe extern "C" fn our_dup2(from: c_int, to: c_int, _: usize) -> c_int {
    closes(to);
    // SAFETY: see `our_dlsym`.
    unsafe { dup2(from, to) }
}

unsafe extern "C" fn our_linkat(
    from: c_int,
    old: *const c_char,
    to: c_int,
    new: *const c_char,
    flags: c_int,
    caller: usize,
) -> c_int {
    // Whoever writes in one of the two later writes in the other.
    writes(caller, from, old);
    writes(caller, to, new);
    // SAFETY: see `our_dlsym`.
    unsafe { linkat(from, old, to, new, flags) }
}

unsafe extern "C" fn our_mkdir(path: *const c_char, mode: u16, caller: usize) -> c_int {
    const EXISTS: c_int = 17;
    // SAFETY: see `our_dlsym`. And there is always a place for the error.
    let (result, error) = unsafe { (mkdir(path, mode), *__error()) };
    if result == FAILED && error == EXISTS {
        looked_for(caller, path, event::EXISTS, true);
    } else {
        writes(caller, HERE, path);
    }
    result
}

unsafe extern "C" fn our_newlocale(
    parts: c_int,
    name: *const c_char,
    before: *mut c_void,
    caller: usize,
) -> *mut c_void {
    // The system looks at these by itself, and then it does not call us.
    if is_script(caller) {
        quietly(|_| LANGUAGE.iter().for_each(|it| write(event::VARIABLE, it.as_ptr())));
    }
    // SAFETY: see `our_dlsym`.
    unsafe { newlocale(parts, name, before) }
}

unsafe extern "C" fn our_rename(old: *const c_char, new: *const c_char, caller: usize) -> c_int {
    writes(caller, HERE, old);
    writes(caller, HERE, new);
    // SAFETY: see `our_dlsym`.
    unsafe { rename(old, new) }
}

unsafe extern "C" fn our_rmdir(path: *const c_char, caller: usize) -> c_int {
    writes(caller, HERE, path);
    // SAFETY: see `our_dlsym`.
    unsafe { rmdir(path) }
}

unsafe extern "C" fn our_symlink(to: *const c_char, link: *const c_char, caller: usize) -> c_int {
    if is_script(caller) && !goes_on(caller) {
        let mut line = Line::new();
        line.add(&said::WROTE, link);
        line.add(&said::LEADS, to);
        quietly(|_| line.write());
    }
    // SAFETY: see `our_dlsym`.
    unsafe { symlink(to, link) }
}

unsafe extern "C" fn our_unlink(path: *const c_char, caller: usize) -> c_int {
    writes(caller, HERE, path);
    // SAFETY: see `our_dlsym`.
    unsafe { unlink(path) }
}

unsafe extern "C" fn our_unlinkat(folder: c_int, path: *const c_char, flags: c_int, caller: usize) -> c_int {
    writes(caller, folder, path);
    // SAFETY: see `our_dlsym`.
    unsafe { unlinkat(folder, path, flags) }
}

replace! {
    chmod with our_chmod and caller in "x2";
    close with our_close and caller in "x1";
    dlopen with our_dlopen and caller in "x2";
    dlsym with our_dlsym and caller in "x2";
    dup2 with our_dup2 and caller in "x2";
    execvp with our_execvp and caller in "x2";
    fchmod with our_fchmod and caller in "x2";
    fcopyfile with our_fcopyfile and caller in "x4";
    linkat with our_linkat and caller in "x5";
    mkdir with our_mkdir and caller in "x2";
    newer_fopen with our_newer_fopen and caller in "x2";
    newlocale with our_newlocale and caller in "x3";
    readlinkat with our_readlinkat and caller in "x4";
    rename with our_rename and caller in "x2";
    rmdir with our_rmdir and caller in "x1";
    symlink with our_symlink and caller in "x2";
    unlink with our_unlink and caller in "x1";
    unlinkat with our_unlinkat and caller in "x3";
}
