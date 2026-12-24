//! What a program does with files and folders.

use core::ffi::{CStr, c_int, c_void};
use core::mem::transmute;

use crate::shared::call::Call;
use crate::shared::line::{Event, detail};
use crate::shared::log;
use crate::shared::paths::{Asked, has_moved};
use crate::shared::system::{self, HERE, LONGEST, Status, error};

/// How to open a file.
pub mod open {
    use core::ffi::c_int;

    pub const WRITES_ONLY: c_int = 0x1;
    pub const READS_AND_WRITES: c_int = 0x2;
    pub const ACCESS: c_int = 0x3;
    pub const NOT_THROUGH_A_LINK: c_int = 0x100;
    pub const CREATES: c_int = 0x200;
    pub const EMPTIES: c_int = 0x400;
    pub const MUST_BE_NEW: c_int = 0x800;
    pub const THE_LINK_ITSELF: c_int = 0x20_0000;
    pub const WITHOUT_LINKS_ON_THE_WAY: c_int = 0x2000_0000;
}

/// For functions that can look at the link itself, or at the folder of a file.
const DO_NOT_FOLLOW: c_int = 0x20;
const REMOVE_A_FOLDER: c_int = 0x80;

/// For what we know before a file is opened: that there was nothing there.
const WAS_MISSING: usize = 1;

/// The path that a function gets in that place.
fn path(call: &Call, place: usize) -> Asked<'_> {
    Asked::new(HERE, call.text(place))
}

/// The same, with the open folder that comes right before.
fn path_in(call: &Call, place: usize) -> Asked<'_> {
    Asked::new(call.int(place - 1), call.text(place))
}

/// What somebody learns about a path when something does not work.
pub fn failed(call: &Call, path: Asked, detail: u8) {
    use error::*;
    let event = match call.error {
        // Somebody took a file for a folder. If not, it is what comes before it in the path that is not a folder.
        NOT_A_FOLDER if path.is_there() => Event::Measures,
        NOT_A_FOLDER if detail & detail::ITS_FOLDER != 0 => {
            // If it had been one, this would have worked.
            path.parent().note(Event::Measures, 0, call.since);
            return path.note(Event::Misses, detail & !detail::ITS_FOLDER, call.since);
        }
        NOT_THERE | NOT_A_FOLDER => Event::Misses,
        ALREADY_THERE | IS_A_FOLDER => Event::Finds,
        // Who can open it goes with its size and its dates.
        NO_ACCESS => Event::Measures,
        NOT_EMPTY => Event::Lists,
        TOO_MANY_LINKS => Event::Follows,
        NO_DEVICE => Event::Talks,
        // These are about the call, or about this moment. They say nothing about what is there.
        INTERRUPTED | BAD_FILE | NO_MEMORY | BAD_ADDRESS | NOT_VALID | TOO_MANY_IN_ALL | TOO_MANY_FILES | TOO_SMALL
        | TRY_AGAIN | NOT_SUPPORTED | TOO_LONG => return,
        other => return path.note(Event::IsRefused, other as u8, call.since),
    };
    path.note(event, detail, call.since);
}

/// After a function that looks at a path and returns -1 if it cannot.
fn looked(call: &Call, path: Asked, event: Event, detail: u8) {
    if call.failed() { failed(call, path, detail) } else { path.note(event, detail, call.since) }
}

/// After a function that returns null if it cannot.
fn looked_for_an_address(call: &Call, path: Asked, event: Event) {
    if call.result == 0 { failed(call, path, 0) } else { path.note(event, 0, call.since) }
}

/// After a function that makes something new.
fn made(call: &Call, path: Asked) {
    if call.failed() {
        failed(call, path, detail::ITS_FOLDER | detail::ITSELF);
    } else {
        path.write(Event::Makes, detail::NEW | detail::ITSELF, call.since);
    }
}

fn removed(call: &Call, path: Asked) {
    if call.failed() {
        failed(call, path, detail::ITSELF);
    } else {
        path.write(Event::Removes, detail::ITSELF, call.since);
    }
}

/// Before opening a file that may be new.
fn before_opening(call: &mut Call, path: impl Fn(&Call) -> Asked<'_>, how: c_int) {
    if how & open::CREATES != 0 && !path(call).is_there() {
        call.note = WAS_MISSING;
    }
}

/// After opening something. `found` is what it was.
fn opened(call: &Call, path: Asked, how: c_int, found: Result<Option<Status>, ()>) {
    let has = |what| how & what != 0;
    // Whoever does not want links learns whether it was one.
    let itself = if has(open::NOT_THROUGH_A_LINK | open::THE_LINK_ITSELF) { detail::ITSELF } else { 0 };
    if has(open::WITHOUT_LINKS_ON_THE_WAY) {
        log::lose("opens a file only if there is no link on the way");
    }
    let Ok(found) = found else {
        return failed(call, path, itself | if has(open::CREATES) { detail::ITS_FOLDER } else { 0 });
    };
    if itself != 0 {
        path.note(Event::Follows, itself, call.since);
    }
    if call.note == WAS_MISSING {
        // If it had been there, whoever empties it would not have noticed.
        let is_told = !has(open::EMPTIES) || has(open::MUST_BE_NEW);
        path.write(Event::Makes, if is_told { detail::NEW } else { detail::NEW_IN_SILENCE }, call.since);
    } else if found.as_ref().is_some_and(Status::is_folder) {
        path.note(Event::Finds, 0, call.since);
    } else if found.is_some_and(|it| !it.is_file() && !it.is_link()) {
        path.note(Event::Talks, 0, call.since);
    } else if has(open::EMPTIES) {
        if !has(open::CREATES) {
            path.note(Event::Finds, 0, call.since);
        }
        path.write(Event::Makes, 0, call.since);
    } else {
        // To know where it ends is to know how long it is.
        let only_writes = how & open::ACCESS == open::WRITES_ONLY;
        path.note(if only_writes { Event::Measures } else { Event::Reads }, 0, call.since);
        if has(open::ACCESS) {
            path.note(Event::Changes, 0, call.since);
        }
    }
}

/// What a call has just opened, for functions that return its number.
fn found(call: &Call) -> Result<Option<Status>, ()> {
    if call.failed() { Err(()) } else { Ok(Status::of_open(call.result as c_int)) }
}

pub fn before_open(call: &mut Call) {
    before_opening(call, |it| path(it, 0), call.int(1));
}

pub fn after_open(call: &mut Call) {
    opened(call, path(call, 0), call.int(1), found(call));
}

pub fn before_openat(call: &mut Call) {
    before_opening(call, |it| path_in(it, 1), call.int(2));
}

pub fn after_openat(call: &mut Call) {
    opened(call, path_in(call, 1), call.int(2), found(call));
}

/// What `creat` does.
const CREAT: c_int = open::WRITES_ONLY | open::CREATES | open::EMPTIES;

pub fn before_creat(call: &mut Call) {
    before_opening(call, |it| path(it, 0), CREAT);
}

pub fn after_creat(call: &mut Call) {
    opened(call, path(call, 0), CREAT, found(call));
}

/// The same that the text means for `fopen`.
fn how_to_fopen(call: &Call) -> c_int {
    let how = call.text(1).to_bytes();
    let both = how.contains(&b'+');
    let new = if how.contains(&b'x') { open::MUST_BE_NEW } else { 0 };
    match how.first() {
        Some(b'r') if both => open::READS_AND_WRITES,
        Some(b'w') => {
            (if both { open::READS_AND_WRITES } else { open::WRITES_ONLY }) | open::CREATES | open::EMPTIES | new
        }
        Some(b'a') => (if both { open::READS_AND_WRITES } else { open::WRITES_ONLY }) | open::CREATES | new,
        _ => 0,
    }
}

pub fn before_fopen(call: &mut Call) {
    before_opening(call, |it| path(it, 0), how_to_fopen(call));
}

pub fn after_fopen(call: &mut Call) {
    let path = path(call, 0);
    opened(call, path, how_to_fopen(call), if call.result == 0 { Err(()) } else { Ok(path.target()) });
}

pub fn after_stat(call: &mut Call) {
    looked(call, path(call, 0), Event::Measures, 0);
}

pub fn after_lstat(call: &mut Call) {
    measured_itself(call, path(call, 0), 1);
}

pub fn after_fstatat(call: &mut Call) {
    if call.int(3) & DO_NOT_FOLLOW == 0 {
        looked(call, path_in(call, 1), Event::Measures, 0);
    } else {
        measured_itself(call, path_in(call, 1), 2);
    }
}

fn measured_itself(call: &Call, path: Asked, found: usize) {
    // SAFETY: the system has just written it there.
    let is_link = !call.failed() && unsafe { (*call.address::<Status>(found)).is_link() };
    looked(call, path, if is_link { Event::Follows } else { Event::Measures }, detail::ITSELF);
}

pub fn after_fstat(call: &mut Call) {
    // Whoever opened a file knows this already, and a folder has a date that says when its names changed.
    // SAFETY: the system has just written it there.
    if !call.failed() && unsafe { (*call.address::<Status>(1)).is_folder() } {
        Asked::open(call.int(0)).note(Event::Measures, 0, call.since);
    }
}

/// The same, but what the system has written is a list of what somebody asked for.
pub fn after_fgetattrlist(call: &mut Call) {
    if !call.failed() && Status::of_open(call.int(0)).is_some_and(|it| it.is_folder()) {
        Asked::open(call.int(0)).note(Event::Measures, 0, call.since);
    }
}

/// Whether somebody can read it, write in it or run it depends on the same as its size and its dates.
pub fn after_access(call: &mut Call) {
    let is_it_there = call.int(1) == 0;
    looked(call, path(call, 0), if is_it_there { Event::Finds } else { Event::Measures }, 0);
}

pub fn after_faccessat(call: &mut Call) {
    let is_it_there = call.int(2) == 0;
    looked(call, path_in(call, 1), if is_it_there { Event::Finds } else { Event::Measures }, 0);
}

pub fn after_readlink(call: &mut Call) {
    followed(call, path(call, 0));
}

pub fn after_readlinkat(call: &mut Call) {
    followed(call, path_in(call, 1));
}

fn followed(call: &Call, path: Asked) {
    // That is what it says of what is not a link.
    if call.error == error::NOT_VALID || !call.failed() {
        path.note(Event::Follows, detail::ITSELF, call.since);
    } else {
        failed(call, path, detail::ITSELF);
    }
}

pub fn after_realpath(call: &mut Call) {
    let path = path(call, 0);
    if !path.is_absolute() {
        log::note(Event::AsksWhereItIs, b"", call.since);
    }
    looked_for_an_address(call, path, Event::Follows);
}

pub fn after_opendir(call: &mut Call) {
    looked_for_an_address(call, path(call, 0), Event::Lists);
}

pub fn after_fdopendir(call: &mut Call) {
    if call.result != 0 {
        Asked::open(call.int(0)).note(Event::Lists, 0, call.since);
    }
}

pub fn after_scandir(call: &mut Call) {
    looked(call, path(call, 0), Event::Lists, 0);
}

pub fn after_statfs(call: &mut Call) {
    looked(call, path(call, 0), Event::Finds, 0);
}

/// `getattrlist` and its family can ask for almost anything about a file.
fn asked_for_a_list(call: &Call, path: Asked, options: usize) {
    const DO_NOT_FOLLOW: usize = 0x1;
    let detail = if options & DO_NOT_FOLLOW == 0 { 0 } else { detail::ITSELF };
    looked(call, path, Event::Measures, detail);
}

pub fn after_getattrlist(call: &mut Call) {
    asked_for_a_list(call, path(call, 0), call.number(4));
}

pub fn after_getattrlistat(call: &mut Call) {
    asked_for_a_list(call, path_in(call, 1), call.number(5));
}

pub fn after_getattrlistbulk(call: &mut Call) {
    if !call.failed() {
        Asked::open(call.int(0)).note(Event::ReadsAll, 0, call.since);
    }
}

pub fn after_getxattr(call: &mut Call) {
    read_more(call, path(call, 0));
}

pub fn after_fgetxattr(call: &mut Call) {
    read_more(call, Asked::open(call.int(0)));
}

fn read_more(call: &Call, path: Asked) {
    if !call.failed() || call.error == error::NO_SUCH_ATTRIBUTE {
        path.note(Event::ReadsMore, 0, call.since);
    } else {
        failed(call, path, 0);
    }
}

/// After a function that changes something of a file and leaves the rest.
pub fn after_changing(call: &mut Call) {
    looked(call, path(call, 0), Event::Changes, 0);
}

pub fn after_changing_itself(call: &mut Call) {
    looked(call, path(call, 0), Event::Changes, detail::ITSELF);
}

/// The same for those that get an open folder too, and say at the end whether to follow links.
pub fn after_changing_inside(call: &mut Call) {
    looked(call, path_in(call, 1), Event::Changes, 0);
}

pub fn after_changing_what_is_open(call: &mut Call) {
    if !call.failed() {
        Asked::open(call.int(0)).note(Event::Changes, 0, call.since);
    }
}

/// The path of a URL starts in the folder of the program if it is not absolute.
pub fn after_making_a_url(call: &mut Call) {
    // SAFETY: whoever calls gave it to a function that takes there a path and its length.
    if call.number(2) == 0 || unsafe { *call.address::<u8>(1) } != b'/' {
        after_asking_where_it_is(call);
    }
}

pub fn after_changing_a_url(call: &mut Call) {
    type PathOf = unsafe extern "C" fn(*const c_void, u8, *mut u8, isize) -> u8;
    let mut path = [0; LONGEST];
    // SAFETY: that is what that function is. It is in the same library as the one that has just been called, and
    // it writes a text of C that is never longer than this.
    let is_known = unsafe {
        let path_of = system::dlsym(system::ANYWHERE, c"CFURLGetFileSystemRepresentation".as_ptr());
        !path_of.is_null()
            && transmute::<*const c_void, PathOf>(path_of)(call.address(0), 1, path.as_mut_ptr(), LONGEST as isize) != 0
    };
    match CStr::from_bytes_until_nul(&path) {
        Ok(path) if is_known && call.result as u8 != 0 => {
            Asked::new(HERE, path).note(Event::Changes, 0, call.since);
        }
        _ => log::lose("wants to change something of a file, and we do not know what happened"),
    }
}

pub fn after_mkdir(call: &mut Call) {
    made(call, path(call, 0));
}

pub fn after_mkdirat(call: &mut Call) {
    made(call, path_in(call, 1));
}

/// After a function that writes in its argument the name that it chose.
pub fn after_mkstemp(call: &mut Call) {
    made(call, path(call, 0));
}

pub fn after_mkdtemp(call: &mut Call) {
    if call.result != 0 {
        made(call, path(call, 0));
    }
}

pub fn after_unlink(call: &mut Call) {
    removed(call, path(call, 0));
}

pub fn after_unlinkat(call: &mut Call) {
    if call.int(2) & REMOVE_A_FOLDER == 0 {
        removed(call, path_in(call, 1));
    } else {
        removed_folder(call, path_in(call, 1));
    }
}

pub fn after_rmdir(call: &mut Call) {
    removed_folder(call, path(call, 0));
}

fn removed_folder(call: &Call, path: Asked) {
    if !call.failed() {
        // Now they know that it was empty.
        path.note(Event::Lists, detail::ITSELF, call.since);
    }
    removed(call, path);
}

const SWAP: c_int = 0x2;
const MUST_BE_NEW: c_int = 0x4;

/// Whoever moves something does not hear whether there was something in the other place. We want to know.
fn before_moving(call: &mut Call, to: impl Fn(&Call) -> Asked<'_>) {
    if to(call).itself().is_none() {
        call.note = WAS_MISSING;
    }
}

pub fn before_rename(call: &mut Call) {
    before_moving(call, |it| path(it, 1));
}

pub fn before_renameat(call: &mut Call) {
    before_moving(call, |it| path_in(it, 3));
}

pub fn after_rename(call: &mut Call) {
    moved(call, path(call, 0), path(call, 1), 0);
}

pub fn after_renamex(call: &mut Call) {
    moved(call, path(call, 0), path(call, 1), call.int(2));
}

pub fn after_renameat(call: &mut Call) {
    moved(call, path_in(call, 1), path_in(call, 3), 0);
}

pub fn after_renameatx(call: &mut Call) {
    moved(call, path_in(call, 1), path_in(call, 3), call.int(4));
}

fn moved(call: &Call, from: Asked, to: Asked, how: c_int) {
    if call.failed() {
        return one_of_two_failed(call, from, to);
    }
    let what = |path: Asked| if path.itself().is_some_and(|it| it.is_file()) { detail::A_FILE } else { 0 };
    if how & SWAP != 0 {
        if what(from) == 0 || what(to) == 0 {
            log::lose("puts a folder in the place of another one, and that one in its place");
        }
        // What was in the second place goes to the first one, so it matters too.
        to.write_both(from, Event::Moves, what(from), call.since);
    }
    let is_new = match call.note {
        WAS_MISSING if how & MUST_BE_NEW != 0 => detail::NEW,
        WAS_MISSING => detail::NEW_IN_SILENCE,
        _ => 0,
    };
    from.write_both(to, Event::Moves, what(to) | is_new, call.since);
    if what(to) != detail::A_FILE {
        // It could be a link, or a folder with links inside, or where some program is.
        log::paths_have_changed();
    }
}

/// The system does not say which of two paths it is talking about.
fn one_of_two_failed(call: &Call, from: Asked, to: Asked) {
    let is_about_the_first = matches!(call.error, error::NOT_THERE | error::NOT_A_FOLDER) && !from.is_there();
    match call.error {
        error::ANOTHER_DISK => {}
        _ if is_about_the_first => failed(call, from, detail::ITSELF),
        _ => {
            from.note(Event::Finds, detail::ITSELF, call.since);
            failed(call, to, detail::ITSELF | detail::ITS_FOLDER);
        }
    }
}

pub fn after_link(call: &mut Call) {
    doubled(call, path(call, 0), path(call, 1));
}

pub fn after_linkat(call: &mut Call) {
    doubled(call, path_in(call, 1), path_in(call, 3));
}

fn doubled(call: &Call, file: Asked, other: Asked) {
    if call.failed() {
        return one_of_two_failed(call, file, other);
    }
    file.write_both(other, Event::Doubles, detail::NEW, call.since);
    log::paths_have_changed();
}

pub fn after_symlink(call: &mut Call) {
    linked(call, path(call, 1));
}

pub fn after_symlinkat(call: &mut Call) {
    linked(call, path_in(call, 2));
}

fn linked(call: &Call, link: Asked) {
    if call.failed() {
        return failed(call, link, detail::ITS_FOLDER | detail::ITSELF);
    }
    // Where it leads stays as somebody wrote it.
    let target = call.text(0).to_bytes();
    link.write_with(b"", Some(target), Event::Links, detail::NEW | detail::ITSELF, call.since);
    log::paths_have_changed();
}

pub fn after_clonefile(call: &mut Call) {
    copied(call, Some(path(call, 0)), path(call, 1));
}

pub fn after_clonefileat(call: &mut Call) {
    copied(call, Some(path_in(call, 1)), path_in(call, 3));
}

pub fn after_fclonefileat(call: &mut Call) {
    // We saw how the first one was opened.
    copied(call, None, path_in(call, 2));
}

/// After copying something. If it is a link, or a folder with links inside, there are new ones now, and nobody tells
/// us where they lead.
fn has_to_be_a_file(copy: Asked) {
    if !copy.itself().is_some_and(|it| it.is_file()) {
        log::lose("copies something that is not a file");
    }
}

/// After a function that makes a new file with what another one has.
fn copied(call: &Call, from: Option<Asked>, to: Asked) {
    if call.failed() {
        return match from {
            Some(from) => one_of_two_failed(call, from, to),
            None => failed(call, to, detail::ITSELF | detail::ITS_FOLDER),
        };
    }
    has_to_be_a_file(to);
    if let Some(from) = from {
        from.note(Event::Reads, 0, call.since);
    }
    to.write(Event::Makes, detail::NEW | detail::ITSELF, call.since);
}

pub fn after_copyfile(call: &mut Call) {
    const CONTENT: c_int = 1 << 3;
    const ONLY_ASKS: c_int = 1 << 16;
    const REMOVES_THE_FIRST: c_int = 1 << 20;
    let (from, to, how) = (path(call, 0), path(call, 1), call.int(3));
    if how & ONLY_ASKS != 0 {
        return read_more(call, from);
    }
    if (call.result as c_int) < 0 {
        return one_of_two_failed(call, from, to);
    }
    has_to_be_a_file(to);
    from.note(Event::Reads, 0, call.since);
    from.note(Event::ReadsMore, 0, call.since);
    to.write(if how & CONTENT == 0 { Event::Changes } else { Event::Makes }, 0, call.since);
    if how & REMOVES_THE_FIRST != 0 {
        from.write(Event::Removes, detail::ITSELF, call.since);
    }
}

pub fn after_chdir(call: &mut Call) {
    looked(call, path(call, 0), Event::Finds, 0);
    moved_to_another_folder(call);
}

pub fn after_fchdir(call: &mut Call) {
    moved_to_another_folder(call);
}

fn moved_to_another_folder(call: &Call) {
    if !call.failed() {
        has_moved();
    }
}

pub fn after_asking_where_it_is(call: &mut Call) {
    log::note(Event::AsksWhereItIs, b"", call.since);
}

pub fn after_fcntl(call: &mut Call) {
    const PATH: c_int = 50;
    const OPENS_ANOTHER: c_int = 56;
    const REMOVES_ANOTHER: c_int = 57;
    const PATH_ON_ITS_DISK: c_int = 102;
    match call.int(1) {
        PATH | PATH_ON_ITS_DISK => after_asking_where_it_is(call),
        OPENS_ANOTHER | REMOVES_ANOTHER => log::lose("opens files in a way that we do not know"),
        _ => {}
    }
}
