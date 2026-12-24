//! The system calls that the standard library does not offer.
#![allow(unsafe_code)]

use std::io;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::time::Duration;

use crate::Ended;

/// Waits for a child, or only looks whether it has ended. After it says `Some`, the child is gone.
pub(crate) fn wait(child: u32, block: bool) -> io::Result<Option<Ended>> {
    let mut status = 0;
    let mut usage = MaybeUninit::<libc::rusage>::zeroed();
    let options = if block { 0 } else { libc::WNOHANG };
    loop {
        // SAFETY: both pointers come from live locals of the types that the call fills in.
        match unsafe { libc::wait4(child.cast_signed(), &raw mut status, options, usage.as_mut_ptr()) } {
            0 => return Ok(None),
            -1 => {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
            _ => break,
        }
    }
    // SAFETY: it started as zeroes, which are a valid value, and the call has filled it in.
    let usage = unsafe { usage.assume_init() };
    Ok(Some(Ended {
        status: ExitStatus::from_raw(status),
        user: duration(usage.ru_utime),
        system: duration(usage.ru_stime),
        largest_process: largest(&usage),
    }))
}

/// Memory of the largest one among the children that somebody has waited for, and theirs.
pub(crate) fn largest_child() -> u64 {
    largest(&children())
}

/// Processor time of all of them.
pub(crate) fn cpu_of_children() -> Duration {
    let usage = children();
    duration(usage.ru_utime) + duration(usage.ru_stime)
}

/// What the children that somebody has waited for have used, and theirs.
fn children() -> libc::rusage {
    let mut usage = MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: the pointer comes from a live local of the type that the call fills in. If it did not, it would still
    // have the zeroes that it started as, which are a valid value.
    unsafe {
        libc::getrusage(libc::RUSAGE_CHILDREN, usage.as_mut_ptr());
        usage.assume_init()
    }
}

/// The memory of the largest process, in bytes. Each system counts it in its own way.
fn largest(usage: &libc::rusage) -> u64 {
    let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
    u64::try_from(usage.ru_maxrss).unwrap_or(0) * unit
}

/// Whether reading would not have to wait, because there is something or because there will be nothing more. Waits for
/// that, but no longer than this.
pub(crate) fn is_readable(output: &impl AsRawFd, patience: Duration) -> io::Result<bool> {
    let mut it = libc::pollfd { fd: output.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let patience = i32::try_from(patience.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: the pointer comes from a live local, and it is one, as the call is told.
    match unsafe { libc::poll(&raw mut it, 1, patience) } {
        -1 => {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted { Ok(false) } else { Err(error) }
        }
        ready => Ok(ready > 0),
    }
}

/// How many bytes somebody wrote in a pipe that nobody has read yet.
pub(crate) fn unread(output: &impl AsRawFd) -> io::Result<usize> {
    let mut bytes: libc::c_int = 0;
    // SAFETY: this request writes one `int`, and the pointer comes from a live local of that type.
    if unsafe { libc::ioctl(output.as_raw_fd(), libc::FIONREAD, &raw mut bytes) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(usize::try_from(bytes).unwrap_or(0))
}

/// The group of this process.
pub(crate) fn group() -> u32 {
    // SAFETY: it takes nothing and cannot fail.
    unsafe { libc::getpgrp() }.cast_unsigned()
}

/// Kills every process of a group. If there is none left, there is nothing to do.
pub(crate) fn kill_group(group: u32) {
    // SAFETY: it takes no pointers. A negative number means the group and not one process.
    unsafe { libc::kill(-group.cast_signed(), libc::SIGKILL) };
}

fn duration(time: libc::timeval) -> Duration {
    // The second one has another size on Linux.
    let micros = u64::try_from(time.tv_usec).unwrap_or(0);
    Duration::from_secs(time.tv_sec.cast_unsigned()) + Duration::from_micros(micros)
}
