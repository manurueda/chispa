//! The system calls that the standard library does not offer.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString};
use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileTypeExt;
use std::path::Path;
use std::time::Duration;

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

/// The clock that gives files their times. In Linux it only moves with each tick, and the usual one is ahead of it.
#[cfg(target_os = "linux")]
const CLOCK_OF_FILES: libc::clockid_t = libc::CLOCK_REALTIME_COARSE;
#[cfg(not(target_os = "linux"))]
const CLOCK_OF_FILES: libc::clockid_t = libc::CLOCK_REALTIME;

/// What the clock that gives files their times says, since 1970.
pub(crate) fn clock_of_files() -> Duration {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: there is room for the answer. Without one it stays as it is, and then every file is newer than this.
    unsafe { libc::clock_gettime(CLOCK_OF_FILES, &raw mut time) };
    Duration::new(time.tv_sec.cast_unsigned(), time.tv_nsec as u32)
}

/// Gives a file the date of now. If its disk is in another computer, that is what the clock there says.
pub(crate) fn renew(file: &File) -> io::Result<()> {
    let times = [libc::UTIME_OMIT, libc::UTIME_NOW].map(|which| libc::timespec { tv_sec: 0, tv_nsec: which });
    // SAFETY: the file is open, and there are two times, as it wants.
    if unsafe { libc::futimens(file.as_raw_fd(), times.as_ptr()) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// A name for the time since this machine started. There is another one after each start.
#[cfg(target_os = "macos")]
pub(crate) fn start() -> io::Result<String> {
    let (asked, mut name) = (c"kern.bootsessionuuid", [0_u8; 64]);
    let (mut size, nothing) = (name.len(), std::ptr::null_mut());
    // SAFETY: what we ask for ends with a zero, `name` has room for `size` bytes, and we change nothing.
    let status = unsafe { libc::sysctlbyname(asked.as_ptr(), name.as_mut_ptr().cast(), &raw mut size, nothing, 0) };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(CStr::from_bytes_until_nul(&name).map_err(io::Error::other)?.to_string_lossy().into_owned())
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn start() -> io::Result<String> {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
}

/// How many seconds the clocks of whoever is here are ahead of UTC at a moment, which is in seconds since 1970.
pub(crate) fn ahead_of_utc(moment: i64) -> i64 {
    let mut parts = MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: there is room for the answer, and without one it stays as zeros, which are a date like any other. Nobody
    // here changes a variable while it reads the one with the time zone.
    let parts = unsafe {
        libc::localtime_r(&moment, parts.as_mut_ptr());
        parts.assume_init()
    };
    parts.tm_gmtoff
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

/// What the system knows of a process. It only says it of those of the same user, and nothing of one that has gone.
#[cfg(target_os = "macos")]
fn info(process: u32) -> Option<libc::proc_bsdinfo> {
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let (size, what) = (libc::c_int::try_from(size_of_val(&info)).unwrap_or(0), libc::PROC_PIDTBSDINFO);
    // SAFETY: the buffer is a live local of the size that we say.
    let written = unsafe { libc::proc_pidinfo(process.cast_signed(), what, 0, info.as_mut_ptr().cast(), size) };
    // SAFETY: it is a structure of numbers that started as zeroes, which are a valid value.
    let info = unsafe { info.assume_init() };
    (written == size).then_some(info)
}

/// When a process started, by the clock and since 1970.
#[cfg(target_os = "macos")]
pub(crate) fn started(process: u32) -> Option<Duration> {
    let info = info(process)?;
    Some(Duration::from_secs(info.pbi_start_tvsec) + Duration::from_micros(info.pbi_start_tvusec))
}

/// The same where the system counts from its own start, and only in hundredths of a second. It says a bit later rather
/// than earlier: then somebody looks once more for nothing, and nobody goes by what was seen before.
#[cfg(not(target_os = "macos"))]
pub(crate) fn started(process: u32) -> Option<Duration> {
    // It is the 22nd of all, and the number and the name are not in these.
    let ticks: u64 = line(process)?.1.get(19)?.parse().ok()?;
    // SAFETY: it only takes a number.
    let a_second = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok().filter(|it| *it > 0)?;
    let after_the_system = Duration::from_millis((ticks + 1).saturating_mul(1000).div_ceil(a_second));
    let up = since_the_system_started()?;
    (std::time::UNIX_EPOCH.elapsed().ok()? + after_the_system).checked_sub(up)
}

/// How long the system has been there, and it goes on counting while it sleeps.
#[cfg(not(target_os = "macos"))]
fn since_the_system_started() -> Option<Duration> {
    let mut time = MaybeUninit::<libc::timespec>::uninit();
    // SAFETY: there is room for the answer.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, time.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: the system has just written it.
    let time = unsafe { time.assume_init() };
    Some(Duration::new(time.tv_sec.try_into().ok()?, time.tv_nsec.try_into().ok()?))
}

/// The name of the program that a process runs, and who has started it. Nothing if it has gone.
#[cfg(target_os = "macos")]
pub(crate) fn about(process: u32) -> Option<(String, u32)> {
    let info = info(process)?;
    let name: Vec<_> = info.pbi_comm.iter().map(|it| it.cast_unsigned()).take_while(|it| *it != 0).collect();
    Some((String::from_utf8_lossy(&name).into_owned(), info.pbi_ppid))
}

/// The same where the system says it in a file.
#[cfg(not(target_os = "macos"))]
pub(crate) fn about(process: u32) -> Option<(String, u32)> {
    let (name, words) = line(process)?;
    Some((name, words.get(1)?.parse().ok()?))
}

/// The name of the program that a process runs, and all that comes after it in what the system says of the process: its
/// state, who has started it, and many numbers.
#[cfg(not(target_os = "macos"))]
pub(crate) fn line(process: u32) -> Option<(String, Vec<String>)> {
    let line = std::fs::read(format!("/proc/{process}/stat")).ok()?;
    let line = String::from_utf8_lossy(&line);
    // The name is between parentheses, and it can have some of its own.
    let (name, rest) = line.split_once('(')?.1.rsplit_once(')')?;
    Some((name.to_owned(), rest.split_whitespace().map(str::to_owned).collect()))
}

/// Whether nobody reads any more what a program says there. Only a pipe counts. Somebody can always come and read a
/// file, and whoever closes the window of a terminal may want what they left there to go on.
pub(crate) fn is_unheard(output: &impl AsFd) -> bool {
    let mut asked = libc::pollfd { fd: output.as_fd().as_raw_fd(), events: libc::POLLOUT, revents: 0 };
    // SAFETY: it reads and changes one of these, which is a live local, and does not wait.
    let answered = unsafe { libc::poll(&raw mut asked, 1, 0) };
    // Linux says the first one, and macOS the second one.
    let is_closed = answered == 1 && asked.revents & (libc::POLLERR | libc::POLLHUP) != 0;
    let kind = || File::from(output.as_fd().try_clone_to_owned()?).metadata().map(|it| it.file_type());
    is_closed && kind().is_ok_and(|it| it.is_fifo())
}

/// Gives an open file to all the programs that we start from now on, and they to theirs.
pub(crate) fn hand_down(file: &File) -> io::Result<()> {
    // SAFETY: it only takes numbers, and the file is open.
    match unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) } {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// Tells Time Machine not to keep a directory, as Cargo does with what it builds.
#[cfg(target_os = "macos")]
pub(crate) fn keep_out_of_backups(directory: &Path) -> io::Result<()> {
    const NAME: &CStr = c"com.apple.metadata:com_apple_backup_excludeItem";
    // A binary list of properties with only the text `com.apple.backupd`.
    const VALUE: &[u8] = b"bplist00\x5f\x10\x11com.apple.backupd\x08\0\0\0\0\0\0\x01\x01\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x1c";
    let path = CString::new(directory.as_os_str().as_bytes())?;
    // SAFETY: both names end with a zero, and it reads as many bytes as the value has.
    match unsafe { libc::setxattr(path.as_ptr(), NAME.as_ptr(), VALUE.as_ptr().cast(), VALUE.len(), 0, 0) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// There is no Time Machine anywhere else.
#[cfg(not(target_os = "macos"))]
pub(crate) fn keep_out_of_backups(_: &Path) -> io::Result<()> {
    Ok(())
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
    use std::env;
    use std::fs;
    use std::io::Write;
    use std::os::fd::FromRawFd;
    use std::process::{self, Command};
    use std::ptr;
    use std::thread;
    use std::time::UNIX_EPOCH;

    use super::*;

    #[test]
    fn a_file_with_the_date_of_now_is_never_newer_than_what_somebody_writes_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ["renewed", "later"].map(|it| dir.path().join(it));
        fs::write(&paths[0], "").unwrap();
        for round in 0..500 {
            let file = File::open(&paths[0]).unwrap();
            file.set_modified(UNIX_EPOCH).unwrap();
            renew(&file).unwrap();
            fs::write(&paths[1], "text").unwrap();
            let [renewed, later] = paths.each_ref().map(|it| fs::metadata(it).unwrap().modified().unwrap());
            assert!(renewed > UNIX_EPOCH && renewed <= later, "{round}: {renewed:?}, {later:?}");
        }
    }

    #[test]
    fn a_pipe_says_when_nobody_reads_it_any_more() {
        let (reader, writer) = io::pipe().unwrap();
        assert!(!is_unheard(&writer), "it is empty");
        let mut other = writer.try_clone().unwrap();
        let waits = thread::spawn(move || other.write_all(&[0; 1 << 20]));
        thread::sleep(Duration::from_millis(50));
        assert!(!is_unheard(&writer), "it is full, and somebody may read it later");
        drop(reader);
        assert!(is_unheard(&writer) && waits.join().unwrap().is_err());
        let others = [File::open("/dev/null").unwrap(), tempfile::tempfile().unwrap(), closed_terminal()];
        assert!(!others.iter().any(is_unheard), "these do not know");
    }

    /// What a program has left of a terminal when somebody closes the window.
    fn closed_terminal() -> File {
        let (mut window, mut program) = (0, 0);
        let none = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
        // SAFETY: it writes the numbers of two files in live locals, and the rest may be left out.
        let opened = unsafe { libc::openpty(&raw mut window, &raw mut program, none.0, none.1, none.2) };
        assert_eq!(opened, 0, "{}", io::Error::last_os_error());
        // SAFETY: both are open, and nobody else has them.
        let [window, program] = [window, program].map(|it| unsafe { File::from_raw_fd(it) });
        drop(window);
        program
    }

    #[test]
    fn a_program_starts_after_the_one_that_starts_it() {
        let now = || UNIX_EPOCH.elapsed().unwrap();
        let before = now();
        let mut child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let [ours, its] = [process::id(), child.id()].map(|it| started(it).unwrap());
        child.kill().unwrap();
        child.wait().unwrap();
        // A Mac leaves out what is less than a microsecond, and Linux counts in hundredths of a second.
        let about = if cfg!(target_os = "macos") { Duration::from_micros(1) } else { Duration::from_millis(20) };
        assert!(ours <= before + about && before < its + about && its <= now() + about, "{ours:?} {before:?} {its:?}");
        assert_eq!(started(child.id()), None, "it is not there any more");
    }

    #[test]
    fn the_system_has_a_version() {
        let version = system();
        assert!(version.contains('.') && version.bytes().any(|it| it.is_ascii_digit()), "{version}");
        assert_eq!(system(), version);
    }

    /// Nobody can change a variable while the other tests run, so this one has a process of its own.
    #[test]
    fn it_knows_the_time_zone() {
        const EIGHT_HOURS_BEHIND: &str = "HERE8";
        if env::var("TZ").is_ok_and(|it| it == EIGHT_HOURS_BEHIND) {
            return assert_eq!(ahead_of_utc(0), -8 * 3600);
        }
        let mut again = Command::new(env::current_exe().unwrap());
        again.args(["--exact", "sys::tests::it_knows_the_time_zone"]).env("TZ", EIGHT_HOURS_BEHIND);
        let said = String::from_utf8(again.output().unwrap().stdout).unwrap();
        assert!(said.contains("1 passed"), "{said}");
    }

    #[test]
    fn each_start_of_the_machine_has_a_name() {
        let name = start().unwrap();
        assert!(name.trim().len() > 30, "{name}");
        assert_eq!(start().unwrap(), name);
    }

    #[test]
    fn a_disk_has_some_free_space() {
        // Nobody can compile on less, and there is no disk like the second one.
        assert!((1 << 20..1 << 60).contains(&free_space(Path::new(".")).unwrap()));
        assert!(free_space(Path::new("/nowhere")).is_err());
    }
}
