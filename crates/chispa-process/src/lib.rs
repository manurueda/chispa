//! Runs a program to its end, or stops it with everything it started.

#![deny(unsafe_code)]

mod signals;
mod sys;

pub use signals::stop_when_asked;

use std::io::{self, PipeReader, PipeWriter, Read};
use std::os::unix::process::{CommandExt, parent_id};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// How often we look whether somebody asked to stop, when the program says nothing.
const TICK: Duration = Duration::from_millis(20);

/// How a program ended, and what it cost with everything it waited for.
#[derive(Debug, Clone, Copy)]
pub struct Ended {
    /// Its exit code, or the signal that killed it.
    pub status: ExitStatus,
    /// Processor time in user code.
    pub user: Duration,
    /// Processor time in the system.
    pub system: Duration,
    /// Memory of the largest single process at its peak, in bytes. Not the sum of all of them.
    pub largest_process: u64,
}

impl Ended {
    /// Processor time, wherever it was spent.
    pub fn cpu_seconds(&self) -> f64 {
        (self.user + self.system).as_secs_f64()
    }
}

/// Runs a program and hands over what it prints, line by line, standard output and error together
/// and in order. It gets no input.
///
/// It runs in a process group of its own. Once `stop` is set, the whole group is killed. If it ends
/// normally, what it left running stays, as it would from a shell, and we do not wait for it.
pub fn run(mut command: Command, stop: &AtomicBool, line: &mut dyn FnMut(&str)) -> io::Result<Ended> {
    let (group, output) = start(&mut command, |command, input| {
        command.stdout(input.try_clone()?).stderr(input);
        Ok(())
    })?;
    // It holds our copies of the writing end, and the output only ends when every copy is closed.
    drop(command);
    follow(&mut Group(group), output, stop, line)
}

/// Like [`run`], for a program that keeps its standard output for us. Its standard error goes where the
/// command says, which is wherever ours goes if it says nothing.
pub fn run_and_read(mut command: Command, stop: &AtomicBool, line: &mut dyn FnMut(&str)) -> io::Result<Ended> {
    let (group, output) = start(&mut command, |command, input| {
        command.stdout(input);
        Ok(())
    })?;
    drop(command);
    follow(&mut Group(group), output, stop, line)
}

/// Like [`run`], but it hands over only the standard error. The standard output goes where the command says, which is
/// wherever ours goes if it says nothing.
pub fn run_and_listen(mut command: Command, stop: &AtomicBool, line: &mut dyn FnMut(&str)) -> io::Result<Ended> {
    let (group, output) = start(&mut command, |command, input| {
        command.stderr(input);
        Ok(())
    })?;
    drop(command);
    follow(&mut Group(group), output, stop, line)
}

/// Whether what started this process leads our group, as every program that we [`run`] leads its own. What such a
/// program starts can tell in this way who asked for it: that one, or something that it started.
pub fn is_started_by_leader() -> bool {
    parent_id() == sys::group()
}

/// Does something that can be stopped, and stops it when this time is over or when `stop` says so.
pub fn within<T>(patience: Duration, stop: &AtomicBool, work: impl FnOnce(&AtomicBool) -> T) -> T {
    unless_silent(patience, stop, |stop, _| work(stop))
}

/// The same, but the time begins again with every sign of life. The work gives them with the second thing that it gets.
pub fn unless_silent<T>(patience: Duration, stop: &AtomicBool, work: impl FnOnce(&AtomicBool, &dyn Fn()) -> T) -> T {
    let last = &Mutex::new(Instant::now());
    let last = move || last.lock().unwrap_or_else(PoisonError::into_inner);
    let is_over = move || stop.load(Ordering::Relaxed) || last().elapsed() >= patience;
    until(TICK.min(patience), is_over, |stop| work(stop, &|| *last() = Instant::now()))
}

/// Does something that can be stopped, and stops it when `is_over` says so, which is asked again and again after this
/// time.
pub fn until<T>(after: Duration, is_over: impl Fn() -> bool + Send, work: impl FnOnce(&AtomicBool) -> T) -> T {
    let enough = &AtomicBool::new(false);
    let (working, worked) = mpsc::channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            while worked.recv_timeout(after) == Err(RecvTimeoutError::Timeout) {
                if is_over() {
                    return enough.store(true, Ordering::Relaxed);
                }
            }
        });
        let done = work(enough);
        drop(working);
        done
    })
}

/// Memory of the largest process that this one has started and waited for, or that those did, at its peak and in bytes.
pub fn largest_child() -> u64 {
    sys::largest_child()
}

/// Processor time of everything that this one has started and waited for, with what those waited for.
pub fn cpu_of_children() -> Duration {
    sys::cpu_of_children()
}

/// Starts it in a group of its own, and gives the group and the other end of what `connect` connects.
fn start(
    command: &mut Command,
    connect: impl FnOnce(&mut Command, PipeWriter) -> io::Result<()>,
) -> io::Result<(u32, PipeReader)> {
    /// macOS cannot create a pipe that is closed to other programs from the first moment. One that starts
    /// in between would keep the pipe of its neighbour open for as long as it lives.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let (output, input) = io::pipe()?;
    connect(command, input)?;
    Ok((command.stdin(Stdio::null()).process_group(0).spawn()?.id(), output))
}

/// A program that is running.
trait Running {
    /// How it ended, if it has.
    fn ended(&mut self) -> io::Result<Option<Ended>>;
    /// Ends it, with all that it started.
    fn kill(&mut self);
}

/// The one that leads this process group.
struct Group(u32);

impl Running for Group {
    fn ended(&mut self) -> io::Result<Option<Ended>> {
        sys::wait(self.0, false)
    }

    fn kill(&mut self) {
        sys::kill_group(self.0);
    }
}

fn follow(
    program: &mut dyn Running,
    mut output: PipeReader,
    stop: &AtomicBool,
    line: &mut dyn FnMut(&str),
) -> io::Result<Ended> {
    let (mut ended, mut killed) = (None, false);
    let mut stop_if_asked = |program: &mut dyn Running| {
        if stop.load(Ordering::Relaxed) && !std::mem::replace(&mut killed, true) {
            program.kill();
        }
    };
    let (mut lines, mut looked) = (Lines::default(), Instant::now());
    while ended.is_none() {
        stop_if_asked(program);
        let is_silent = !sys::is_readable(&output, TICK)?;
        if !is_silent && lines.read(&mut output, usize::MAX, line)? == 0 {
            break;
        }
        // Something that it left may print so much that there is never a silence.
        if is_silent || looked.elapsed() >= TICK {
            (ended, looked) = (program.ended()?, Instant::now());
        }
    }
    if ended.is_some() {
        // What it printed is all there, even if we have not had time to read it. What holds the output open is
        // something that it left, and what that prints from now on is not ours.
        let mut left = sys::unread(&output)?;
        while left > 0 {
            left = match lines.read(&mut output, left, line)? {
                0 => break,
                size => left - size,
            };
        }
    }
    if !lines.open.is_empty() {
        lines.end(line);
    }
    loop {
        if let Some(ended) = ended {
            return Ok(ended);
        }
        stop_if_asked(program);
        ended = program.ended()?;
        if ended.is_none() {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Cuts what it reads into lines.
#[derive(Default)]
struct Lines {
    /// The beginning of a line whose end has not come.
    open: Vec<u8>,
}

impl Lines {
    /// Reads once, up to `most` bytes, and says how many there were. None means that there will be no more.
    fn read(&mut self, output: &mut PipeReader, most: usize, line: &mut dyn FnMut(&str)) -> io::Result<usize> {
        let mut piece = [0; 16 * 1024];
        let most = most.min(piece.len());
        let size = loop {
            match output.read(&mut piece[..most]) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                read => break read?,
            }
        };
        let mut lines = piece[..size].split(|it| *it == b'\n');
        let last = lines.next_back().unwrap_or_default();
        for end in lines {
            self.open.extend_from_slice(end);
            self.end(line);
        }
        self.open.extend_from_slice(last);
        Ok(size)
    }

    fn end(&mut self, line: &mut dyn FnMut(&str)) {
        line(&String::from_utf8_lossy(&self.open));
        self.open.clear();
    }
}

/// Waits for a program that somebody else started and is reading from.
pub fn wait(child: Child) -> io::Result<Ended> {
    sys::wait(child.id(), true)?.ok_or_else(|| io::ErrorKind::WouldBlock.into())
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use super::*;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    fn lines(script: &str) -> (Ended, Vec<String>) {
        let mut lines = Vec::new();
        let ended = run(sh(script), &AtomicBool::new(false), &mut |line| lines.push(line.into())).unwrap();
        (ended, lines)
    }

    #[test]
    fn both_streams_arrive_in_order_with_the_exit_code() {
        let (ended, lines) = lines("echo one; echo two >&2; printf 'three'; exit 7");
        assert_eq!(lines, ["one", "two", "three"]);
        assert_eq!(ended.status.code(), Some(7));
    }

    #[test]
    fn standard_output_can_be_kept_apart() {
        let mut lines = Vec::new();
        let mut command = sh("echo for us; echo for people >&2");
        command.stderr(Stdio::null());
        run_and_read(command, &AtomicBool::new(false), &mut |line| lines.push(line.to_owned())).unwrap();
        assert_eq!(lines, ["for us"]);
    }

    #[test]
    fn standard_error_can_be_kept_apart_too() {
        let mut lines = Vec::new();
        let mut command = sh("echo for people; echo for us >&2; exit 3");
        command.stdout(Stdio::null());
        let ended = run_and_listen(command, &AtomicBool::new(false), &mut |line| lines.push(line.to_owned()));
        assert_eq!((lines, ended.unwrap().status.code()), (vec!["for us".into()], Some(3)));
    }

    #[test]
    fn who_started_us_leads_our_group_or_not() {
        const ASKED: &str = "CHISPA_PROCESS_ASKED";
        if std::env::var_os(ASKED).is_some() {
            println!("\nled: {}", is_started_by_leader());
            return;
        }
        let us = std::env::current_exe().unwrap();
        let test = "tests::who_started_us_leads_our_group_or_not";
        // Without something else to do, a shell becomes the program that it starts.
        let ask = format!("{ASKED}=1 '{}' --exact {test} --nocapture; true", us.display());
        let says = |script: &str| lines(script).1.into_iter().find(|it| it.starts_with("led: "));
        assert_eq!(says(&ask).as_deref(), Some("led: true"));
        assert_eq!(says(&format!("({ask}); true")).as_deref(), Some("led: false"), "somebody else is in between");
    }

    #[test]
    fn it_gets_no_input_and_may_print_anything() {
        let (ended, lines) = lines(r"cat; printf 'caf\351\n'");
        assert_eq!(lines, ["caf\u{fffd}"]);
        assert!(ended.status.success());
    }

    #[test]
    fn processor_time_includes_what_it_started() {
        let (ended, _) = lines("sh -c 'i=0; while [ $i -lt 30000 ]; do i=$((i+1)); done'");
        assert!(ended.cpu_seconds() > 0.0 && ended.cpu_seconds() < 30.0, "{ended:?}");
    }

    #[test]
    fn stopping_it_leaves_no_orphans() {
        let stop = AtomicBool::new(false);
        let mut grandchild = String::new();
        let started = Instant::now();
        let ended = run(sh("sleep 60 & echo $!; wait"), &stop, &mut |line| {
            grandchild = line.into();
            stop.store(true, Ordering::Relaxed);
        });
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(ended.unwrap().status.code(), None);
        let alive = || sh(&format!("kill -0 {grandchild} 2>/dev/null")).status().unwrap().success();
        while alive() {
            assert!(started.elapsed() < Duration::from_secs(10), "{grandchild} is still running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn patience_can_have_a_limit() {
        let sleep = |stop: &AtomicBool| run(sh("sleep 60"), stop, &mut |_| ()).unwrap().status.code();
        let started = Instant::now();
        assert_eq!(within(Duration::from_millis(50), &AtomicBool::new(false), sleep), None);
        assert_eq!(within(Duration::from_secs(60), &AtomicBool::new(true), sleep), None);
        assert_eq!(within(Duration::from_secs(60), &AtomicBool::new(false), |_| 7), 7);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn whoever_gives_signs_of_life_can_go_on() {
        let patience = Duration::from_secs(1);
        let took = unless_silent(patience, &AtomicBool::new(false), |stop, is_alive| {
            let started = Instant::now();
            while started.elapsed() < 2 * patience {
                assert!(!stop.load(Ordering::Relaxed), "it had just said something");
                is_alive();
                thread::sleep(Duration::from_millis(5));
            }
            let silent = Instant::now();
            while !stop.load(Ordering::Relaxed) {
                assert!(silent.elapsed() < Duration::from_secs(20), "nobody stops it");
                thread::sleep(Duration::from_millis(5));
            }
            silent.elapsed()
        });
        assert!(took >= patience / 2, "{took:?}");
    }

    #[test]
    fn it_knows_how_large_what_it_started_was() {
        // It has the whole block in memory.
        lines("sh -c 'dd if=/dev/zero of=/dev/null bs=67108864 count=1 2>/dev/null; exit'; exit");
        assert!(largest_child() >= 64 << 20, "{}", largest_child());
    }

    #[test]
    fn it_adds_up_what_everything_that_it_started_cost() {
        let before = cpu_of_children();
        let (ended, _) = lines("i=0; while [ $i -lt 20000 ]; do i=$((i+1)); done");
        let spent = cpu_of_children() - before;
        // The other tests may have started something too.
        assert!(spent > Duration::ZERO && spent.as_secs_f64() >= ended.cpu_seconds() * 0.99, "{spent:?} {ended:?}");
    }

    #[test]
    fn what_it_leaves_running_does_not_keep_us_waiting() {
        let started = Instant::now();
        let (ended, lines) = lines("sleep 20 & echo done");
        assert_eq!((ended.status.code(), lines), (Some(0), vec!["done".into()]));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn nothing_is_lost_however_busy_the_machine_is() {
        // More than cores, so that each one waits for its turn at every step.
        let is_whole = || lines("sleep 1 & seq 1 300; printf end").1.len() == 301;
        let whole = thread::scope(|scope| {
            let runs: Vec<_> = (0..40).map(|_| scope.spawn(is_whole)).collect();
            runs.into_iter().map(|it| it.join().unwrap()).filter(|it| *it).count()
        });
        assert_eq!(whole, 40);
    }

    #[test]
    fn last_words_count() {
        /// Speaks after we have looked whether it says something, and ends before we look again.
        struct Sudden(PipeWriter);
        impl Running for Sudden {
            fn ended(&mut self) -> io::Result<Option<Ended>> {
                self.0.write_all(b"last\nwords")?;
                run(sh("exit 3"), &AtomicBool::new(false), &mut |_| ()).map(Some)
            }

            fn kill(&mut self) {}
        }
        let (output, input) = io::pipe().unwrap();
        let mut lines = Vec::new();
        // Something that it left still holds the output, so waiting for its end would take for ever.
        let program = &mut Sudden(input);
        let ended = follow(program, output, &AtomicBool::new(false), &mut |line| lines.push(line.to_owned())).unwrap();
        assert_eq!((ended.status.code(), lines), (Some(3), vec!["last".into(), "words".into()]));
    }

    #[test]
    fn what_it_leaves_may_go_on_printing() {
        /// Ended long ago.
        struct Gone;
        impl Running for Gone {
            fn ended(&mut self) -> io::Result<Option<Ended>> {
                run(sh("exit 3"), &AtomicBool::new(false), &mut |_| ()).map(Some)
            }

            fn kill(&mut self) {}
        }
        let (output, mut input) = io::pipe().unwrap();
        // To print a line costs less than to read it, so there is always another one.
        thread::spawn(move || while input.write_all(&[b'\n'; 4096]).is_ok() {});
        let started = Instant::now();
        let mut line = |_: &str| assert!(started.elapsed() < Duration::from_secs(30), "it waits for a silence");
        let ended = follow(&mut Gone, output, &AtomicBool::new(false), &mut line).unwrap();
        assert_eq!(ended.status.code(), Some(3));
    }

    #[test]
    fn a_program_that_does_not_exist_is_an_error() {
        assert!(run(Command::new("/nowhere"), &AtomicBool::new(false), &mut |_| ()).is_err());
    }
}
