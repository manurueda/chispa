//! What we need from the system.
//!
//! Each function here is looked for by its name whenever a program starts, so we only have those that we need. All
//! of them can be called after a `fork`, when other threads may have died with a lock in their hands.

use core::ffi::{c_char, c_int, c_void};

#[link(name = "System")]
unsafe extern "C" {
    pub fn __error() -> *mut c_int;
    pub fn _NSGetArgc() -> *mut c_int;
    pub fn _NSGetArgv() -> *mut *mut *mut c_char;
    pub fn _NSGetEnviron() -> *mut *mut *mut c_char;
    pub fn _NSGetMachExecuteHeader() -> *const c_void;
    pub fn _dyld_get_image_name(place: u32) -> *const c_char;
    pub fn _dyld_get_shared_cache_range(size: *mut usize) -> *const c_void;
    pub fn _dyld_image_count() -> u32;
    pub fn _dyld_register_func_for_add_image(tell: extern "C" fn(*const c_void, isize));
    pub fn abort() -> !;
    pub fn clonefileat(from: c_int, file: *const c_char, to: c_int, name: *const c_char, flags: c_int) -> c_int;
    pub fn close(file: c_int) -> c_int;
    pub fn dlsym(library: *const c_void, name: *const c_char) -> *const c_void;
    pub fn dyld_image_header_containing_address(address: *const c_void) -> *const c_void;
    pub fn dyld_image_path_containing_address(address: *const c_void) -> *const c_char;
    pub fn execv();
    pub fn execve();
    pub fn execvp();
    pub fn faccessat(folder: c_int, path: *const c_char, mode: c_int, flags: c_int) -> c_int;
    pub fn fcntl(file: c_int, command: c_int, ...) -> c_int;
    pub fn fork() -> c_int;
    pub fn fstat(file: c_int, found: *mut Status) -> c_int;
    pub fn fstatat(folder: c_int, path: *const c_char, found: *mut Status, flags: c_int) -> c_int;
    pub fn getcwd(folder: *mut c_char, size: usize) -> *mut c_char;
    pub fn getpid() -> c_int;
    pub fn getsockname(socket: c_int, address: *mut c_void, size: *mut u32) -> c_int;
    pub fn linkat(from: c_int, file: *const c_char, to: c_int, name: *const c_char, flags: c_int) -> c_int;
    pub fn mmap(at: *mut c_void, size: usize, access: c_int, how: c_int, file: c_int, from: i64) -> *mut c_void;
    pub fn mprotect(start: *mut c_void, size: usize, access: c_int) -> c_int;
    pub fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    pub fn openat(folder: c_int, path: *const c_char, flags: c_int, ...) -> c_int;
    pub fn posix_spawn();
    pub fn posix_spawnp();
    pub fn pread(file: c_int, into: *mut c_void, size: usize, from: i64) -> isize;
    pub fn pthread_get_stackaddr_np(thread: *const c_void) -> *const c_void;
    pub fn pthread_get_stacksize_np(thread: *const c_void) -> usize;
    pub fn pthread_self() -> *const c_void;
    pub fn sysctl(
        asked: *mut c_int,
        count: u32,
        found: *mut c_void,
        size: *mut usize,
        new: *mut c_void,
        size_of_new: usize,
    ) -> c_int;
    pub fn proc_pidinfo(pid: c_int, what: c_int, more: u64, found: *mut c_void, size: c_int) -> c_int;
}

/// For `dlsym`: wherever it is.
pub const ANYWHERE: *const c_void = -2_isize as *const c_void;

/// For functions that take an open folder: the one where the program is.
pub const HERE: c_int = -2;

/// The longest path that the system takes, with its zero.
pub const LONGEST: usize = 1024;

/// What the system says about a file.
#[repr(C, align(8))]
pub struct Status {
    disk: i32,
    mode: u16,
    unused: [u8; 138],
}

impl Status {
    const KINDS: u16 = 0o170_000;

    pub const fn new() -> Self {
        Self { disk: 0, mode: 0, unused: [0; 138] }
    }

    /// What is open in this process with that number.
    pub fn of_open(file: c_int) -> Option<Self> {
        let mut found = Self::new();
        // SAFETY: there is room for what the system writes.
        (unsafe { fstat(file, &mut found) } == 0).then_some(found)
    }

    pub fn is_file(&self) -> bool {
        self.mode & Self::KINDS == 0o100_000
    }

    pub fn is_folder(&self) -> bool {
        self.mode & Self::KINDS == 0o040_000
    }

    pub fn is_link(&self) -> bool {
        self.mode & Self::KINDS == 0o120_000
    }

    /// Whoever starts it becomes somebody else.
    pub fn changes_user(&self) -> bool {
        self.mode & 0o6000 != 0
    }
}

/// The errors that say something to us.
pub mod error {
    use core::ffi::c_int;

    pub const NOT_THERE: c_int = 2;
    pub const INTERRUPTED: c_int = 4;
    pub const NO_DEVICE: c_int = 6;
    pub const BAD_FILE: c_int = 9;
    pub const NO_MEMORY: c_int = 12;
    pub const NO_ACCESS: c_int = 13;
    pub const BAD_ADDRESS: c_int = 14;
    pub const ALREADY_THERE: c_int = 17;
    pub const ANOTHER_DISK: c_int = 18;
    pub const NOT_A_FOLDER: c_int = 20;
    pub const IS_A_FOLDER: c_int = 21;
    pub const NOT_VALID: c_int = 22;
    pub const TOO_MANY_IN_ALL: c_int = 23;
    pub const TOO_MANY_FILES: c_int = 24;
    pub const TOO_SMALL: c_int = 34;
    pub const TRY_AGAIN: c_int = 35;
    pub const NOT_SUPPORTED: c_int = 45;
    pub const ADDRESS_TAKEN: c_int = 48;
    pub const TOO_MANY_LINKS: c_int = 62;
    pub const TOO_LONG: c_int = 63;
    pub const NOT_EMPTY: c_int = 66;
    pub const NO_SUCH_ATTRIBUTE: c_int = 93;
}

/// What the last function that failed in this thread said.
pub fn last_error() -> c_int {
    // SAFETY: it is always a valid address, and it belongs to this thread.
    unsafe { *__error() }
}

pub fn set_last_error(error: c_int) {
    // SAFETY: see `last_error`.
    unsafe { *__error() = error }
}

/// Does something that whoever looks at the last error will not notice.
pub fn quietly<T>(work: impl FnOnce() -> T) -> T {
    let error = last_error();
    let result = work();
    set_last_error(error);
    result
}

/// Where the libraries of the system are in memory. They are all together.
pub fn system_libraries() -> core::ops::Range<usize> {
    let mut size = 0;
    // SAFETY: it only writes the size.
    let start = unsafe { _dyld_get_shared_cache_range(&mut size) } as usize;
    start..start + size
}
