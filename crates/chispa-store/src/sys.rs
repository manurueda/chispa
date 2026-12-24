//! What the standard library does not offer. The only module with unsafe code.
#![allow(unsafe_code)]

use std::fs::File;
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
