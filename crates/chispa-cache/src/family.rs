//! Ends a program with all that it has started, and what they have started.
//!
//! **None of them is stopped first.** That would be the easy way to have nobody start another while we look, and we did
//! it like that. But while somebody in a process group is stopped, macOS can send SIGHUP to all of that group when one
//! of them ends. An editor or an agent that started Cargo is in it too, and most programs end of that signal. The
//! system does it when nobody in the group has a parent outside any more, and it counts wrong: when a program ends
//! whose parent has died, it [takes one away][count] that nobody had added. That is so where the first process of the
//! system, which gets those programs, is in the same session: with all that nobody has started from a terminal.
//!
//! So we go by a name that macOS gives to each process and to no other one later. Each has that of its parent too. But
//! one that has just been started, and becomes another program when its parent is not there any more, [gets the name of
//! the first process of the system][exec] in its place. So we also go by the version of whoever started it, which it
//! has as it was then until it ends, and nobody escapes by being started just before we came.
//!
//! Linux forgets who the parent was when it ends. But whoever asks for it with [`adopt`] gets all that its programs
//! leave, and so nobody escapes when we end with all that we have started.
//!
//! **Who has left before that goes on.** Some programs share a server, and whoever needs it first starts it: that can
//! be a build script of ours, and by now the builds of other worktrees use it too. A server goes to a session of its
//! own, and whoever started it does not wait for it. Stock Cargo leaves it there as well, however it ends.
//!
//! [count]:
//! https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/kern_proc.c#L3014
//! [exec]:
//! https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/kern_proc.c#L2758
#![allow(unsafe_code)]

use std::collections::HashSet;
use std::time::{Duration, Instant};
use std::{mem, process, thread};

/// Who is still there after this waits for a disk, and nobody can end it.
const TOO_LONG: Duration = Duration::from_secs(10);

const A_MOMENT: Duration = Duration::from_millis(2);

/// What macOS says of the session of a process that has ended.
const ENDED: i32 = -1;

/// A program with all that it has started, and what they have started.
#[derive(Default)]
struct Family {
    names: HashSet<u64>,
    versions: HashSet<u32>,
    /// The names of those that have left. What they start is not of the family either.
    left: HashSet<u64>,
}

impl Family {
    /// The family of a program that has been started in our session, given all those that there are now.
    fn of(first: &Process, ours: i32, all: &[Process]) -> Self {
        // One that has just ended has not left, and what it had started may still be there.
        let has_left = |it: &&Process| it.is_orphan && ![ours, ENDED].contains(&it.session);
        let left = all.iter().filter(has_left).map(|it| it.name).collect();
        let mut family = Self { left, ..Self::default() };
        family.add(first);
        family
    }

    fn has(&self, it: &Process) -> bool {
        let is_known = self.names.contains(&it.name) || self.names.contains(&it.parent);
        (is_known || self.versions.contains(&it.started_by)) && !self.left.contains(&it.name)
    }

    /// Whether we did not know this of it.
    fn add(&mut self, it: &Process) -> bool {
        // An older system says zero of everybody, and they are not all of this family.
        let is_new_version = it.version != 0 && self.versions.insert(it.version);
        self.names.insert(it.name) || is_new_version
    }
}

/// One that is there, or that has ended and nobody has waited for it.
struct Process {
    /// Others get it later.
    number: u32,
    name: u64,
    /// The name of its parent when it started, or when it became another program.
    parent: u64,
    /// It gets another one with each program that it becomes, and nobody else has any of them.
    version: u32,
    /// The version of whoever started it, as it was then.
    started_by: u32,
    /// The number of whoever began its session, or [`ENDED`].
    session: i32,
    /// Whether its parent has ended.
    is_orphan: bool,
    is_over: bool,
}

/// Ends a program with all that it has started, except who has left it. Of ourselves, only what we have started.
///
/// It has to be ours, and nobody may have waited for it: until then the number is still its own.
///
/// On Linux, what another program was starting at that very moment may escape. What we were starting does not, if
/// somebody has called [`adopt`] before.
pub(crate) fn end(program: u32) {
    // A later system may not say these names. Then what it had started goes on.
    let Some(first) = Process::of(program) else { return kill(program) };
    // SAFETY: it only takes a number, and zero is this process.
    let ours = unsafe { libc::getsid(0) };
    let (start, mut family, mut were_over) = (Instant::now(), Family::of(&first, ours, &Process::all()), false);
    while start.elapsed() < TOO_LONG {
        let all = Process::all();
        while all.iter().any(|it| family.has(it) && family.add(it)) {}
        let is_left = |it: &&Process| family.has(it) && !it.is_over && it.number != process::id();
        let left: Vec<_> = all.iter().filter(is_left).collect();
        left.iter().for_each(|it| kill(it.number));
        // One that was ending while we looked may have started another after we had the list.
        if mem::replace(&mut were_over, left.is_empty()) && left.is_empty() {
            return;
        }
        thread::sleep(A_MOMENT);
    }
}

/// From now on, what our programs leave when they end is ours, and not of the first process of the system. macOS says
/// whose it was without that.
pub(crate) fn adopt() {
    // SAFETY: it only takes numbers.
    #[cfg(target_os = "linux")]
    let _ = unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) };
}

/// Ends one program, which is never us.
fn kill(program: u32) {
    if program != process::id() {
        // SAFETY: it only takes numbers.
        let _ = unsafe { libc::kill(program.cast_signed(), libc::SIGKILL) };
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::mem::MaybeUninit;
    use std::ptr;

    use super::Process;
    use crate::sys;

    /// What the system says of a process. The names are not in what Apple describes for everybody, only in the source
    /// of the system: `proc_bsdinfowithuniqid`, in `proc_info_private.h`.
    #[repr(C)]
    struct Answer {
        known: libc::proc_bsdinfo,
        _program: [u8; 16],
        name: u64,
        parent: u64,
        version: u32,
        started_by: u32,
        _others: [u64; 2],
    }

    impl Process {
        pub(super) fn of(number: u32) -> Option<Self> {
            const WITH_NAMES: libc::c_int = 18;
            const THE_DEAD_TOO: u64 = 1;
            let mut answer = MaybeUninit::<Answer>::zeroed();
            let (process, size) = (number.cast_signed(), size_of::<Answer>());
            let room = libc::c_int::try_from(size).ok()?;
            // SAFETY: the buffer is a live local of the size that we say.
            let written =
                unsafe { libc::proc_pidinfo(process, WITH_NAMES, THE_DEAD_TOO, answer.as_mut_ptr().cast(), room) };
            // SAFETY: it is a structure of numbers that started as zeroes, which are a valid value.
            let Answer { known, name, parent, version, started_by, .. } = unsafe { answer.assume_init() };
            // The first process of the system gets those whose parent has ended.
            let (is_orphan, is_over) = (known.pbi_ppid == 1, known.pbi_status == libc::SZOMB);
            // SAFETY: it only takes a number.
            let session = unsafe { libc::getsid(process) };
            let it = Self { number, name, parent, version, started_by, session, is_orphan, is_over };
            (written == room).then_some(it)
        }

        /// All those of our user.
        pub(super) fn all() -> Vec<Self> {
            const OF_A_USER: u32 = 4;
            let user = sys::user();
            // SAFETY: without a buffer it only says how large one has to be for all that there are, and some more.
            let size = unsafe { libc::proc_listpids(OF_A_USER, user, ptr::null_mut(), 0) };
            let mut numbers = vec![0_u32; usize::try_from(size).unwrap_or(0) / size_of::<u32>()];
            let room = libc::c_int::try_from(size_of_val(numbers.as_slice())).unwrap_or(0);
            // SAFETY: it writes at most that many bytes there, in numbers of this size.
            unsafe { libc::proc_listpids(OF_A_USER, user, numbers.as_mut_ptr().cast(), room) };
            numbers.into_iter().filter(|it| *it != 0).filter_map(Self::of).collect()
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod linux {
    use std::collections::HashMap;
    use std::{fs, process};

    use super::Process;
    use crate::sys;

    /// What the system says of a process.
    struct Line {
        number: u32,
        parent: u32,
        session: i32,
        /// When it started, in hundredths of a second since the system did.
        started: u64,
        is_over: bool,
    }

    impl Line {
        fn of(number: u32) -> Option<Self> {
            let (_, words) = sys::line(number)?;
            let (parent, session) = (words.get(1)?.parse().ok()?, words.get(3)?.parse().ok()?);
            let (started, is_over) = (words.get(19)?.parse().ok()?, words.first()? == "Z");
            Some(Self { number, parent, session, started, is_over })
        }

        /// The number of a process is free again when it ends, but not in the same hundredth of a second.
        fn name(&self) -> u64 {
            (self.started << 32) | u64::from(self.number)
        }

        /// With the name of its parent. There are no versions here.
        fn process(&self, parent: u64) -> Process {
            let Self { number, session, is_over, .. } = *self;
            // We get those whose parent has ended. What we have started ourselves is in our session.
            let is_orphan = self.parent == process::id();
            Process { number, name: self.name(), parent, version: 0, started_by: 0, session, is_orphan, is_over }
        }
    }

    impl Process {
        pub(super) fn of(number: u32) -> Option<Self> {
            // Nobody asks for the parent of the first one.
            Line::of(number).map(|it| it.process(0))
        }

        /// All those that there are.
        pub(super) fn all() -> Vec<Self> {
            let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
            let numbers = entries.filter_map(|it| it.file_name().to_str()?.parse().ok());
            let lines: Vec<_> = numbers.filter_map(Line::of).collect();
            let names: HashMap<_, _> = lines.iter().map(|it| (it.number, it.name())).collect();
            lines.iter().map(|it| it.process(names.get(&it.parent).copied().unwrap_or(0))).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::io::{BufRead, BufReader, Read};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, ChildStdout, Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    /// What a test asks of itself in a process of its own.
    const ASKED: &str = "CHISPA_FAMILY_ASKED";

    /// All of a family are ended, so nobody else may ever be taken for one of them.
    #[test]
    fn nobody_else_is_of_the_family() {
        let one = |name, parent, version, started_by| Process {
            number: 0,
            name,
            parent,
            version,
            started_by,
            session: 0,
            is_orphan: false,
            is_over: false,
        };
        let mut family = Family::default();
        assert!(family.add(&one(7, 5, 70, 50)) && !family.add(&one(7, 5, 70, 50)));
        assert!(family.has(&one(8, 7, 80, 70)) && family.has(&one(8, 1, 81, 70)), "the second one has lost its parent");
        assert!(!family.has(&one(5, 1, 50, 10)), "who started it");
        assert!(!family.has(&one(9, 5, 90, 50)) && !family.has(&one(9, 1, 91, 50)), "what that one started later");
        assert!(family.add(&one(7, 5, 71, 50)) && family.has(&one(9, 1, 90, 71)), "it has become another program");

        let mut without_versions = Family::default();
        assert!(without_versions.add(&one(7, 5, 0, 0)) && without_versions.has(&one(8, 7, 0, 0)));
        assert!(!without_versions.has(&one(9, 1, 0, 0)));
    }

    #[test]
    fn who_has_left_is_not_of_the_family_any_more_nor_what_it_starts() {
        let one = |name, parent, session, is_orphan| Process {
            number: 0,
            name,
            parent,
            version: 0,
            started_by: 0,
            session,
            is_orphan,
            is_over: false,
        };
        // It can have ended by now, while what it had started goes on.
        let first = one(7, 5, ENDED, false);
        let all = [
            (one(8, 7, 80, true), false),
            (one(9, 8, 80, false), false),
            // One of these has only lost its parent, and the parent of the other is still there and waits for it.
            (one(10, 7, 70, true), true),
            (one(11, 7, 110, false), true),
            // The first of these two has just ended too.
            (one(12, 7, ENDED, true), true),
            (one(13, 12, 70, true), true),
        ];
        let (all, are_of_it): (Vec<_>, Vec<_>) = all.into_iter().unzip();
        let mut family = Family::of(&first, 70, &all);
        while all.iter().any(|it| family.has(it) && family.add(it)) {}
        assert_eq!(all.iter().map(|it| family.has(it)).collect::<Vec<_>>(), are_of_it);
    }

    /// Its number is free again when it ends. Whoever gets it next has nothing to do with us, and nobody may end them.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_says_when_a_process_started_besides_its_number() {
        let us = Process::of(process::id()).unwrap();
        assert_eq!(us.name & u64::from(u32::MAX), u64::from(process::id()));
        assert_ne!(us.name >> 32, 0, "the system has been running for a while");
    }

    /// A shell in a group of its own, and all that comes out of it and of what it starts.
    fn shell(script: &str) -> (Child, BufReader<ChildStdout>) {
        let mut shell = Command::new("/bin/sh");
        let mut shell = shell.args(["-c", script]).stdout(Stdio::piped()).process_group(0).spawn().unwrap();
        let output = BufReader::new(shell.stdout.take().unwrap());
        (shell, output)
    }

    fn line(output: &mut impl BufRead) -> String {
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        line.trim().to_owned()
    }

    /// What comes until nobody has it open any more.
    fn rest(mut output: impl Read) -> String {
        let mut rest = String::new();
        output.read_to_string(&mut rest).unwrap();
        rest
    }

    /// Runs one of these tests in a process of its own, because it ends all that its process has started.
    fn apart(test: &str) {
        let mut us = Command::new(env::current_exe().unwrap());
        us.args(["--exact", &format!("family::tests::{test}"), "--nocapture"]);
        let output = us.env(ASKED, "1").process_group(0).output().unwrap();
        let said = [&output.stdout, &output.stderr].map(|it| String::from_utf8_lossy(it)).concat();
        assert!(output.status.success() && said.contains("we go on"), "{said}");
    }

    #[test]
    fn whoever_ends_takes_what_it_started_with_it() {
        // Others are started from here at the same time, so there is one between.
        let (mut shell, mut output) = shell("(/bin/sleep 60 & echo ready; wait) & wait");
        assert_eq!(line(&mut output), "ready");
        end(shell.id());
        assert_eq!(rest(output), "");
        shell.wait().unwrap();
    }

    /// All that comes out of us and of what we start has to end with us, so whoever reads it does not wait.
    #[test]
    fn nobody_stays_when_we_end_with_all_that_we_have_started() {
        if env::var_os(ASKED).is_some() {
            adopt();
            // Only Linux gives us what somebody left before.
            let left = if cfg!(target_os = "linux") { "(/bin/sleep 60 &);" } else { "" };
            // Not for ever: if nobody ended it, it would take the machine with it.
            let many = "i=0; while [ $i -lt 1000 ]; do /bin/sleep 60 & i=$((i+1)); done; wait";
            let script = format!("{left} echo ready >&2; {many}");
            let mut shell = Command::new("/bin/sh").args(["-c", &script]).stderr(Stdio::piped()).spawn().unwrap();
            assert_eq!(line(&mut BufReader::new(shell.stderr.take().unwrap())), "ready");
            end(process::id());
            shell.wait().unwrap();
            println!("\nwe go on");
            return;
        }
        for _ in 0..10 {
            let started = Instant::now();
            apart("nobody_stays_when_we_end_with_all_that_we_have_started");
            assert!(started.elapsed() < Duration::from_secs(40), "somebody was there until the end");
        }
    }

    /// The first build that needs the server of sccache starts it, and by now those of other worktrees use it too. To
    /// have a session of its own is not enough: what a script still waits for ends with us.
    #[test]
    fn a_server_for_others_goes_on_and_what_a_script_waits_for_does_not() {
        if env::var_os(ASKED).is_none() {
            return apart("a_server_for_others_goes_on_and_what_a_script_waits_for_does_not");
        }
        adopt();
        // Each goes to a session of its own, says its number, and holds nothing that somebody may be reading.
        let one = |name: &str| {
            let says = format!("syswrite STDOUT, \"{name} $$\\n\"; close STDOUT; close STDERR");
            format!("perl -MPOSIX=setsid -e 'setsid; {says}; sleep 60'")
        };
        // Whoever started the first one has ended before the second one starts.
        let (mut script, mut output) = shell(&format!("({} &); {} & wait", one("server"), one("worker")));
        let mut said = [line(&mut output), line(&mut output)];
        said.sort_unstable();
        let [server, worker] = said.map(|it| it.split_once(' ').unwrap().1.parse().unwrap());
        end(process::id());
        script.wait().unwrap();
        let is_there = |it| Process::of(it).is_some_and(|it| !it.is_over);
        assert_eq!((is_there(server), is_there(worker)), (true, false));
        kill(server);
        println!("\nwe go on");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn one_that_is_just_starting_does_not_escape() {
        for _ in 0..10 {
            let (mut shell, mut output) = shell("echo ready; while :; do /bin/sleep 5 & done");
            assert_eq!(line(&mut output), "ready");
            let started = Instant::now();
            end(shell.id());
            shell.wait().unwrap();
            assert_eq!(rest(output), "");
            assert!(started.elapsed() < Duration::from_secs(4), "somebody was there until the end");
        }
    }

    /// It can only go wrong where the first process of the system is in our session. That is so on GitHub's machines.
    #[test]
    fn whoever_started_it_goes_on() {
        let many = "i=0; while [ $i -lt 200 ]; do /bin/sleep 60 & i=$((i+1)); done; echo ready; wait";
        for _ in 0..3 {
            let script = format!("trap 'echo we have to go' HUP; (({many}) & wait) & echo $!; wait; wait; echo fine");
            let (mut other, mut output) = shell(&script);
            let theirs = line(&mut output).parse().unwrap();
            assert_eq!(line(&mut output), "ready");
            end(theirs);
            assert_eq!(rest(output), "fine\n");
            assert!(other.wait().unwrap().success());
        }
    }
}
