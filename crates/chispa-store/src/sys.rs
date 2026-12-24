//! What the standard library does not offer. The only module with unsafe code.
#![allow(unsafe_code)]

use std::fs::{File, Metadata};
use std::io;
use std::path::Path;

/// Makes `to`, a new file that shares its blocks with `from` until one of the two is written.
/// It appears whole or not at all. False if these volumes cannot do it.
#[cfg(target_vendor = "apple")]
pub(crate) fn clone(from: &File, to: &Path) -> io::Result<bool> {
    use std::ffi::CString;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;

    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: `from` is open and `to` ends in a zero. Both outlive the call, which keeps neither.
    if unsafe { libc::fclonefileat(from.as_raw_fd(), libc::AT_FDCWD, to.as_ptr(), 0) } == 0 {
        return Ok(true);
    }
    match io::Error::last_os_error() {
        error if matches!(error.raw_os_error(), Some(libc::ENOTSUP | libc::EXDEV)) => Ok(false),
        error => Err(error),
    }
}

/// Here nothing can be cloned yet, so everything is copied.
#[cfg(not(target_vendor = "apple"))]
pub(crate) fn clone(_: &File, _: &Path) -> io::Result<bool> {
    Ok(false)
}

/// How many bytes would come back if a file went. What it shares with its clones stays with them.
#[cfg(target_vendor = "apple")]
pub fn own_size(file: &Path, about: &Metadata) -> u64 {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    /// How many files have the same blocks. It comes with macOS, and the crate does not know it yet.
    const ATTR_CMNEXT_CLONE_REFCNT: libc::attrgroup_t = 0x1000;

    #[derive(Default)]
    #[repr(C, packed(4))]
    struct Answer {
        length: u32,
        private: u64,
        files: u32,
    }

    // A compressed one has fewer blocks than its length says.
    let whole = about.len().min(about.blocks() * 512);
    let Ok(file) = CString::new(file.as_os_str().as_bytes()) else { return whole };
    let mut wanted = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: 0,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        forkattr: libc::ATTR_CMNEXT_PRIVATESIZE | ATTR_CMNEXT_CLONE_REFCNT,
    };
    let mut answer = Answer::default();
    let (question, room) = ((&raw mut wanted).cast(), (&raw mut answer).cast());
    let options = libc::FSOPT_NOFOLLOW | libc::FSOPT_ATTR_CMN_EXTENDED;
    // SAFETY: the path ends in a zero, the question and the answer are as the system describes them, and it writes no
    // more than the size of the answer.
    let status = unsafe { libc::getattrlist(file.as_ptr(), question, room, size_of::<Answer>(), options) };
    // A file that nobody shares can say that nothing of it is private: a snapshot of the disk still has it. When that
    // one goes, so does what we have deleted.
    if status == 0 && answer.files > 1 { whole.min(answer.private) } else { whole }
}

/// Here every file has all its bytes to itself.
#[cfg(not(target_vendor = "apple"))]
pub fn own_size(_: &Path, about: &Metadata) -> u64 {
    about.len()
}
