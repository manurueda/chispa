//! The system calls that the standard library does not offer.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::time::{Duration, Instant};
use std::{ptr, thread};

use crate::Ended;

/// Whoever has been killed is gone long before this, unless the system cannot end it at all.
const TOO_LONG: Duration = Duration::from_secs(1);

/// What a child is doing.
pub(crate) enum Now {
    Running,
    /// It wants something of the terminal, and the system has stopped it, because that is for another group. It would
    /// wait until somebody gives it to this one, as a shell does.
    WaitingForTerminal,
    Over(Ended),
}

/// Waits until a child is over. Then the child is gone.
pub(crate) fn wait(child: u32) -> io::Result<Ended> {
    loop {
        if let Now::Over(ended) = ask(child, 0)? {
            return Ok(ended);
        }
    }
}

/// Looks at what a child is doing, and does not wait for anything. After it says that it is over, the child is gone.
pub(crate) fn look(child: u32) -> io::Result<Now> {
    ask(child, libc::WNOHANG | libc::WUNTRACED)
}

fn ask(child: u32, options: libc::c_int) -> io::Result<Now> {
    let mut status = 0;
    let mut usage = MaybeUninit::<libc::rusage>::zeroed();
    loop {
        // SAFETY: both pointers come from live locals of the types that the call fills in.
        match unsafe { libc::wait4(child.cast_signed(), &raw mut status, options, usage.as_mut_ptr()) } {
            0 => return Ok(Now::Running),
            -1 => {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
            _ => break,
        }
    }
    if libc::WIFSTOPPED(status) {
        // Whoever stops it in another way does it on purpose, and may let it go on.
        let wants_terminal = matches!(libc::WSTOPSIG(status), libc::SIGTTIN | libc::SIGTTOU);
        return Ok(if wants_terminal { Now::WaitingForTerminal } else { Now::Running });
    }
    // SAFETY: it started as zeroes, which are a valid value, and the call has filled it in.
    let usage = unsafe { usage.assume_init() };
    Ok(Now::Over(Ended {
        status: ExitStatus::from_raw(status),
        user: duration(usage.ru_utime),
        system: duration(usage.ru_stime),
        largest_process: largest(&usage),
    }))
}

/// Memory of the largest process that this one has started and waited for, or that those did, at its peak and in bytes.
pub fn largest_child() -> u64 {
    largest(&children())
}

/// Processor time of everything that this one has started and waited for, with what those waited for.
pub fn cpu_of_children() -> Duration {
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

/// Kills every process of a group. If there is none left, there is nothing to do. Whoever leads it has to be there,
/// dead or alive, so that the number means nobody else.
///
/// Linux does it in one step. macOS makes a list and then goes through it, so what somebody in it was starting at that
/// moment goes on. There we do it again until the system says that nobody is left, and the dead are nobody.
pub(crate) fn kill_group(group: u32) {
    // SAFETY: it takes no pointers. A negative number means the group and not one process.
    let kill = || unsafe { libc::kill(-group.cast_signed(), libc::SIGKILL) } == 0;
    let start = Instant::now();
    while kill() && cfg!(target_os = "macos") && start.elapsed() < TOO_LONG {
        thread::sleep(Duration::from_millis(1));
    }
}

/// Sends a signal to a child. It has to be there, dead or alive, so that the number means nobody else.
pub(crate) fn tell(child: u32, signal: libc::c_int) {
    // SAFETY: it takes no pointers.
    unsafe { libc::kill(child.cast_signed(), signal) };
}

/// Whether this process ignores a signal. Nobody but us changes that, so before we do it is what we were started with.
pub(crate) fn is_ignored(signal: libc::c_int) -> bool {
    let mut action = MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: with no action to set, it only writes the current one in a live local of the type that it fills in. If it
    // did not, that would still have the zeroes that it started as, which are a valid value.
    let action = unsafe {
        libc::sigaction(signal, ptr::null(), action.as_mut_ptr());
        action.assume_init()
    };
    action.sa_sigaction == libc::SIG_IGN
}

/// Has the system look through a program, and waits until it has. If it is a new one, that takes as long as its first
/// launch would.
///
/// What we ask is whether this process may load it as a library. The number and what comes with it are `F_CHECK_LV` and
/// `fchecklv_t` of `sys/fcntl.h`, which the crate `libc` does not have.
#[cfg(target_os = "macos")]
pub(crate) fn look_through(program: &File) {
    const MAY_LOAD: libc::c_int = 98;
    #[repr(C)]
    struct Question {
        starts_at: libc::off_t,
        room_for_words: libc::size_t,
        words: *mut libc::c_void,
    }
    let question = Question { starts_at: 0, room_for_words: 0, words: ptr::null_mut() };
    // SAFETY: the system only reads one of these, from a live local, and there is no room where it could write why not.
    unsafe { libc::fcntl(program.as_raw_fd(), MAY_LOAD, &raw const question) };
}

/// The others look through nothing.
#[cfg(not(target_os = "macos"))]
pub(crate) fn look_through(_: &File) {}

fn duration(time: libc::timeval) -> Duration {
    // The second one has another size on Linux.
    let micros = u64::try_from(time.tv_usec).unwrap_or(0);
    Duration::from_secs(time.tv_sec.cast_unsigned()) + Duration::from_micros(micros)
}
