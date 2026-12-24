//! The system calls that the standard library does not offer.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString};
use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

/// The bytes that are free for this user on the disk where a file is.
pub(crate) fn free_space(file: &Path) -> io::Result<u64> {
    let path = CString::new(file.as_os_str().as_bytes())?;
    let mut disk = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the path ends with a zero, and there is room for the answer.
    if unsafe { libc::statvfs(path.as_ptr(), disk.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it worked, so the answer is there.
    let disk = unsafe { disk.assume_init() };
    // Each system has its own sizes for these.
    #[allow(clippy::unnecessary_cast)]
    Ok(disk.f_bavail as u64 * disk.f_frsize as u64)
}

/// The version of the system, which changes when somebody updates it. Its libraries are not files that anybody can look
/// at.
pub(crate) fn system() -> String {
    let mut names = MaybeUninit::<libc::utsname>::zeroed();
    // SAFETY: there is room for the answer, and without one it stays as zeros, which are empty texts.
    let names = unsafe {
        libc::uname(names.as_mut_ptr());
        names.assume_init()
    };
    // SAFETY: both are arrays that the system ends with a zero.
    let texts = [&names.release, &names.version].map(|it| unsafe { CStr::from_ptr(it.as_ptr()) });
    texts.map(CStr::to_string_lossy).join(" ")
}

/// The number of the user that we run as.
pub(crate) fn user() -> u32 {
    // SAFETY: it takes nothing, and always works.
    unsafe { libc::geteuid() }
}

/// Lets others use the processor first.
pub(crate) fn give_way() {
    // SAFETY: it only takes numbers, and zero is this process.
    let _ = unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) };
}

/// Ends this process as a signal ended another one.
pub(crate) fn die_of(signal: i32) {
    // SAFETY: they only take numbers, and nobody else has to clean up anything.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
}

fn send(signal: i32, program: u32) {
    // SAFETY: it only takes numbers.
    let _ = unsafe { libc::kill(program.cast_signed(), signal) };
}

/// Ends a program that we have started and not waited for, with all that it has started.
pub(crate) fn end(program: u32) {
    send(libc::SIGSTOP, program);
    end_children(program);
    send(libc::SIGKILL, program);
}

/// Ends all that a program has started, and what they have started.
///
/// First all of them stop, and nobody ends before we know them all: who started a program is what we find it by.
pub(crate) fn end_children(program: u32) {
    /// One that is starting another when it has to stop finishes that first. On a very busy Mac it took 30 ms.
    const HALFWAY: Duration = Duration::from_millis(100);
    const A_MOMENT: Duration = Duration::from_millis(5);
    let (mut all, mut last) = (vec![program], Instant::now());
    loop {
        let is_enough = last.elapsed() > HALFWAY;
        let found: Vec<_> = all.iter().flat_map(|it| children(*it)).filter(|it| !all.contains(it)).collect();
        if !found.is_empty() {
            found.iter().for_each(|it| send(libc::SIGSTOP, *it));
            all.extend(found);
            last = Instant::now();
        } else if is_enough {
            break;
        }
        thread::sleep(A_MOMENT);
    }
    all[1..].iter().for_each(|it| send(libc::SIGKILL, *it));
}

/// What a program has started and is still there.
#[cfg(target_os = "macos")]
fn children(program: u32) -> Vec<u32> {
    // Nobody needs so many at once.
    let mut found = vec![0; 1024];
    let size = libc::c_int::try_from(size_of_val(found.as_slice())).unwrap_or(0);
    // SAFETY: it writes at most that many bytes there, in numbers of this size.
    unsafe { libc::proc_listchildpids(program.cast_signed(), found.as_mut_ptr().cast(), size) };
    found.retain(|it| *it != 0);
    found
}

/// Nothing that scripts or linkers leave is for others there, so nobody has to look for them.
#[cfg(not(target_os = "macos"))]
fn children(_: u32) -> Vec<u32> {
    Vec::new()
}

/// Gives an open file to all the programs that we start from now on, and they to theirs.
pub(crate) fn hand_down(file: &File) -> io::Result<()> {
    // SAFETY: it only takes numbers, and the file is open.
    match unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) } {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// The SHA-256 of some bytes. Every program of macOS has Apple's own, which uses the instructions that the
/// processor has for it.
#[cfg(target_os = "macos")]
pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    unsafe extern "C" {
        fn CC_SHA256(data: *const libc::c_void, length: u32, digest: *mut u8) -> *mut u8;
    }
    let mut digest = [0; 32];
    // A page of a program is much shorter than this limit.
    assert!(u32::try_from(bytes.len()).is_ok());
    // SAFETY: it reads that many bytes of a live slice, and writes 32 in the array.
    unsafe { CC_SHA256(bytes.as_ptr().cast(), bytes.len() as u32, digest.as_mut_ptr()) };
    digest
}

/// Nobody signs programs like that anywhere else.
#[cfg(not(target_os = "macos"))]
pub(crate) fn sha256(_: &[u8]) -> [u8; 32] {
    unimplemented!("only programs of macOS have these signatures")
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    use std::io::Read;
    #[cfg(target_os = "macos")]
    use std::process::{self, Command, Stdio};

    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn whoever_ends_takes_what_it_started_with_it() {
        // Others are started from here at the same time, so there is one between.
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", "/bin/sh -c '/bin/sleep 60 & echo; wait' & wait"]).stdout(Stdio::piped());
        let mut shell = shell.spawn().unwrap();
        assert!(children(process::id()).contains(&shell.id()));
        let mut output = shell.stdout.take().unwrap();
        output.read_exact(&mut [0]).unwrap();
        end_children(shell.id());
        // All of them had it open.
        assert_eq!(output.read(&mut [0]).unwrap(), 0);
        shell.wait().unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn one_that_is_just_starting_does_not_escape() {
        for _ in 0..10 {
            let mut shell = Command::new("/bin/sh");
            shell.args(["-c", "echo; while :; do /bin/sleep 5 & done"]).stdout(Stdio::piped());
            let mut shell = shell.spawn().unwrap();
            let mut output = shell.stdout.take().unwrap();
            output.read_exact(&mut [0]).unwrap();
            let started = Instant::now();
            end(shell.id());
            shell.wait().unwrap();
            // All of them had it open.
            assert_eq!(output.read(&mut [0]).unwrap(), 0);
            assert!(started.elapsed() < Duration::from_secs(4), "somebody was there until the end");
        }
    }

    #[test]
    fn the_system_has_a_version() {
        let version = system();
        assert!(version.contains('.') && version.bytes().any(|it| it.is_ascii_digit()), "{version}");
        assert_eq!(system(), version);
    }

    #[test]
    fn a_disk_has_some_free_space() {
        // Nobody can compile on less, and there is no disk like the second one.
        assert!((1 << 20..1 << 60).contains(&free_space(Path::new(".")).unwrap()));
        assert!(free_space(Path::new("/nowhere")).is_err());
    }
}
