//! The system calls that the standard library does not offer. Most of them only exist on macOS, and
//! elsewhere there is nothing to read.
#![allow(unsafe_code)]

use std::mem::MaybeUninit;
use std::time::Duration;

#[cfg(target_os = "macos")]
pub(crate) use mac::*;
#[cfg(not(target_os = "macos"))]
pub(crate) use nowhere::*;

/// What a process uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Usage {
    /// Memory that the system charges to it, in bytes: its physical footprint.
    pub(crate) footprint: u64,
    /// Processor time of it and of the children it waited for.
    pub(crate) cpu: Duration,
    /// When it started, on a clock that only serves to compare two of these.
    pub(crate) started: u64,
}

/// Load average of the last minute.
pub(crate) fn load() -> Option<f64> {
    let mut load = 0.0;
    // SAFETY: there is room for the one number that we ask for.
    (unsafe { libc::getloadavg(&raw mut load, 1) } == 1).then_some(load)
}

/// Processor time that all our threads have used, without that of the programs we started.
pub(crate) fn own_cpu() -> Duration {
    let mut usage = MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: the call fills in the structure that the pointer leads to.
    unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
    // SAFETY: it started as zeroes, which are a valid value.
    let usage = unsafe { usage.assume_init() };
    // The microseconds are of one type on macOS and of another on Linux.
    let duration = |time: libc::timeval| {
        let micros = u64::try_from(time.tv_usec).unwrap_or(0);
        Duration::from_secs(time.tv_sec.cast_unsigned()) + Duration::from_micros(micros)
    };
    duration(usage.ru_utime) + duration(usage.ru_stime)
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::mem::MaybeUninit;
    use std::ptr::null_mut;
    use std::sync::OnceLock;
    use std::time::Duration;

    use super::Usage;

    // From `notify.h`. They are part of the system library, but the `libc` crate does not have them.
    unsafe extern "C" {
        fn notify_register_check(name: *const c_char, token: *mut c_int) -> u32;
        fn notify_get_state(token: c_int, state: *mut u64) -> u32;
        fn notify_cancel(token: c_int) -> u32;
    }

    /// The bytes of a value of the kernel, as `sysctl` knows it.
    pub(crate) fn sysctl(name: &CStr) -> Option<Vec<u8>> {
        let mut size = 0;
        // SAFETY: the name ends in a zero, and with no place for the value the call only says how long it is.
        if unsafe { libc::sysctlbyname(name.as_ptr(), null_mut(), &raw mut size, null_mut(), 0) } != 0 {
            return None;
        }
        let mut value = vec![0_u8; size];
        // SAFETY: as before, and there is room for the `size` bytes that it may write.
        let read =
            unsafe { libc::sysctlbyname(name.as_ptr(), value.as_mut_ptr().cast(), &raw mut size, null_mut(), 0) };
        value.truncate(size);
        (read == 0).then_some(value)
    }

    /// How hot the machine is, from 0 to 4.
    pub(crate) fn thermal_level() -> Option<u64> {
        let (mut token, mut level) = (0, 0);
        // SAFETY: the name ends in a zero, and the token is a live local that the call fills in.
        if unsafe { notify_register_check(c"com.apple.system.thermalpressurelevel".as_ptr(), &raw mut token) } != 0 {
            return None;
        }
        // SAFETY: the token is the one we just got, and the level is a live local that the call fills in.
        let read = unsafe { notify_get_state(token, &raw mut level) };
        // SAFETY: the token is ours and nobody uses it after this.
        unsafe { notify_cancel(token) };
        (read == 0).then_some(level)
    }

    /// The processes that this one started and that are still there.
    pub(crate) fn children(of: u32) -> Vec<u32> {
        // SAFETY: the buffer has the size that we say.
        list(|buffer, size| unsafe { libc::proc_listchildpids(of.cast_signed(), buffer, size) })
    }

    /// Every process of the machine.
    pub(crate) fn processes() -> Vec<u32> {
        // SAFETY: the buffer has the size that we say.
        list(|buffer, size| unsafe { libc::proc_listallpids(buffer, size) })
    }

    /// Makes room until everything fits. The calls say how many numbers they wrote.
    fn list(fill: impl Fn(*mut c_void, c_int) -> c_int) -> Vec<u32> {
        let mut found = vec![0_u32; 1024];
        loop {
            let size = c_int::try_from(size_of_val(found.as_slice())).unwrap_or(c_int::MAX);
            let count = usize::try_from(fill(found.as_mut_ptr().cast(), size)).unwrap_or(0);
            if count < found.len() {
                found.truncate(count);
                return found;
            }
            found.resize(found.len() * 2, 0);
        }
    }

    /// The name of a program that is running, cut at 32 letters.
    pub(crate) fn name(process: u32) -> Option<String> {
        let mut name = [0_u8; 64];
        // SAFETY: the buffer has the size that we say.
        let length = unsafe { libc::proc_name(process.cast_signed(), name.as_mut_ptr().cast(), 64) };
        let name = name.get(..usize::try_from(length).ok()?)?;
        (!name.is_empty()).then(|| String::from_utf8_lossy(name).into_owned())
    }

    /// What a process uses, if it is there and it is ours.
    pub(crate) fn usage(process: u32) -> Option<Usage> {
        let mut info = MaybeUninit::<libc::rusage_info_v4>::zeroed();
        // SAFETY: this flavour fills in a `rusage_info_v4`, which is what the pointer leads to.
        let read =
            unsafe { libc::proc_pid_rusage(process.cast_signed(), libc::RUSAGE_INFO_V4, info.as_mut_ptr().cast()) };
        if read != 0 {
            return None;
        }
        // SAFETY: it started as zeroes, which are a valid value, and the call has filled it in.
        let info = unsafe { info.assume_init() };
        let ticks = info.ri_user_time + info.ri_system_time + info.ri_child_user_time + info.ri_child_system_time;
        Some(Usage { footprint: info.ri_phys_footprint, cpu: duration(ticks), started: info.ri_proc_start_abstime })
    }

    /// Whether a process has something to do right now, even if it has to wait for a processor to do it.
    pub(crate) fn is_busy(process: u32) -> bool {
        let mut info = MaybeUninit::<libc::proc_taskinfo>::zeroed();
        let size = size_of::<libc::proc_taskinfo>() as c_int;
        // SAFETY: this flavour writes a `proc_taskinfo`, and there is room for the `size` bytes of one.
        let written = unsafe {
            libc::proc_pidinfo(process.cast_signed(), libc::PROC_PIDTASKINFO, 0, info.as_mut_ptr().cast(), size)
        };
        // SAFETY: it started as zeroes, which are a valid value whether or not the call wrote anything.
        written == size && unsafe { info.assume_init() }.pti_numrunning > 0
    }

    /// The kernel counts time in ticks. On Apple silicon there are 24 million in a second.
    fn duration(ticks: u64) -> Duration {
        static PER_SECOND: OnceLock<u64> = OnceLock::new();
        let per_second = *PER_SECOND.get_or_init(|| {
            let frequency = sysctl(c"hw.tbfrequency").and_then(|it| Some(u64::from_ne_bytes(it.try_into().ok()?)));
            frequency.unwrap_or(1_000_000_000)
        });
        Duration::from_nanos((u128::from(ticks) * 1_000_000_000 / u128::from(per_second)) as u64)
    }
}

#[cfg(not(target_os = "macos"))]
mod nowhere {
    use std::ffi::CStr;

    use super::Usage;

    pub(crate) fn sysctl(_: &CStr) -> Option<Vec<u8>> {
        None
    }

    pub(crate) fn thermal_level() -> Option<u64> {
        None
    }

    pub(crate) fn children(_: u32) -> Vec<u32> {
        Vec::new()
    }

    pub(crate) fn processes() -> Vec<u32> {
        Vec::new()
    }

    pub(crate) fn name(_: u32) -> Option<String> {
        None
    }

    pub(crate) fn usage(_: u32) -> Option<Usage> {
        None
    }

    pub(crate) fn is_busy(_: u32) -> bool {
        false
    }
}

#[cfg(test)]
mod tests_everywhere {
    use std::process::Command;
    use std::time::Instant;

    use super::*;

    #[test]
    fn our_own_time_does_not_include_that_of_others() {
        let burn = "$t = (times)[0]; 1 while (times)[0] - $t < 1.5";
        assert!(Command::new("perl").args(["-e", burn]).status().unwrap().success());
        let started = Instant::now();
        while own_cpu() < Duration::from_millis(1) && started.elapsed() < Duration::from_secs(5) {}
        assert!(own_cpu() >= Duration::from_millis(1));
        let (before, started) = (own_cpu(), Instant::now());
        assert!(Command::new("perl").args(["-e", burn]).status().unwrap().success());
        // Other tests use some at the same time.
        assert!(own_cpu() - before < started.elapsed() * 16);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::io::Read;
    use std::process::{Child, Command, Stdio};

    use super::*;

    struct Killed(Child);

    impl Drop for Killed {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn a_child_is_found_by_its_parent_and_by_its_name() {
        let child = Killed(Command::new("sleep").arg("60").spawn().unwrap());
        assert!(children(std::process::id()).contains(&child.0.id()));
        assert!(children(child.0.id()).is_empty());
        assert!(processes().contains(&child.0.id()));
        assert_eq!(name(child.0.id()).as_deref(), Some("sleep"));
    }

    #[test]
    fn whoever_works_is_busy_and_whoever_sleeps_is_not() {
        let start = |script| {
            let mut command = Command::new("perl");
            let mut child = Killed(command.args(["-e", script]).stdout(Stdio::piped()).spawn().unwrap());
            child.0.stdout.as_mut().unwrap().read_exact(&mut [0]).unwrap();
            child
        };
        let works = start("$| = 1; print 'x'; 1 while 1");
        assert!((0..20).all(|_| is_busy(works.0.id())));
        let sleeps = start("$| = 1; print 'x'; sleep 60");
        std::thread::sleep(Duration::from_millis(50));
        // On a busy machine it may take a while to fall asleep.
        assert!((0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(5));
            !is_busy(sleeps.0.id())
        }));
        assert!(!is_busy(u32::MAX >> 1));
    }

    #[test]
    fn memory_in_use_is_charged_to_the_process() {
        let script = "$x = 'a' x 67108864; $| = 1; print 'x'; sleep 60";
        let mut child = Killed(Command::new("perl").args(["-e", script]).stdout(Stdio::piped()).spawn().unwrap());
        child.0.stdout.as_mut().unwrap().read_exact(&mut [0]).unwrap();
        let usage_of_child = usage(child.0.id()).unwrap();
        assert!((64 << 20..256 << 20).contains(&usage_of_child.footprint), "{usage_of_child:?}");
        assert!(usage_of_child.started > usage(std::process::id()).unwrap().started);
    }

    /// The kernel answers in ticks of its own clock, which are not nanoseconds on Apple silicon.
    #[test]
    fn processor_time_is_real_time() {
        let before = usage(std::process::id()).unwrap().cpu;
        let start = own_cpu();
        while own_cpu() - start < Duration::from_millis(100) {}
        let ours = own_cpu() - start;
        let used = usage(std::process::id()).unwrap().cpu - before;
        // It is more if other tests wait for a program meanwhile.
        assert!(used > ours * 9 / 10, "{used:?} {ours:?}");
    }

    #[test]
    fn the_kernel_answers_what_it_knows() {
        assert_eq!(sysctl(c"hw.memsize").unwrap().len(), 8);
        assert_eq!(sysctl(c"hw.nothing_like_this"), None);
        assert!(thermal_level().unwrap() <= 4);
        assert!(load().unwrap() >= 0.0);
        assert_eq!(usage(u32::MAX >> 1), None);
        assert_eq!(name(u32::MAX >> 1), None);
    }
}
