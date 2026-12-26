//! What the standard library does not offer. macOS has a call for each thing, and Linux says it in the files of
//! `/proc`.
#![allow(unsafe_code)]

use std::mem::MaybeUninit;
use std::time::Duration;

#[cfg(target_os = "macos")]
pub(crate) use mac::*;
#[cfg(not(target_os = "macos"))]
pub(crate) use proc::*;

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

/// Both systems count what processors do in ticks. Nearly always there are 100 in a second.
fn from_ticks(ticks: u64) -> Duration {
    // SAFETY: it takes a number and gives another one.
    let in_a_second = u32::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) });
    Duration::from_secs(ticks) / in_a_second.unwrap_or(100).max(1)
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::mem::MaybeUninit;
    use std::ptr::null_mut;
    use std::sync::OnceLock;
    use std::time::Duration;

    use super::{Usage, from_ticks};

    /// The system cuts longer names of programs.
    pub(crate) const LONGEST_NAME: usize = 32;

    // From `notify.h`. They are part of the system library, but the `libc` crate does not have them.
    unsafe extern "C" {
        fn notify_register_check(name: *const c_char, token: *mut c_int) -> u32;
        fn notify_get_state(token: c_int, state: *mut u64) -> u32;
        fn notify_cancel(token: c_int) -> u32;
    }

    // From `mach_init.h`. The `libc` crate has them too, but it wants people to take them from another crate.
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn mach_host_self() -> u32;
    }

    /// Processor time that the whole machine has used since it started, whoever asked for it.
    pub(crate) fn machine_cpu() -> Option<Duration> {
        // There is a call that adds up the processors, but after a few questions in one second it repeats an old
        // answer, so that no program can spy on another. This one is always about now.
        static HOST: OnceLock<u32> = OnceLock::new();
        // SAFETY: it only gives the name of this machine.
        let host = *HOST.get_or_init(|| unsafe { mach_host_self() });
        let (mut processors, mut ticks, mut count) = (0, null_mut(), 0);
        let about = libc::PROCESSOR_CPU_LOAD_INFO;
        // SAFETY: the last three are live locals that the call fills in.
        let answer =
            unsafe { libc::host_processor_info(host, about, &raw mut processors, &raw mut ticks, &raw mut count) };
        if answer != libc::KERN_SUCCESS {
            return None;
        }
        let count = usize::try_from(count).ok()?;
        // SAFETY: it went well, so there are `count` numbers of 32 bits there. They are ours until we give them back.
        let numbers = unsafe { std::slice::from_raw_parts(ticks.cast::<u32>(), count) };
        // In user code, in the system, doing nothing, and in user code of low priority. The same for each processor.
        let used = numbers.chunks(4).map(|it| it.iter().map(|it| u64::from(*it)).sum::<u64>() - u64::from(it[2])).sum();
        // SAFETY: the kernel made this memory for us with that size, and nobody looks at it after this.
        unsafe { libc::vm_deallocate(mach_task_self_, ticks.addr(), count * size_of::<u32>()) };
        Some(from_ticks(used))
    }

    /// The bytes of a value of the kernel, as `sysctl` knows it.
    pub(super) fn sysctl(name: &CStr) -> Option<Vec<u8>> {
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

    /// Numbers of the kernel come in two sizes.
    pub(super) fn number(bytes: &[u8]) -> Option<u64> {
        match *bytes {
            [a, b, c, d] => Some(u32::from_ne_bytes([a, b, c, d]).into()),
            _ => Some(u64::from_ne_bytes(bytes.try_into().ok()?)),
        }
    }

    /// Memory that has been written to disk because it did not fit.
    pub(crate) fn swap() -> Option<u64> {
        // It is a structure of the kernel, and the memory in use is its third number.
        number(sysctl(c"vm.swapusage")?.get(16..24)?)
    }

    /// Memory that holds compressed memory.
    pub(crate) fn compressed() -> Option<u64> {
        number(&sysctl(c"vm.compressor_bytes_used")?)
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

    /// How many threads of a process have something to do right now, even if they have to wait for a processor to do
    /// it.
    pub(crate) fn running(process: u32) -> u64 {
        let mut info = MaybeUninit::<libc::proc_taskinfo>::zeroed();
        let size = size_of::<libc::proc_taskinfo>() as c_int;
        // SAFETY: this flavour writes a `proc_taskinfo`, and there is room for the `size` bytes of one.
        let written = unsafe {
            libc::proc_pidinfo(process.cast_signed(), libc::PROC_PIDTASKINFO, 0, info.as_mut_ptr().cast(), size)
        };
        // SAFETY: it started as zeroes, which are a valid value whether or not the call wrote anything.
        let running = unsafe { info.assume_init() }.pti_numrunning;
        if written == size { u64::try_from(running).unwrap_or(0) } else { 0 }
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

/// Where there is no `/proc`, nothing can be read.
#[cfg(not(target_os = "macos"))]
mod proc {
    use std::fs;
    use std::path::PathBuf;
    use std::time::Duration;

    use super::{Usage, from_ticks};

    /// The system cuts longer names of programs.
    pub(crate) const LONGEST_NAME: usize = 15;

    /// Processor time that the whole machine has used since it started, whoever asked for it.
    pub(crate) fn machine_cpu() -> Option<Duration> {
        let said = fs::read_to_string("/proc/stat").ok()?;
        let ticks: Vec<u64> = said.lines().next()?.split_whitespace().filter_map(|it| it.parse().ok()).collect();
        // In user code, in that of low priority, in the system, and in its two kinds of interruptions. Between them
        // there are two ways of doing nothing, and after them what other virtual machines took from this one.
        let used = [0, 1, 2, 5, 6].map(|it| ticks.get(it).copied());
        Some(from_ticks(used.into_iter().sum::<Option<u64>>()?))
    }

    /// Memory that has been written to disk because it did not fit.
    pub(crate) fn swap() -> Option<u64> {
        let about = fs::read_to_string("/proc/meminfo").ok()?;
        kilobytes(&about, "SwapTotal:")?.checked_sub(kilobytes(&about, "SwapFree:")?)
    }

    /// Nobody compresses memory here unless somebody asks for it, and then it counts as swap.
    pub(crate) fn compressed() -> Option<u64> {
        None
    }

    /// Every machine says in its own way how hot it is.
    pub(crate) fn thermal_level() -> Option<u64> {
        None
    }

    /// The processes that this one started and that are still there.
    pub(crate) fn children(of: u32) -> Vec<u32> {
        let lists = threads(of).filter_map(|it| fs::read_to_string(it.join("children")).ok());
        lists.flat_map(|it| it.split_whitespace().filter_map(|it| it.parse().ok()).collect::<Vec<_>>()).collect()
    }

    /// Every process of the machine.
    pub(crate) fn processes() -> Vec<u32> {
        let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
        entries.filter_map(|it| it.file_name().to_str()?.parse().ok()).collect()
    }

    /// The name of a program that is running, cut at 15 letters.
    pub(crate) fn name(process: u32) -> Option<String> {
        Some(fs::read_to_string(format!("/proc/{process}/comm")).ok()?.trim_end().to_owned())
    }

    /// What a process uses, if it is there.
    pub(crate) fn usage(process: u32) -> Option<Usage> {
        let stat = fs::read_to_string(format!("/proc/{process}/stat")).ok()?;
        // The name can have spaces and parentheses, so what counts is what follows the last one.
        let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        let field = |number: usize| fields.get(number)?.parse::<u64>().ok();
        // In user code and in the system: its own, and that of the children it waited for.
        let ticks = (11..15).map(field).sum::<Option<u64>>()?;
        Some(Usage { footprint: footprint(process), cpu: from_ticks(ticks), started: field(19)? })
    }

    /// A page that is only a copy of a file can be thrown away at any moment, so macOS does not charge it to anybody.
    /// We do the same here, to talk about the same thing. One that has ended has nothing any more.
    fn footprint(process: u32) -> u64 {
        let about = fs::read_to_string(format!("/proc/{process}/status")).unwrap_or_default();
        ["RssAnon:", "VmSwap:"].iter().filter_map(|it| kilobytes(&about, it)).sum()
    }

    /// How many threads of a process have something to do right now, even if they have to wait for a processor to do
    /// it.
    pub(crate) fn running(process: u32) -> u64 {
        let is_running = |thread: &PathBuf| {
            let stat = fs::read_to_string(thread.join("stat")).unwrap_or_default();
            stat.rsplit_once(')').is_some_and(|(_, state)| state.trim_start().starts_with('R'))
        };
        threads(process).filter(is_running).count() as u64
    }

    fn threads(process: u32) -> impl Iterator<Item = PathBuf> {
        fs::read_dir(format!("/proc/{process}/task")).into_iter().flatten().flatten().map(|it| it.path())
    }

    /// The number of bytes in a line such as `VmSwap:   12 kB`.
    fn kilobytes(about: &str, name: &str) -> Option<u64> {
        let line = about.lines().find_map(|line| line.strip_prefix(name))?;
        Some(line.trim().strip_suffix("kB")?.trim_end().parse::<u64>().ok()? * 1024)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::process::{Child, Command, Stdio};
    use std::time::Instant;

    use super::*;

    struct Killed(Child);

    impl Drop for Killed {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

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

    #[test]
    fn a_child_is_found_by_its_parent_and_by_its_name() {
        let child = Killed(Command::new("sleep").arg("60").spawn().unwrap());
        assert!(children(std::process::id()).contains(&child.0.id()));
        assert!(children(child.0.id()).is_empty());
        assert!(processes().contains(&child.0.id()));
        assert_eq!(name(child.0.id()).as_deref(), Some("sleep"));
    }

    #[test]
    fn whoever_works_wants_to_run_and_whoever_sleeps_does_not() {
        let start = |script| {
            let mut command = Command::new("perl");
            let mut child = Killed(command.args(["-e", script]).stdout(Stdio::piped()).spawn().unwrap());
            child.0.stdout.as_mut().unwrap().read_exact(&mut [0]).unwrap();
            child
        };
        let works = start("$| = 1; print 'x'; 1 while 1");
        assert!((0..20).all(|_| running(works.0.id()) == 1));
        let sleeps = start("$| = 1; print 'x'; sleep 60");
        std::thread::sleep(Duration::from_millis(50));
        // On a busy machine it may take a while to fall asleep.
        assert!((0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(5));
            running(sleeps.0.id()) == 0
        }));
        assert_eq!(running(u32::MAX >> 1), 0);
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
        while own_cpu() - start < Duration::from_millis(500) {}
        let ours = own_cpu() - start;
        let used = usage(std::process::id()).unwrap().cpu - before;
        // It is more if other tests wait for a program meanwhile.
        assert!(used > ours * 9 / 10, "{used:?} {ours:?}");
    }

    /// Others may be working too, so there is no saying how much it is at most, except for all the processors.
    #[test]
    fn what_the_whole_machine_uses_has_everybody_in_it() {
        let (before, began, start) = (machine_cpu().unwrap(), Instant::now(), own_cpu());
        while own_cpu() - start < Duration::from_millis(500) {}
        let (used, elapsed) = (machine_cpu().unwrap() - before, began.elapsed());
        let processors = u32::try_from(std::thread::available_parallelism().unwrap().get()).unwrap();
        assert!(used >= Duration::from_millis(450), "{used:?}");
        // Each processor counts in hundredths of a second.
        assert!(used <= (elapsed + Duration::from_millis(20)) * processors, "{used:?} in {elapsed:?}");
    }

    #[test]
    fn the_kernel_answers_what_it_knows() {
        assert!(load().unwrap() >= 0.0);
        assert!(swap().unwrap() < 1 << 50);
        assert_eq!(usage(u32::MAX >> 1), None);
        assert_eq!(name(u32::MAX >> 1), None);
        assert_eq!(children(u32::MAX >> 1), [0; 0]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_macos_says_how_hot_it_is_and_what_it_has_compressed() {
        assert_eq!(mac::sysctl(c"hw.memsize").unwrap().len(), 8);
        assert_eq!(mac::sysctl(c"hw.nothing_like_this"), None);
        assert!(thermal_level().unwrap() <= 4);
        assert!(compressed().unwrap() < 1 << 50);
        assert_eq!(mac::number(&7_u32.to_ne_bytes()), Some(7));
        assert_eq!(mac::number(&(1_u64 << 40).to_ne_bytes()), Some(1 << 40));
        assert_eq!(mac::number(&[1, 2, 3]), None);
    }
}
