//! Runs a program to its end, or stops it with everything it started. And what several crates do with [files], and with
//! programs that macOS has not seen yet ([`Looks`]).

#![deny(unsafe_code)]

pub mod files;
mod first_launch;
mod hook;
mod keeper;
mod signals;
mod sys;

pub use first_launch::Looks;
pub use hook::{command, is_of_one_command, variables};
pub use signals::{stand_for, stop_when_asked};
pub use sys::{cpu_of_children, largest_child};

use std::io::{self, PipeReader, PipeWriter, Read};
use std::os::unix::process::{CommandExt, ExitStatusExt, parent_id};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{iter, thread};

use keeper::Group;
use sys::Now;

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
/// It runs in a process group of its own. Once `stop` is set, the whole group is killed, and also if somebody kills
/// us. If it ends normally, what it left running stays, as it would from a shell, and we do not wait for it.
///
/// So it cannot use the terminal, which is for the group of whoever typed the command. If it tries, as `ssh` does to
/// ask for a password, that is an error.
pub fn run(command: Command, stop: &AtomicBool, line: &mut dyn FnMut(&str)) -> io::Result<Ended> {
    run_with_pauses(command, stop, &mut only_lines(line))
}

/// Like [`run`], but whoever hears the lines also gets a turn every now and then while there are none, to look after
/// something else.
pub fn run_with_pauses(command: Command, stop: &AtomicBool, hear: &mut dyn FnMut(Option<&str>)) -> io::Result<Ended> {
    run_connected(command, stop, hear, |command, input| Ok(command.stdout(input.try_clone()?).stderr(input)))
}

/// Like [`run`], for a program that keeps its standard output for us. Its standard error goes where the
/// command says, which is wherever ours goes if it says nothing.
pub fn run_and_read(command: Command, stop: &AtomicBool, line: &mut dyn FnMut(&str)) -> io::Result<Ended> {
    run_connected(command, stop, &mut only_lines(line), |command, input| Ok(command.stdout(input)))
}

/// Like [`run`], but it hands over only the standard error. The standard output goes where the command says, which is
/// wherever ours goes if it says nothing.
pub fn run_and_listen(command: Command, stop: &AtomicBool, line: &mut dyn FnMut(&str)) -> io::Result<Ended> {
    run_connected(command, stop, &mut only_lines(line), |command, input| Ok(command.stderr(input)))
}

/// For whoever has nothing else to do while there are none.
fn only_lines(line: &mut dyn FnMut(&str)) -> impl FnMut(Option<&str>) {
    move |it: Option<&str>| it.into_iter().for_each(&mut *line)
}

/// Runs it and hands over what it writes where `connect` puts our pipe.
fn run_connected(
    mut command: Command,
    stop: &AtomicBool,
    hear: &mut dyn FnMut(Option<&str>),
    connect: impl FnOnce(&mut Command, PipeWriter) -> io::Result<&mut Command>,
) -> io::Result<Ended> {
    let (mut group, output) = start(&mut command, connect)?;
    // It holds our copies of the writing end, and the output only ends when every copy is closed.
    drop(command);
    follow(&mut group, output, stop, hear)
}

/// What a program says to a question. If it fails, the error is what it complains about.
///
/// Nobody can stop it, so it is for those that take a moment.
pub fn ask(command: &mut Command) -> io::Result<Vec<u8>> {
    let output = command.output()?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim()))
}

/// Writes a script that can be started at once, as tests do that have a program of their own.
///
/// A shell writes it. What another thread starts while we have a file open to write in it has it open too, until it
/// runs, and Linux starts no program that somebody has open to write in it.
pub fn write_script(path: &Path, text: &str) -> io::Result<()> {
    let write = "printf %s \"$1\" > \"$0\" && chmod 755 \"$0\"";
    ask(Command::new("/bin/sh").args(["-c", write]).arg(path).arg(text)).map(drop)
}

/// What a shell says of a program that ended: its own code, or one for the signal that killed it.
pub fn code(status: ExitStatus) -> u8 {
    let code = status.code().or_else(|| status.signal().map(|it| 128 + it));
    code.and_then(|it| u8::try_from(it).ok()).unwrap_or(1)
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
pub fn until<T>(after: Duration, mut is_over: impl FnMut() -> bool + Send, work: impl FnOnce(&AtomicBool) -> T) -> T {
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

/// Starts it in a group of its own, and gives the group and our end of the pipe.
fn start(
    command: &mut Command,
    connect: impl FnOnce(&mut Command, PipeWriter) -> io::Result<&mut Command>,
) -> io::Result<(Group, PipeReader)> {
    /// macOS cannot create a pipe that is closed to other programs from the first moment. One that starts
    /// in between would keep the pipe of its neighbour open for as long as it lives.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let (output, input) = io::pipe()?;
    let program = connect(command, input)?.stdin(Stdio::null()).process_group(0).spawn()?;
    Ok((Group::new(program.id()), output))
}

/// A program that is running.
trait Running {
    /// How it ended, if it has.
    fn ended(&mut self) -> io::Result<Option<Ended>>;
    /// Ends it, with all that it started.
    fn kill(&mut self);
}

impl Running for Group {
    fn ended(&mut self) -> io::Result<Option<Ended>> {
        match sys::look(self.0)? {
            Now::Running => Ok(None),
            Now::Over(ended) => Ok(Some(ended)),
            Now::WaitingForTerminal => {
                self.kill();
                sys::wait(self.0)?;
                Err(io::Error::other("it asks something in the terminal, and only what you start there yourself can"))
            }
        }
    }

    fn kill(&mut self) {
        sys::kill_group(self.0);
    }
}

/// Hands over each line, and says too when there is nothing to hear.
fn follow(
    program: &mut dyn Running,
    mut output: PipeReader,
    stop: &AtomicBool,
    hear: &mut dyn FnMut(Option<&str>),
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
        if is_silent {
            hear(None);
        } else if lines.read(&mut output, usize::MAX, &mut |it| hear(Some(it)))? == 0 {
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
            left = match lines.read(&mut output, left, &mut |it| hear(Some(it)))? {
                0 => break,
                size => left - size,
            };
        }
    }
    if !lines.open.is_empty() {
        lines.end(&mut |it| hear(Some(it)));
    }
    let mut pauses = pauses(Duration::from_millis(1));
    loop {
        if let Some(ended) = ended {
            return Ok(ended);
        }
        stop_if_asked(program);
        ended = program.ended()?;
        if ended.is_none() {
            thread::sleep(pauses.next().unwrap_or(TICK));
        }
    }
}

/// How long we wait before each look at a program that may end at any moment, such as one that has closed its output.
/// Nearly always that is a few microseconds later. It can also go on, so we cannot just wait for its end.
fn pauses(longest: Duration) -> impl Iterator<Item = Duration> {
    iter::successors(Some(Duration::from_micros(20)), move |last| Some((2 * *last).min(longest)))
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
    sys::wait(child.id())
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
    fn whoever_listens_gets_a_turn_while_nobody_says_anything() {
        let dir = tempfile::tempdir().unwrap();
        let (turn, mut lines) = (dir.path().join("turn"), Vec::new());
        let script = format!(
            "echo one; for i in $(seq 500); do [ -e '{}' ] && echo two && exit; sleep 0.01; done",
            turn.display()
        );
        let hear = &mut |it: Option<&str>| match it {
            Some(line) => lines.push(line.to_owned()),
            None => std::fs::write(&turn, "").unwrap(),
        };
        run_with_pauses(sh(&script), &AtomicBool::new(false), hear).unwrap();
        assert_eq!(lines, ["one", "two"]);
    }

    #[test]
    fn what_a_program_complains_about_is_the_error() {
        assert_eq!(ask(&mut sh("echo yes; echo by the way >&2")).unwrap(), b"yes\n");
        assert_eq!(ask(&mut sh("echo yes; echo but no >&2; exit 1")).unwrap_err().to_string(), "but no");
        assert_eq!(ask(&mut Command::new("/nowhere")).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn how_a_program_ended_is_said_as_a_shell_says_it() {
        assert_eq!(["exit 0", "exit 7", "kill -9 $$"].map(|it| code(lines(it).0.status)), [0, 7, 137]);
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
    fn who_is_starting_another_one_when_we_stop_it_leaves_no_orphan() {
        let dir = tempfile::tempdir().unwrap();
        let relay = dir.path().join("relay");
        // Each one starts the next and ends, so there is always one that is doing it. They end when the file goes.
        std::fs::write(&relay, "sh \"$0\" &\n").unwrap();
        let script = format!("echo $$; sh '{}'; sleep 60", relay.display());
        let leaves_one = |turn: &u64| {
            let stop = AtomicBool::new(false);
            let mut group = String::new();
            run(sh(&script), &stop, &mut |line| {
                group = line.into();
                thread::sleep(Duration::from_millis(20) + Duration::from_micros(turn * 100));
                stop.store(true, Ordering::Relaxed);
            })
            .unwrap();
            let is_there = || sh(&format!("kill -s 0 -- -{group} 2>/dev/null")).status().unwrap().success();
            // Whoever has just been killed needs a moment to go.
            (0..50).all(|_| {
                thread::sleep(Duration::from_millis(5));
                is_there()
            })
        };
        let turns = 50;
        let orphans = (0..turns).filter(leaves_one).count();
        assert_eq!(orphans, 0, "of {turns}");
    }

    /// The system stops whoever does it, and nobody would ever let them go on.
    #[test]
    fn who_asks_something_in_the_terminal_does_not_wait_for_ever() {
        const ASKED: &str = "CHISPA_PROCESS_TERMINAL";
        if std::env::var_os(ASKED).is_some() {
            // The second one hides what somebody types, as for a password.
            for ask in ["read answer < /dev/tty", "stty -echo < /dev/tty"] {
                let run = |stop: &AtomicBool| run(sh(&format!("{ask}; sleep 60")), stop, &mut |_| ());
                println!("\nsays: {:?}", within(Duration::from_secs(10), &AtomicBool::new(false), run));
            }
            return;
        }
        let us = std::env::current_exe().unwrap();
        let test = "tests::who_asks_something_in_the_terminal_does_not_wait_for_ever";
        let ask = format!("{ASKED}=1 '{}' --exact {test} --nocapture", us.display());
        // This gives a terminal to what it runs.
        let script = if cfg!(target_os = "macos") {
            format!("script -q /dev/null sh -c \"{ask}\"")
        } else {
            format!("script -qec \"{ask}\" /dev/null")
        };
        let (_, lines) = lines(&script);
        let said: Vec<_> = lines.iter().filter(|it| it.contains("says: ")).collect();
        assert!(said.len() == 2 && said.iter().all(|it| it.contains("terminal")), "{lines:?}");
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
        let hear = &mut |it: Option<&str>| lines.extend(it.map(str::to_owned));
        let ended = follow(program, output, &AtomicBool::new(false), hear).unwrap();
        assert_eq!((ended.status.code(), lines), (Some(3), vec!["last".into(), "words".into()]));
    }

    #[test]
    fn nobody_waits_for_long_once_it_has_closed_its_output() {
        // How long the system really makes us wait is another matter: with a low priority, on a busy Mac, it was more
        // than 3 ms.
        assert!(pauses(Duration::from_millis(1)).take(5).sum::<Duration>() < Duration::from_millis(1));
        assert_eq!(pauses(Duration::from_millis(1)).take(1000).max(), Some(Duration::from_millis(1)));
    }

    #[test]
    fn whoever_goes_on_for_a_while_after_closing_its_output_is_waited_for() {
        let (ended, _) = lines("exec > /dev/null 2>&1; sleep 0.05; exit 3");
        assert_eq!(ended.status.code(), Some(3));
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
        let hear = &mut |_: Option<&str>| {
            assert!(started.elapsed() < Duration::from_secs(30), "it waits for a silence");
        };
        let ended = follow(&mut Gone, output, &AtomicBool::new(false), hear).unwrap();
        assert_eq!(ended.status.code(), Some(3));
    }

    #[test]
    fn a_script_can_be_started_as_soon_as_it_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let (script, is_over) = (dir.path().join("it's a \"script\""), AtomicBool::new(false));
        let start_others = || {
            while !is_over.load(Ordering::Relaxed) {
                assert!(Command::new("/usr/bin/true").status().unwrap().success());
            }
        };
        thread::scope(|scope| {
            (0..4).for_each(|_| drop(scope.spawn(start_others)));
            let run = |number: usize| {
                write_script(&script, &format!("#!/bin/sh\necho '{number} $1 %s'\n"))?;
                ask(&mut Command::new(&script))
            };
            let said: Vec<_> = (0..200).map(run).collect();
            is_over.store(true, Ordering::Relaxed);
            for (number, said) in said.into_iter().enumerate() {
                assert_eq!(String::from_utf8(said.unwrap()).unwrap(), format!("{number} $1 %s\n"));
            }
        });
        assert!(write_script(&dir.path().join("nowhere/script"), "").is_err());
    }

    #[test]
    fn a_program_that_does_not_exist_is_an_error() {
        assert!(run(Command::new("/nowhere"), &AtomicBool::new(false), &mut |_| ()).is_err());
    }
}
