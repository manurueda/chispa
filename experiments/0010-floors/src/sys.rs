//! What the standard library does not offer. The only module with unsafe code.
#![allow(unsafe_code)]

use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

fn c_path(path: &Path) -> io::Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

fn check(status: libc::c_int) -> io::Result<()> {
    if status == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Sends whatever waits in memory to the disk.
pub fn sync() {
    // SAFETY: it takes nothing and always works.
    unsafe { libc::sync() }
}

/// Makes a new file that shares its blocks with another one.
#[cfg(target_os = "macos")]
pub fn clone(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (c_path(from)?, c_path(to)?);
    // SAFETY: both paths end in a zero and outlive the call.
    check(unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), 0) })
}

/// Makes a new file that shares its blocks with another one.
#[cfg(target_os = "linux")]
pub fn clone(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    let (from, to) = (File::open(from)?, File::create_new(to)?);
    // SAFETY: both files are open during the call, and this request takes a descriptor as its argument.
    check(unsafe { libc::ioctl(to.as_raw_fd(), libc::FICLONE, from.as_raw_fd()) })
}

/// What a Mac calls `fsync`: the disk has it, perhaps only in its own memory.
#[cfg(target_os = "macos")]
pub fn fsync(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    // SAFETY: the file is open during the call.
    check(unsafe { libc::fsync(file.as_raw_fd()) })
}

/// What was written before gets to the disk before whatever is written later.
#[cfg(target_os = "macos")]
pub fn barrier(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    // SAFETY: the file is open during the call, and this command takes no argument.
    check(unsafe { libc::fcntl(file.as_raw_fd(), libc::F_BARRIERFSYNC) })
}

/// Watches a folder for files that get their name in it.
#[cfg(target_os = "linux")]
pub fn inotify(folder: &Path) -> io::Result<File> {
    use std::os::fd::{AsRawFd, FromRawFd};

    let folder = c_path(folder)?;
    // SAFETY: it takes no memory of ours.
    let descriptor = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    check(descriptor)?;
    // SAFETY: the descriptor is new, open, and nobody else's.
    let events = unsafe { File::from_raw_fd(descriptor) };
    // SAFETY: the descriptor is open, and the path ends in a zero and outlives the call.
    check(unsafe { libc::inotify_add_watch(events.as_raw_fd(), folder.as_ptr(), libc::IN_MOVED_TO) })?;
    Ok(events)
}

/// Loads a library that has a function `number`, calls it, and lets go of it. Only for libraries that we have made
/// ourselves, whose function takes nothing and gives back a C `int`.
pub fn call(library: &Path) -> Result<i32, String> {
    let path = c_path(library).map_err(|error| error.to_string())?;
    // SAFETY: the path ends in a zero. Loading runs nothing, because our libraries have no constructors.
    let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if handle.is_null() {
        return Err(format!("{library:?} cannot be loaded"));
    }
    // SAFETY: the handle is open and the name ends in a zero.
    let symbol = unsafe { libc::dlsym(handle, c"number".as_ptr()) };
    let answer = if symbol.is_null() {
        Err(format!("{library:?} has no function `number`"))
    } else {
        // SAFETY: it is a function of the library, with this signature, and the library is still loaded.
        let number = unsafe { std::mem::transmute::<*mut libc::c_void, extern "C" fn() -> libc::c_int>(symbol) };
        Ok(number())
    };
    // SAFETY: the handle is open, and nothing of the library is used after this.
    unsafe { libc::dlclose(handle) };
    answer
}
