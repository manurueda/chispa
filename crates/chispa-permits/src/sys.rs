//! What the standard library does not offer: locks on some bytes of a file, sleep that ends when a file
//! changes or a process dies, and what the system says about its memory and its processes.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::ops::Range;
use std::os::fd::AsRawFd;
use std::time::Duration;

pub(crate) use system::{Watch, is_stopped, lock_within, pressure};

/// Locks some bytes of a file, unless somebody else has any of them.
///
/// The lock belongs to the open file and not to the process, so two threads can keep each other out, and
/// opening and closing the same file elsewhere does no harm. It ends when the file is closed, which the
/// kernel does for whoever dies.
pub(crate) fn try_lock(file: &File, bytes: Range<u64>) -> io::Result<bool> {
    match control(file, libc::F_OFD_SETLK, &mut lock(libc::F_WRLCK as _, bytes)) {
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
        done => done.map(|()| true),
    }
}

pub(crate) fn unlock(file: &File, bytes: Range<u64>) -> io::Result<()> {
    control(file, libc::F_OFD_SETLK, &mut lock(libc::F_UNLCK as _, bytes))
}

/// Whether somebody else has any of these bytes.
pub(crate) fn is_locked(file: &File, bytes: Range<u64>) -> io::Result<bool> {
    let mut lock = lock(libc::F_WRLCK as _, bytes);
    control(file, libc::F_OFD_GETLK, &mut lock)?;
    Ok(lock.l_type != libc::F_UNLCK as _)
}

fn lock(kind: libc::c_short, bytes: Range<u64>) -> libc::flock {
    // SAFETY: it is a plain structure of numbers, and zeroes are a valid value for all of them.
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = kind;
    lock.l_whence = libc::SEEK_SET as _;
    lock.l_start = bytes.start.cast_signed();
    lock.l_len = (bytes.end - bytes.start).cast_signed();
    lock
}

fn control(file: &File, command: libc::c_int, lock: &mut libc::flock) -> io::Result<()> {
    // SAFETY: the file is open, and all the commands that we use take a pointer to this structure.
    check(unsafe { libc::fcntl(file.as_raw_fd(), command, &raw mut *lock) }).map(drop)
}

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result == -1 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

/// Time since the machine started, not counting when it was asleep. It is the same for every process.
pub(crate) fn now() -> Duration {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the pointer comes from a live local of the type that the call fills in.
    unsafe { libc::clock_gettime(system::CLOCK, &raw mut time) };
    Duration::from_secs(time.tv_sec.cast_unsigned()) + Duration::from_nanos(time.tv_nsec.cast_unsigned())
}

/// Physical memory in bytes.
pub(crate) fn memory() -> io::Result<u64> {
    // SAFETY: it takes no pointers.
    let number = |name| u64::try_from(unsafe { libc::sysconf(name) }).map_err(|_| io::Error::last_os_error());
    Ok(number(libc::_SC_PHYS_PAGES)? * number(libc::_SC_PAGESIZE)?)
}

#[cfg(target_os = "macos")]
mod system {
    use std::mem::MaybeUninit;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::ptr;

    use super::*;
    use crate::Pressure;

    pub(super) const CLOCK: libc::clockid_t = libc::CLOCK_UPTIME_RAW;

    fn timespec(time: Duration) -> libc::timespec {
        libc::timespec { tv_sec: time.as_secs().cast_signed(), tv_nsec: time.subsec_nanos().into() }
    }

    /// Waits for some bytes of a file and locks them. Says `false` if time is up first, or if a signal
    /// comes in between.
    pub(crate) fn lock_within(file: &File, bytes: Range<u64>, limit: Duration) -> io::Result<bool> {
        /// These two are in the system's `fcntl.h`, but not in the libc crate.
        const F_OFD_SETLKWTIMEOUT: libc::c_int = 93;
        #[repr(C)]
        struct TimedLock {
            lock: libc::flock,
            limit: libc::timespec,
        }
        // No time at all would mean all the time in the world.
        let limit = timespec(limit.max(Duration::from_nanos(1)));
        let mut request = TimedLock { lock: lock(libc::F_WRLCK, bytes), limit };
        // SAFETY: the file is open, and this command takes a pointer to this structure.
        match check(unsafe { libc::fcntl(file.as_raw_fd(), F_OFD_SETLKWTIMEOUT, &raw mut request) }) {
            Ok(_) => Ok(true),
            Err(error) if matches!(error.kind(), io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Sleeps until somebody writes to a file or one of some processes dies.
    pub(crate) struct Watch {
        queue: OwnedFd,
        /// Each process is asked for only once. If it is gone, that wakes us up, and must not do so again.
        processes: Vec<u32>,
    }

    impl Watch {
        /// From now on, nothing that is written goes unseen.
        pub(crate) fn new(file: &File) -> io::Result<Self> {
            // SAFETY: it takes no pointers.
            let queue = check(unsafe { libc::kqueue() })?;
            // SAFETY: we have just opened it, and nobody else knows about it.
            let watch = Self { queue: unsafe { OwnedFd::from_raw_fd(queue) }, processes: Vec::new() };
            let written = event(file.as_raw_fd().cast_unsigned(), libc::EVFILT_VNODE, libc::EV_CLEAR, libc::NOTE_WRITE);
            watch.ask(&[written], &mut [], Duration::ZERO)?;
            Ok(watch)
        }

        /// It may also wake up for no reason, so look again before believing anything.
        pub(crate) fn sleep(&mut self, processes: impl Iterator<Item = u32>, limit: Duration) -> io::Result<()> {
            let new: Vec<_> = processes.filter(|it| !self.processes.contains(it)).collect();
            let died = |it: &u32| event(*it, libc::EVFILT_PROC, libc::EV_ONESHOT, libc::NOTE_EXIT);
            let changes: Vec<_> = new.iter().map(died).collect();
            self.processes.extend(new);
            // With room for all of them, one that is gone already comes back as something that happened.
            let mut happened = vec![event(0, 0, 0, 0); changes.len() + 1];
            match self.ask(&changes, &mut happened, limit) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(()),
                done => done,
            }
        }

        fn ask(&self, changes: &[libc::kevent], happened: &mut [libc::kevent], limit: Duration) -> io::Result<()> {
            let length = |it: usize| libc::c_int::try_from(it).unwrap_or(libc::c_int::MAX);
            let (changed, room, limit) = (length(changes.len()), length(happened.len()), timespec(limit));
            // SAFETY: the queue is open, both lists go with their length, and the limit is a live local.
            let result = unsafe {
                libc::kevent(
                    self.queue.as_raw_fd(),
                    changes.as_ptr(),
                    changed,
                    happened.as_mut_ptr(),
                    room,
                    &raw const limit,
                )
            };
            check(result).map(drop)
        }
    }

    fn event(what: u32, filter: i16, flags: u16, notes: u32) -> libc::kevent {
        let flags = libc::EV_ADD | flags;
        libc::kevent { ident: what as usize, filter, flags, fflags: notes, data: 0, udata: ptr::null_mut() }
    }

    /// How the system says that its memory is.
    pub(crate) fn pressure() -> Pressure {
        let mut level: libc::c_int = 0;
        let mut size = size_of_val(&level);
        let name = c"kern.memorystatus_vm_pressure_level".as_ptr();
        // SAFETY: the name ends in a zero, and the level is a live local of the size that we say.
        unsafe { libc::sysctlbyname(name, (&raw mut level).cast(), &raw mut size, ptr::null_mut(), 0) };
        // If it does not say, the level is still zero.
        match level {
            ..=1 => Pressure::Normal,
            2..=3 => Pressure::Warning,
            4.. => Pressure::Critical,
        }
    }

    /// Whether somebody has stopped a process, as Ctrl-Z does.
    pub(crate) fn is_stopped(process: u32) -> bool {
        let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
        let size = libc::c_int::try_from(size_of_val(&info)).unwrap_or(0);
        let what = libc::PROC_PIDTBSDINFO;
        // SAFETY: the buffer is a live local of the size that we say.
        unsafe { libc::proc_pidinfo(process.cast_signed(), what, 0, info.as_mut_ptr().cast(), size) };
        // SAFETY: it is a structure of numbers that started as zeroes, which are a valid value.
        unsafe { info.assume_init() }.pbi_status == libc::SSTOP
    }
}

/// Without those calls, we look every now and then.
#[cfg(not(target_os = "macos"))]
mod system {
    use std::time::Instant;
    use std::{fs, thread};

    use super::*;
    use crate::Pressure;

    pub(super) const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
    const OFTEN: Duration = Duration::from_millis(5);

    pub(crate) fn lock_within(file: &File, bytes: Range<u64>, limit: Duration) -> io::Result<bool> {
        let start = Instant::now();
        while !try_lock(file, bytes.clone())? {
            let left = limit.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Ok(false);
            }
            thread::sleep(left.min(OFTEN));
        }
        Ok(true)
    }

    pub(crate) struct Watch;

    impl Watch {
        pub(crate) fn new(_: &File) -> io::Result<Self> {
            Ok(Self)
        }

        pub(crate) fn sleep(&mut self, _: impl Iterator<Item = u32>, limit: Duration) -> io::Result<()> {
            thread::sleep(limit.min(OFTEN));
            Ok(())
        }
    }

    pub(crate) fn pressure() -> Pressure {
        Pressure::Normal
    }

    /// Whether somebody has stopped a process, as Ctrl-Z does, or a debugger.
    pub(crate) fn is_stopped(process: u32) -> bool {
        let line = fs::read(format!("/proc/{process}/stat")).unwrap_or_default();
        // Its name is between parentheses, and it can have some of its own, and be cut in the middle of a letter.
        let after_name = line.rsplit(|it| *it == b')').next().unwrap_or_default();
        matches!(after_name, [b' ', b'T' | b't', ..])
    }
}

#[cfg(test)]
mod tests {
    use std::iter;
    use std::os::unix::fs::FileExt;
    use std::process::{Child, Command};
    use std::thread;
    use std::time::Instant;

    use super::*;

    const SOON: Duration = Duration::from_millis(30);
    const LATE: Duration = Duration::from_secs(20);

    fn twice() -> (File, File) {
        let file = tempfile::NamedTempFile::new().unwrap();
        (file.reopen().unwrap(), file.reopen().unwrap())
    }

    /// A process that does nothing, and that is killed when this goes. If a test fails, that is also when.
    struct Sleeper(Child);

    impl Sleeper {
        fn start() -> Self {
            Self(Command::new("sleep").arg("60").spawn().unwrap())
        }
    }

    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// How long it takes.
    fn time(what: impl FnOnce()) -> Duration {
        let start = Instant::now();
        what();
        start.elapsed()
    }

    #[test]
    fn a_lock_belongs_to_an_open_file_and_ends_with_it() {
        let (ours, theirs) = twice();
        assert!(try_lock(&ours, 4..6).unwrap());
        assert!(!try_lock(&theirs, 5..7).unwrap());
        assert!(is_locked(&theirs, 5..6).unwrap() && !is_locked(&theirs, 6..7).unwrap());
        assert!(!is_locked(&ours, 4..6).unwrap(), "our own keep nobody out but others");
        unlock(&ours, 5..6).unwrap();
        assert!(try_lock(&theirs, 5..7).unwrap() && is_locked(&theirs, 4..5).unwrap());
        drop(ours);
        // Not always at once: a process that another test is starting shares our open files for a moment.
        assert!((0..200).any(|_| !is_locked(&theirs, 4..5).unwrap() || {
            thread::sleep(SOON / 3);
            false
        }));
    }

    #[test]
    fn waiting_for_a_lock_ends_when_it_is_free_or_when_time_is_up() {
        let (ours, theirs) = twice();
        assert!(try_lock(&ours, 0..1).unwrap());
        assert!(time(|| assert!(!lock_within(&theirs, 0..1, SOON).unwrap())) >= SOON);
        // In a thread, because the kernel takes no time at all for all the time in the world.
        let (done, wait) = std::sync::mpsc::channel();
        let another = theirs.try_clone().unwrap();
        thread::spawn(move || done.send(lock_within(&another, 0..1, Duration::ZERO).unwrap()));
        assert_eq!(wait.recv_timeout(LATE / 10), Ok(false));
        let release = thread::spawn(move || {
            thread::sleep(SOON);
            drop(ours);
        });
        assert!(time(|| assert!(lock_within(&theirs, 0..1, LATE).unwrap())) < LATE / 2);
        release.join().unwrap();
    }

    #[test]
    fn a_watch_sees_what_is_written_even_before_it_sleeps() {
        let (ours, theirs) = twice();
        let mut watch = Watch::new(&ours).unwrap();
        theirs.write_all_at(b"x", 0).unwrap();
        assert!(time(|| watch.sleep(iter::empty(), LATE).unwrap()) < LATE / 2);
    }

    #[test]
    fn a_watch_sees_a_process_die_and_is_not_kept_awake_by_one_that_is_gone() {
        let (ours, _theirs) = twice();
        let mut watch = Watch::new(&ours).unwrap();
        let sleeper = Sleeper::start();
        let process = sleeper.0.id();
        let killer = thread::spawn(|| {
            thread::sleep(SOON);
            drop(sleeper);
        });
        assert!(time(|| watch.sleep(iter::once(process), LATE).unwrap()) < LATE / 2);
        killer.join().unwrap();

        let mut other = Watch::new(&ours).unwrap();
        assert!(time(|| other.sleep(iter::once(process), LATE).unwrap()) < LATE / 2, "it was gone already");
        #[cfg(target_os = "macos")]
        assert!(time(|| other.sleep(iter::once(process), SOON).unwrap()) >= SOON, "and we know it");
    }

    #[test]
    fn it_knows_who_is_stopped() {
        let sleeper = Sleeper::start();
        let process = sleeper.0.id();
        let signal = |name| Command::new("kill").args([name, process.to_string().as_str()]).status().unwrap();
        let becomes = |stopped| {
            (0..200).any(|_| {
                thread::sleep(SOON / 10);
                is_stopped(process) == stopped
            })
        };
        assert!(!is_stopped(process));
        assert!(signal("-STOP").success() && becomes(true));
        assert!(signal("-CONT").success() && becomes(false));
    }

    #[test]
    fn the_clock_advances_and_the_machine_has_memory() {
        let before = now();
        thread::sleep(SOON);
        let passed = now() - before;
        assert!(passed >= SOON && passed < LATE, "{passed:?}");
        assert!(memory().unwrap() >= 1 << 30);
        // Whatever it says today, it has to say something.
        println!("{:?}", pressure());
    }
}
