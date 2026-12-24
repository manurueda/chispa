//! The functions that we watch and that the standard library does not call, one by one. Most of them do the same as
//! one that it calls, but they get it in another order, and there is nothing else that would tell us if we looked at
//! the wrong thing.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

mod watched;

use std::collections::BTreeSet;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs::{self, File};
use std::mem::zeroed;
use std::os::fd::IntoRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::parent_id;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::{env, io, process};

use chispa_witness::Seen;
use libc::{size_t, timespec, tm, wchar_t};
use watched::Trial;

// What `libc` does not have.
#[link(name = "c++")]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFTimeZoneCopyDefault() -> *const c_void;
    fn _ZNSt3__16chrono12system_clock3nowEv() -> i64;
    fn _ZNSt3__16thread20hardware_concurrencyEv() -> u32;
    fn clock_gettime_nsec_np(clock: libc::clockid_t) -> u64;
    fn ftime(found: *mut [u64; 2]) -> c_int;
    fn getlogin_r(name: *mut c_char, size: size_t) -> c_int;
    fn getwd(path: *mut c_char) -> *mut c_char;
    fn mkostemp(path: *mut c_char, how: c_int) -> c_int;
    fn mkostemps(path: *mut c_char, after: c_int, how: c_int) -> c_int;
    fn scandir(path: *const c_char, found: *mut *mut c_void, wanted: *const c_void, order: *const c_void) -> c_int;
    fn strptime_l(text: *const c_char, how: *const c_char, date: *mut tm, language: *const c_void) -> *mut c_char;
    fn timelocal(date: *mut tm) -> i64;
    fn timespec_get(found: *mut timespec, what: c_int) -> c_int;
    fn wcsftime(text: *mut wchar_t, size: size_t, how: *const wchar_t, date: *const tm) -> size_t;
    fn wcsftime_l(
        text: *mut wchar_t,
        size: size_t,
        how: *const wchar_t,
        date: *const tm,
        language: *const c_void,
    ) -> size_t;
    fn xpc_date_create_from_current() -> *const c_void;
}

/// What a function is called with.
struct Given {
    /// A folder that is open.
    folder: c_int,
    /// The name of something in that folder, and its whole path. It is also the name of the case.
    name: *const c_char,
    path: *const c_char,
    /// The path of another file, which is always there and is called `one`.
    one: *const c_char,
    /// The path of something else, where there is nothing.
    other: *const c_char,
    /// Room for whatever the function says.
    into: *mut c_void,
}

const ROOM: usize = 4096;

impl Given {
    /// The file, open. Nobody closes it.
    fn open(&self) -> c_int {
        // SAFETY: it is a text of C.
        let open = unsafe { libc::open(self.path, libc::O_RDONLY) };
        assert!(open >= 0, "{}", io::Error::last_os_error());
        open
    }

    /// A list that asks for the date of a file.
    fn list(&self) -> *mut c_void {
        // SAFETY: zeros ask for nothing.
        let mut list: libc::attrlist = unsafe { zeroed() };
        (list.bitmapcount, list.commonattr) = (libc::ATTR_BIT_MAP_COUNT, libc::ATTR_CMN_MODTIME);
        Box::into_raw(Box::new(list)).cast()
    }
}

/// Calls a function, and says whether it did what we want.
type Calls = fn(&Given) -> bool;

/// Writes a function that calls one of C, which is all that there is in this file.
macro_rules! calls {
    (|$given:pat_param| $call:expr) => {
        // SAFETY: the texts are of C, there is room for the answers, and nothing here has other threads.
        |$given: &Given| unsafe { $call }
    };
}

/// Calls the function of a case. If it needs a file with that name, it is there.
fn call(here: &Path, name: &str, calls: Calls) {
    let c = |path: &Path| CString::new(path.as_os_str().as_bytes()).unwrap();
    let many = here.join("many");
    let (given_name, path) = (c(Path::new(name)), c(&many.join(name)));
    let (one, other) = (c(&many.join("one")), c(&many.join("other")));
    let mut room = [0_u64; ROOM / 8];
    let given = Given {
        folder: File::open(&many).unwrap().into_raw_fd(),
        name: given_name.as_ptr(),
        path: path.as_ptr(),
        one: one.as_ptr(),
        other: other.as_ptr(),
        into: room.as_mut_ptr().cast(),
    };
    assert!(calls(&given), "{name}: {}", io::Error::last_os_error());
}

/// What there is with the name of a case before its function is called.
#[derive(Clone, Copy, PartialEq)]
enum Before {
    Nothing,
    AFile,
    AFolder,
}
use Before::{AFile, AFolder, Nothing};

/// What a file is for somebody who has seen a program call the function.
type Tells = fn(&mut Seen, PathBuf);

const LINKS: Tells = |it, path| _ = it.links.insert(path);
const DATED: Tells = |it, path| _ = it.dated.insert(path);
const PRESENT: Tells = |it, path| _ = it.present.insert(path);
const FOLDERS: Tells = |it, path| _ = it.folders.insert(path);
const WRITTEN: Tells = |it, path| _ = it.written.insert(path);
/// It was there, and now it has changed.
const CHANGED: Tells = |it, path| {
    PRESENT(it, path.clone());
    WRITTEN(it, path);
};
/// The same, and it had to be open.
const CHANGED_AND_READ: Tells = |it, path| {
    it.files.insert(path.clone());
    WRITTEN(it, path);
};
/// Whoever adds something to a file learns how long it is.
const ADDED: Tells = |it, path| {
    DATED(it, path.clone());
    WRITTEN(it, path);
};
/// It was not there, and now it is.
const NEW: Tells = |it, path| {
    it.absent.insert(path.clone());
    WRITTEN(it, path);
};
/// It was not there, and now it is what `one` was.
const NEW_FROM_ONE: Tells = |it, path| {
    it.files.insert(path.with_file_name("one"));
    NEW(it, path);
};

static WITH_FILES: &[(&str, Before, Tells, Calls)] = &[
    ("fstatat", AFile, DATED, calls!(|it| libc::fstatat(it.folder, it.name, it.into.cast(), 0) == 0)),
    ("readlinkat", AFile, LINKS, calls!(|it| libc::readlinkat(it.folder, it.name, it.into.cast(), ROOM) == -1)),
    // From here on, a path that is not absolute starts in that folder.
    ("fchdir", AFile, DATED, calls!(|it| libc::fchdir(it.folder) == 0 && libc::stat(it.name, it.into.cast()) == 0)),
    ("realpath", AFile, LINKS, calls!(|it| !libc::realpath(it.path, it.into.cast()).is_null())),
    ("statvfs", AFile, PRESENT, calls!(|it| libc::statvfs(it.path, it.into.cast()) == 0)),
    ("pathconf", AFile, PRESENT, calls!(|it| libc::pathconf(it.path, libc::_PC_NAME_MAX) > 0)),
    ("scandir", AFolder, FOLDERS, calls!(|it| scandir(it.path, it.into.cast(), null(), null()) == 2)),
    ("chown", AFile, CHANGED, calls!(|it| libc::chown(it.path, !0, !0) == 0)),
    ("lchown", AFile, CHANGED, calls!(|it| libc::lchown(it.path, !0, !0) == 0)),
    ("fchown", AFile, CHANGED_AND_READ, calls!(|it| libc::fchown(it.open(), !0, !0) == 0)),
    ("fchownat", AFile, CHANGED, calls!(|it| libc::fchownat(it.folder, it.name, !0, !0, 0) == 0)),
    ("lchmod", AFile, CHANGED, calls!(|it| libc::lchmod(it.path, 0o600) == 0)),
    ("fchmodat", AFile, CHANGED, calls!(|it| libc::fchmodat(it.folder, it.name, 0o600, 0) == 0)),
    ("chflags", AFile, CHANGED, calls!(|it| libc::chflags(it.path, 0) == 0)),
    ("lchflags", AFile, CHANGED, calls!(|it| libc::lchflags(it.path, 0) == 0)),
    ("fchflags", AFile, CHANGED_AND_READ, calls!(|it| libc::fchflags(it.open(), 0) == 0)),
    ("utime", AFile, CHANGED, calls!(|it| libc::utime(it.path, null()) == 0)),
    ("utimes", AFile, CHANGED, calls!(|it| libc::utimes(it.path, null()) == 0)),
    ("lutimes", AFile, CHANGED, calls!(|it| libc::lutimes(it.path, null()) == 0)),
    ("futimes", AFile, CHANGED_AND_READ, calls!(|it| libc::futimes(it.open(), null()) == 0)),
    ("futimens", AFile, CHANGED_AND_READ, calls!(|it| libc::futimens(it.open(), null()) == 0)),
    ("utimensat", AFile, CHANGED, calls!(|it| libc::utimensat(it.folder, it.name, null(), 0) == 0)),
    ("setxattr", AFile, CHANGED, calls!(|it| libc::setxattr(it.path, c"a".as_ptr(), it.into, 1, 0, 0) == 0)),
    (
        "removexattr",
        AFile,
        CHANGED,
        calls!(|it| libc::setxattr(it.path, c"a".as_ptr(), it.into, 1, 0, 0) == 0
            && libc::removexattr(it.path, c"a".as_ptr(), 0) == 0),
    ),
    (
        "fremovexattr",
        AFile,
        CHANGED_AND_READ,
        calls!(|it| libc::fsetxattr(it.open(), c"a".as_ptr(), it.into, 1, 0, 0) == 0
            && libc::fremovexattr(it.open(), c"a".as_ptr(), 0) == 0),
    ),
    ("setattrlist", AFile, CHANGED, calls!(|it| libc::setattrlist(it.path, it.list(), it.into, 16, 0) == 0)),
    (
        "setattrlistat",
        AFile,
        CHANGED,
        calls!(|it| libc::setattrlistat(it.folder, it.name, it.list(), it.into, 16, 0) == 0),
    ),
    // Whoever empties a file does not learn whether it was there.
    ("creat", Nothing, WRITTEN, calls!(|it| libc::creat(it.path, 0o600) >= 0)),
    (
        "freopen",
        Nothing,
        WRITTEN,
        calls!(|it| !libc::freopen(it.path, c"w".as_ptr(), libc::fopen(c"/dev/null".as_ptr(), c"r".as_ptr())).is_null()),
    ),
    ("fopen, a", AFile, ADDED, calls!(|it| !libc::fopen(it.path, c"a".as_ptr()).is_null())),
    ("fopen, a+", AFile, CHANGED_AND_READ, calls!(|it| !libc::fopen(it.path, c"a+".as_ptr()).is_null())),
    ("fopen, r+", AFile, CHANGED_AND_READ, calls!(|it| !libc::fopen(it.path, c"r+".as_ptr()).is_null())),
    ("fopen, a new one", Nothing, NEW, calls!(|it| !libc::fopen(it.path, c"a".as_ptr()).is_null())),
    ("fopen, wx", Nothing, NEW, calls!(|it| !libc::fopen(it.path, c"wx".as_ptr()).is_null())),
    ("mkfifoat", Nothing, NEW, calls!(|it| libc::mkfifoat(it.folder, it.name, 0o600) == 0)),
    ("symlinkat", Nothing, NEW, calls!(|it| libc::symlinkat(c"to".as_ptr(), it.folder, it.name) == 0)),
    ("link", Nothing, NEW_FROM_ONE, calls!(|it| libc::link(it.one, it.path) == 0)),
    (
        "linkat",
        Nothing,
        NEW_FROM_ONE,
        calls!(|it| libc::linkat(it.folder, c"one".as_ptr(), it.folder, it.name, 0) == 0),
    ),
    (
        "clonefileat",
        Nothing,
        NEW_FROM_ONE,
        calls!(|it| libc::clonefileat(it.folder, c"one".as_ptr(), it.folder, it.name, 0) == 0),
    ),
    (
        "renameat",
        AFile,
        |it, path| {
            it.files.insert(path.clone());
            WRITTEN(it, path.with_file_name("renamed"));
            WRITTEN(it, path);
        },
        calls!(|it| libc::renameat(it.folder, it.name, it.folder, c"renamed".as_ptr()) == 0),
    ),
    (
        "renameatx_np",
        AFile,
        |it, path| {
            it.files.insert(path.clone());
            NEW(it, path.with_file_name("renamed too"));
            WRITTEN(it, path);
        },
        calls!(|it| libc::renameatx_np(it.folder, it.name, it.folder, c"renamed too".as_ptr(), libc::RENAME_EXCL) == 0),
    ),
    ("remove", AFile, CHANGED, calls!(|it| libc::remove(it.path) == 0)),
    // It can copy more than we follow, but not of what they made themselves.
    (
        "copyfile",
        Nothing,
        |it, path| WRITTEN(it, path.with_file_name("other")),
        calls!(|it| libc::creat(it.path, 0o600) >= 0
            && libc::copyfile(it.path, it.other, null_mut(), libc::COPYFILE_DATA | libc::COPYFILE_MOVE) == 0),
    ),
];

#[test]
fn those_that_look_at_a_file_or_change_it() {
    let mut trial = Trial::new(&[|here| WITH_FILES.iter().for_each(|(name, .., calls)| call(here, name, *calls))]);
    let many = trial.folder().join("many");
    // They open the folder, and make things in it.
    let mut expected = Seen { present: [many.clone()].into(), ..Seen::default() };
    for (name, before, tells, _) in WITH_FILES {
        let path = many.join(name);
        match before {
            Nothing => {}
            AFile => fs::write(&path, name).unwrap(),
            AFolder => fs::create_dir(&path).unwrap(),
        }
        tells(&mut expected, path);
    }
    let seen = trial.run_well().read().unwrap();
    assert_eq!(trial.relative(seen), trial.relative(expected));
}

/// These write the name that they choose in the one that they get.
#[test]
fn those_that_make_a_file_with_a_name_that_nobody_has() {
    static MAKE: &[(&str, Calls)] = &[
        ("mkstemp.XXXXXX", calls!(|it| libc::mkstemp(it.path.cast_mut()) >= 0)),
        ("mkstemps.XXXXXX.a", calls!(|it| libc::mkstemps(it.path.cast_mut(), 2) >= 0)),
        ("mkostemp.XXXXXX", calls!(|it| mkostemp(it.path.cast_mut(), libc::O_CLOEXEC) >= 0)),
        ("mkostemps.XXXXXX.a", calls!(|it| mkostemps(it.path.cast_mut(), 2, libc::O_CLOEXEC) >= 0)),
        ("mkdtemp.XXXXXX", calls!(|it| !libc::mkdtemp(it.path.cast_mut()).is_null())),
    ];
    let mut trial = Trial::new(&[|here| MAKE.iter().for_each(|(name, calls)| call(here, name, *calls))]);
    let many = trial.folder().join("many");
    let seen = trial.run_well().read().unwrap();
    let there_are = fs::read_dir(&many).unwrap().map(|it| it.unwrap().path());
    let new: BTreeSet<_> = there_are.filter(|it| it.to_str().unwrap().contains("temp")).collect();
    assert_eq!(new.len(), MAKE.len());
    let expected = Seen { present: [many].into(), absent: new.clone(), written: new, ..Seen::default() };
    assert_eq!(trial.relative(seen), trial.relative(expected));
}

/// The same, when it says nothing of any file.
type Says = fn(&mut Seen);

const CLOCK: Says = |it| it.clock = true;
const PLACE: Says = |it| it.place = true;
const USERS: Says = |it| _ = it.machine.insert("its users".into());
const NAME: Says = |it| _ = it.machine.insert("its name".into());
const TIME_ZONE: Says = |it| {
    it.files.insert("/private/etc/localtime".into());
    it.variables.insert("TZ".into());
};
const LANGUAGE: Says = |it| {
    let all = "LC_ALL LC_COLLATE LC_CTYPE LC_MESSAGES LC_MONETARY LC_NUMERIC LC_TIME LANG PATH_LOCALE";
    it.variables.extend(all.split(' ').map(Into::into));
};
const OPTIONS: Says = |it| _ = it.variables.insert("POSIXLY_CORRECT".into());

/// A text of C where each letter takes four bytes.
const WIDE: *const wchar_t = [b'%' as wchar_t, b'Y' as wchar_t, 0].as_ptr();
const YEAR: *const c_char = c"%Y".as_ptr();

/// Each of these runs alone, because what we learn does not say which function told it.
static WITHOUT_FILES: &[(&str, Says, Calls)] = &[
    ("nothing", |_| {}, |_| true),
    ("clock_gettime_nsec_np", CLOCK, calls!(|_| clock_gettime_nsec_np(libc::CLOCK_REALTIME) > 0)),
    ("clock_gettime_nsec_np, how long", |_| {}, calls!(|_| clock_gettime_nsec_np(libc::CLOCK_MONOTONIC) > 0)),
    ("gettimeofday", CLOCK, calls!(|it| libc::gettimeofday(it.into.cast(), null_mut()) == 0)),
    ("time", CLOCK, calls!(|_| libc::time(null_mut()) > 0)),
    ("ftime", CLOCK, calls!(|it| ftime(it.into.cast()) == 0)),
    ("timespec_get", CLOCK, calls!(|it| timespec_get(it.into.cast(), 1) == 1)),
    ("xpc_date_create_from_current", CLOCK, calls!(|_| !xpc_date_create_from_current().is_null())),
    ("system_clock::now", CLOCK, calls!(|_| _ZNSt3__16chrono12system_clock3nowEv() > 0)),
    (
        "sysctl, since when it is on",
        CLOCK,
        calls!(|it| asks_the_system(&mut [libc::CTL_KERN, libc::KERN_BOOTTIME], it)),
    ),
    ("localtime", TIME_ZONE, calls!(|_| !libc::localtime(&0).is_null())),
    ("mktime", TIME_ZONE, calls!(|it| libc::mktime(it.into.cast()) < 0)),
    ("timelocal", TIME_ZONE, calls!(|it| timelocal(it.into.cast()) < 0)),
    ("ctime", TIME_ZONE, calls!(|_| !libc::ctime(&0).is_null())),
    ("ctime_r", TIME_ZONE, calls!(|it| !libc::ctime_r(&0, it.into.cast()).is_null())),
    ("strftime", TIME_ZONE, calls!(|it| libc::strftime(it.into.cast(), 9, YEAR, &zeroed()) == 4)),
    ("strftime_l", TIME_ZONE, calls!(|it| libc::strftime_l(it.into.cast(), 9, YEAR, &zeroed(), null_mut()) == 4)),
    ("wcsftime", TIME_ZONE, calls!(|it| wcsftime(it.into.cast(), 9, WIDE, &zeroed()) == 4)),
    ("wcsftime_l", TIME_ZONE, calls!(|it| wcsftime_l(it.into.cast(), 9, WIDE, &zeroed(), null()) == 4)),
    ("strptime", TIME_ZONE, calls!(|it| !libc::strptime(c"1970".as_ptr(), YEAR, it.into.cast()).is_null())),
    ("strptime_l", TIME_ZONE, calls!(|it| !strptime_l(c"1970".as_ptr(), YEAR, it.into.cast(), null()).is_null())),
    (
        "tzset",
        TIME_ZONE,
        calls!(|_| {
            libc::tzset();
            true
        }),
    ),
    (
        "CFTimeZoneCopyDefault",
        |it| {
            it.links.insert("/private/etc/localtime".into());
            TIME_ZONE(it);
        },
        calls!(|_| !CFTimeZoneCopyDefault().is_null()),
    ),
    ("setlocale", LANGUAGE, calls!(|_| !libc::setlocale(libc::LC_ALL, c"".as_ptr()).is_null())),
    ("setlocale, which one", |_| {}, calls!(|_| !libc::setlocale(libc::LC_ALL, null()).is_null())),
    ("setlocale, this one", |_| {}, calls!(|_| !libc::setlocale(libc::LC_ALL, c"C".as_ptr()).is_null())),
    ("newlocale", LANGUAGE, calls!(|_| !libc::newlocale(libc::LC_ALL_MASK, c"".as_ptr(), null_mut()).is_null())),
    (
        "getaddrinfo, an address",
        |_| {},
        calls!(|_| {
            let find = |host: &CStr| libc::getaddrinfo(host.as_ptr(), c"80".as_ptr(), null(), &mut null_mut());
            find(c"127.0.0.1") == 0 && find(c"::ffff:127.0.0.1") == 0
        }),
    ),
    (
        "getaddrinfo, a service",
        |it| _ = it.files.insert("/private/etc/services".into()),
        calls!(|_| libc::getaddrinfo(null(), c"http".as_ptr(), null(), &mut null_mut()) == 0),
    ),
    ("getwd", PLACE, calls!(|it| !getwd(it.into.cast()).is_null())),
    ("fcntl, where it is", PLACE, calls!(|it| libc::fcntl(it.folder, libc::F_GETPATH, it.into) == 0)),
    ("proc_pidpath", PLACE, calls!(|it| libc::proc_pidpath(process::id() as c_int, it.into, ROOM as u32) > 0)),
    ("proc_name", PLACE, calls!(|it| libc::proc_name(process::id() as c_int, it.into, ROOM as u32) > 0)),
    (
        "proc_pid_rusage",
        |_| {},
        calls!(|it| libc::proc_pid_rusage(process::id() as c_int, libc::RUSAGE_INFO_V0, it.into.cast()) == 0),
    ),
    (
        "uname",
        |it| {
            it.machine.insert("its system".into());
            NAME(it);
        },
        calls!(|it| libc::uname(it.into.cast()) == 0),
    ),
    ("gethostname", NAME, calls!(|it| libc::gethostname(it.into.cast(), ROOM) == 0)),
    (
        "sysctl, the variables of a process",
        |it| _ = it.all_variables.insert(env::current_exe().unwrap().canonicalize().unwrap()),
        calls!(|it| asks_the_system(&mut [libc::CTL_KERN, libc::KERN_PROCARGS2, process::id() as c_int], it)),
    ),
    (
        "hardware_concurrency",
        |it| _ = it.machine.insert("its processors".into()),
        calls!(|_| _ZNSt3__16thread20hardware_concurrencyEv() > 0),
    ),
    ("sysconf", |it| _ = it.machine.insert("its memory".into()), calls!(|_| libc::sysconf(libc::_SC_PHYS_PAGES) > 0)),
    ("sysconf, the system", |_| {}, calls!(|_| libc::sysconf(libc::_SC_PAGESIZE) > 0)),
    ("confstr", USERS, calls!(|it| libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, it.into.cast(), ROOM) > 0)),
    ("confstr, the system", |_| {}, calls!(|it| libc::confstr(libc::_CS_PATH, it.into.cast(), ROOM) > 0)),
    ("getgroups", USERS, calls!(|_| libc::getgroups(0, null_mut()) > 0)),
    ("getgrouplist", USERS, calls!(|it| libc::getgrouplist(c"root".as_ptr(), 0, it.into.cast(), &mut 64) == 0)),
    ("getlogin", USERS, calls!(|_| libc::getlogin().is_null() || true)),
    ("getlogin_r", USERS, calls!(|it| getlogin_r(it.into.cast(), ROOM) >= 0)),
    ("getpwnam", USERS, calls!(|_| !libc::getpwnam(c"root".as_ptr()).is_null())),
    ("getpwuid", USERS, calls!(|_| !libc::getpwuid(0).is_null())),
    ("getgrnam", USERS, calls!(|_| !libc::getgrnam(c"wheel".as_ptr()).is_null())),
    ("getgrgid", USERS, calls!(|_| !libc::getgrgid(0).is_null())),
    (
        "getpwnam_r",
        USERS,
        calls!(|it| {
            let (mut user, mut found) = (zeroed(), null_mut());
            libc::getpwnam_r(c"root".as_ptr(), &mut user, it.into.cast(), ROOM, &mut found) == 0
        }),
    ),
    ("getpwuid_r", USERS, calls!(|it| libc::getpwuid_r(0, &mut zeroed(), it.into.cast(), ROOM, &mut null_mut()) == 0)),
    (
        "getgrnam_r",
        USERS,
        calls!(|it| libc::getgrnam_r(c"wheel".as_ptr(), &mut zeroed(), it.into.cast(), ROOM, &mut null_mut()) == 0),
    ),
    ("getgrgid_r", USERS, calls!(|it| libc::getgrgid_r(0, &mut zeroed(), it.into.cast(), ROOM, &mut null_mut()) == 0)),
    (
        "putenv",
        |_| {},
        calls!(|_| libc::putenv(c"MY_NAME=1".as_ptr().cast_mut()) == 0 && env::var("MY_NAME").unwrap() == "1"),
    ),
    (
        "setenv, if there is none",
        |it| _ = it.variables.insert("MY_NAME".into()),
        calls!(|_| libc::setenv(c"MY_NAME".as_ptr(), c"1".as_ptr(), 0) == 0),
    ),
    ("getopt_long", OPTIONS, calls!(|_| libc::getopt_long(0, null(), c"".as_ptr(), null(), null_mut()) == -1)),
];

/// Whether the system says something about what some numbers mean.
///
/// # Safety
///
/// There is room in `given.into` for what it says.
unsafe fn asks_the_system(numbers: &mut [c_int], given: &Given) -> bool {
    let mut size = ROOM;
    // SAFETY: by the contract of this function.
    let result =
        unsafe { libc::sysctl(numbers.as_mut_ptr(), numbers.len() as u32, given.into, &mut size, null_mut(), 0) };
    result == 0 && size > 0
}

#[test]
fn those_that_say_something_that_is_not_in_a_file() {
    let mut trial = Trial::new(&[|here| {
        let (name, _, calls) = WITHOUT_FILES[env::var("CASE").unwrap().parse::<usize>().unwrap()];
        call(here, name, calls);
    }]);
    let mut run = |case: usize| {
        trial.program.env("CASE", case.to_string());
        trial.run_well().read()
    };
    let nothing = run(0).unwrap();
    for (case, (name, tells, _)) in WITHOUT_FILES.iter().enumerate() {
        let mut expected = nothing.clone();
        tells(&mut expected);
        assert_eq!(run(case), Ok(expected), "{name}");
    }
}

/// What nobody can follow, and whether it can change by itself.
static BLIND: &[(&str, &str, bool, Calls)] = &[
    ("listxattr", "looks at the attributes of", false, calls!(|it| libc::listxattr(it.one, null_mut(), 0, 0) >= 0)),
    (
        "fgetxattr",
        "looks at the attributes of",
        false,
        calls!(|it| libc::fgetxattr(it.folder, c"a".as_ptr(), null_mut(), 0, 0, 0) == -1),
    ),
    (
        "flistxattr",
        "looks at the attributes of",
        false,
        calls!(|it| libc::flistxattr(it.folder, null_mut(), 0, 0) >= 0),
    ),
    (
        "copyfile",
        "looks at the attributes of",
        false,
        calls!(|it| libc::copyfile(it.one, it.path, null_mut(), libc::COPYFILE_DATA | libc::COPYFILE_XATTR) == 0),
    ),
    // It gets nothing to open, but we do not look at that.
    (
        "fcntl, opens",
        "opens files in a way that we do not know",
        false,
        calls!(|it| libc::fcntl(it.folder, 56, it.into) == -1),
    ),
    (
        "getattrlistbulk",
        "looks at everything that is inside",
        false,
        calls!(|it| {
            let list = it.list().cast::<libc::attrlist>();
            (*list).commonattr |= libc::ATTR_CMN_RETURNED_ATTRS | libc::ATTR_CMN_NAME;
            libc::getattrlistbulk(it.folder, list.cast(), it.into, ROOM, 0) > 0
        }),
    ),
    ("killpg", "asks about a process that it did not start", true, calls!(|_| libc::killpg(libc::getpgrp(), 0) == 0)),
    (
        "kill, all those of a group",
        "asks about a process that it did not start",
        true,
        calls!(|_| libc::kill(-libc::getpgrp(), 0) == 0),
    ),
    ("getsid", "asks about a process that it did not start", true, calls!(|_| libc::getsid(parent_id() as c_int) > 0)),
    (
        "proc_pid_rusage",
        "asks about a process that it did not start",
        true,
        calls!(|it| libc::proc_pid_rusage(parent_id() as c_int, libc::RUSAGE_INFO_V0, it.into.cast()) == 0),
    ),
    (
        "proc_name",
        "asks about a process that it did not start",
        true,
        calls!(|it| libc::proc_name(parent_id() as c_int, it.into, ROOM as u32) > 0),
    ),
    (
        "getaddrinfo",
        "looks for dead.beef in the network",
        true,
        calls!(|_| {
            // In the end nobody looks for it, because it says that it is an address.
            let is_address = libc::addrinfo { ai_flags: libc::AI_NUMERICHOST, ..zeroed() };
            libc::getaddrinfo(c"dead.beef".as_ptr(), null(), &is_address, &mut null_mut()) != 0
        }),
    ),
    (
        "getnameinfo",
        "looks for the name of an address in the network",
        true,
        calls!(|it| {
            let nobody = nobody();
            let size = size_of_val(&nobody) as u32;
            libc::getnameinfo((&raw const nobody).cast(), size, it.into.cast(), 99, null_mut(), 0, 0) == 0
        }),
    ),
    (
        "sendto",
        "connects to 127.0.0.1:9, which is not one of its own servers",
        true,
        calls!(|it| {
            let nobody = nobody();
            let (address, size) = ((&raw const nobody).cast(), size_of_val(&nobody) as u32);
            libc::sendto(libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0), it.into, 1, 0, address, size) == 1
        }),
    ),
    (
        "sendmsg",
        "connects to 127.0.0.1:9, which is not one of its own servers",
        true,
        calls!(|it| {
            let (mut message, mut nobody): (libc::msghdr, _) = (zeroed(), nobody());
            (message.msg_name, message.msg_namelen) = ((&raw mut nobody).cast(), size_of_val(&nobody) as u32);
            let mut text = libc::iovec { iov_base: it.into, iov_len: 1 };
            (message.msg_iov, message.msg_iovlen) = (&mut text, 1);
            libc::sendmsg(libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0), &message, 0) == 1
        }),
    ),
    (
        "socket",
        "opens a connection of a kind that we do not know",
        true,
        calls!(|_| libc::socket(libc::AF_ROUTE, libc::SOCK_RAW, 0) >= 0),
    ),
    (
        "ioctl",
        "asks how this machine is connected",
        true,
        calls!(|it| {
            const ITS_NAMES: libc::c_ulong = 0xc00c_6924;
            libc::ioctl(libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0), ITS_NAMES, it.into) == 0
        }),
    ),
];

/// An address of this machine where nobody listens, as far as we know.
fn nobody() -> libc::sockaddr_in {
    // SAFETY: zeros are a good address.
    let mut address: libc::sockaddr_in = unsafe { zeroed() };
    (address.sin_len, address.sin_family) = (size_of_val(&address) as u8, libc::AF_INET as u8);
    (address.sin_port, address.sin_addr.s_addr) = (9_u16.to_be(), 0x7f00_0001_u32.to_be());
    address
}

#[test]
fn those_that_nobody_can_follow() {
    let mut trial = Trial::new(&[|here| {
        let (name, .., calls) = BLIND[env::var("CASE").unwrap().parse::<usize>().unwrap()];
        call(here, name, calls);
    }]);
    for (case, (name, why, is_restless, _)) in BLIND.iter().enumerate() {
        trial.program.env("CASE", case.to_string());
        let blind = trial.run_well().read().expect_err(name);
        assert!(blind.why.starts_with(why) && blind.is_restless == *is_restless, "{name}: {blind:?}");
    }
}
