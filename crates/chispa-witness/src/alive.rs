//! Whether a process is still running.

/// Whether the process that had this pid is still there. The system gives a pid to another one sooner or later, but
/// never the same `identity`.
#[cfg(target_os = "macos")]
pub(crate) fn is_running(pid: i32, identity: u64) -> bool {
    /// What the system says when somebody asks who a process is.
    const IDENTITY: i32 = 17;
    let mut found = [0_u64; 7];
    let size = size_of_val(&found) as i32;
    // SAFETY: it writes at most as many bytes as there are.
    let written = unsafe { libc::proc_pidinfo(pid, IDENTITY, 1, found.as_mut_ptr().cast(), size) };
    written == size && found[2] == identity
}

/// Nobody writes logs anywhere else.
#[cfg(not(target_os = "macos"))]
pub(crate) fn is_running(_: i32, _: u64) -> bool {
    false
}
