//! Runs one command and says what it cost.

use std::collections::VecDeque;
use std::io;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::results::Ended;

/// Lines that are kept to show why a command failed.
const LAST_LINES: usize = 30;

/// How a command went.
#[derive(Debug, Clone, PartialEq)]
pub struct Cost {
    /// From its start to its end.
    pub wall: Duration,
    /// Processor time in user code, of it and everything it waited for.
    pub user: Duration,
    /// Processor time in the system, of the same.
    pub system: Duration,
    /// How it ended.
    pub ended: Ended,
    /// Its exit code, if it ended by itself.
    pub exit: Option<i32>,
    /// The last lines it said, or everything if it was asked to answer.
    pub said: String,
}

impl Cost {
    /// It ended by itself and says that all went well.
    pub fn succeeded(&self) -> bool {
        self.exit == Some(0)
    }
}

/// Runs a command to its end. It is killed, with all that it started, if it runs out of `patience` or
/// somebody asks to `stop`. That is a result too: only a program that cannot start is an error.
pub fn measure(command: Command, patience: Duration, stop: &AtomicBool) -> Result<Cost, String> {
    let mut last = VecDeque::with_capacity(LAST_LINES);
    let mut cost = follow(command, patience, stop, chispa_process::run, &mut |line| {
        if last.len() == LAST_LINES {
            last.pop_front();
        }
        last.push_back(format!("{line}\n"));
    })?;
    cost.said = last.into_iter().collect();
    Ok(cost)
}

/// Runs a command for what it says on its standard output.
pub fn ask(mut command: Command, patience: Duration, stop: &AtomicBool) -> Result<Cost, String> {
    let mut said = String::new();
    command.stderr(Stdio::null());
    let cost = follow(command, patience, stop, chispa_process::run_and_read, &mut |line| {
        said.push_str(line);
        said.push('\n');
    })?;
    Ok(Cost { said, ..cost })
}

type Run = fn(Command, &AtomicBool, &mut dyn FnMut(&str)) -> io::Result<chispa_process::Ended>;

fn follow(
    command: Command,
    patience: Duration,
    stop: &AtomicBool,
    run: Run,
    line: &mut dyn FnMut(&str),
) -> Result<Cost, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    // Patience starts to run out a little before the program starts.
    let asked = Instant::now();
    let (went, wall) = chispa_process::within(patience, stop, |enough| {
        let started = Instant::now();
        (run(command, enough, line), started.elapsed())
    });
    let went = went.map_err(|error| format!("`{program}` cannot be started: {error}"))?;
    let exit = went.status.code();
    let ended = match exit {
        Some(_) => Ended::Exited,
        None if asked.elapsed() >= patience && !stop.load(Ordering::Relaxed) => Ended::TimedOut,
        None => Ended::Killed,
    };
    Ok(Cost { wall, user: went.user, system: went.system, ended, exit, said: String::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn it_counts_what_children_used() {
        let burn = "perl -e '$t = (times)[0]; 1 while (times)[0] - $t < 0.2'";
        let cost = measure(sh(&format!("{burn}; {burn}")), LONG, &AtomicBool::new(false)).unwrap();
        assert!(cost.user >= Duration::from_millis(380) && cost.wall >= Duration::from_millis(380), "{cost:?}");
        assert_eq!((cost.ended, cost.exit, cost.succeeded()), (Ended::Exited, Some(0), true));
    }

    #[test]
    fn a_failure_is_a_result_with_its_last_words() {
        let cost = measure(sh("seq 1 100; echo no >&2; exit 3"), LONG, &AtomicBool::new(false)).unwrap();
        assert_eq!((cost.ended, cost.exit, cost.succeeded()), (Ended::Exited, Some(3), false));
        assert!(cost.said.starts_with("72\n") && cost.said.ends_with("100\nno\n"), "{}", cost.said);
        let killed = measure(sh("kill -9 $$"), LONG, &AtomicBool::new(false)).unwrap();
        assert_eq!((killed.ended, killed.exit), (Ended::Killed, None));
    }

    #[test]
    fn it_does_not_wait_for_ever() {
        let started = Instant::now();
        let cost = measure(sh("sleep 60 & sleep 60"), Duration::from_millis(100), &AtomicBool::new(false)).unwrap();
        assert_eq!((cost.ended, cost.exit), (Ended::TimedOut, None));
        assert!(cost.wall >= Duration::from_millis(100) && started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn whoever_asks_to_stop_is_heard() {
        let stop = AtomicBool::new(false);
        let cost = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                stop.store(true, Ordering::Relaxed);
            });
            measure(sh("sleep 60"), LONG, &stop).unwrap()
        });
        assert!(cost.ended == Ended::Killed && cost.wall < Duration::from_secs(20), "{cost:?}");
    }

    #[test]
    fn a_program_that_is_not_there_is_an_error_that_names_it() {
        let error = measure(Command::new("no-such-program"), LONG, &AtomicBool::new(false)).unwrap_err();
        assert!(error.contains("no-such-program"), "{error}");
    }

    #[test]
    fn an_answer_is_all_of_the_standard_output_and_nothing_else() {
        let cost = ask(sh("seq 1 100; echo noise >&2"), LONG, &AtomicBool::new(false)).unwrap();
        assert_eq!((cost.said.lines().count(), cost.said.contains("noise")), (100, false));
    }
}
