//! A question and its answer over a Unix socket, to another process.

use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use chispa_bench::machine::{Machine, ThisMachine};

use crate::case::{Cases, Run, timed};

/// The command of our own program that answers.
pub const ANSWER: &str = "answer";
/// About what a client of a daemon would say to it.
const QUESTION: [u8; 64] = [7; 64];
/// How many in a row, when nobody has time to fall asleep.
const ROW: u32 = 100;

/// Adds it with the machine idle, and with all its processors busy if we may use so many.
pub fn add(cases: &mut Cases, threads: usize) -> Result<(), String> {
    let ours = Rc::new(start().map_err(|error| format!("the process that answers: {error}"))?);
    let case = |busy: bool| -> Result<Run, String> {
        let ours = ours.clone();
        Ok(Box::new(move |_| {
            // Whoever waits for a question has fallen asleep by then.
            let measure = || {
                thread::sleep(Duration::from_millis(10));
                let one = timed(|| ask(&ours))?;
                let row = timed(|| (0..ROW).try_for_each(|_| ask(&ours)))?;
                Ok(vec![one, row / ROW])
            };
            if busy { while_busy(measure) } else { measure() }
        }))
    };
    cases.group(vec![
        (&["005.10 Ask over a socket after a pause", "005.10 Ask over a socket, each of 100 in a row"], case(false)),
        (
            &[
                "005.10 Ask over a socket after a pause, all processors busy",
                "005.10 Ask over a socket, each of 100 in a row, all processors busy",
            ],
            if threads < ThisMachine.cores() { Err("we may not use all processors".into()) } else { case(true) },
        ),
    ]);
    Ok(())
}

fn start() -> std::io::Result<UnixStream> {
    let (ours, theirs) = UnixStream::pair()?;
    // It ends when our side is closed, and that is when we end.
    Command::new(std::env::current_exe()?).arg(ANSWER).stdin(OwnedFd::from(theirs)).spawn()?;
    Ok(ours)
}

fn ask(mut socket: &UnixStream) -> Result<(), String> {
    let mut answer = [0; QUESTION.len()];
    socket.write_all(&QUESTION).and_then(|()| socket.read_exact(&mut answer)).map_err(|error| error.to_string())
}

/// The other process: its standard input is the socket.
pub fn answer() -> Result<(), String> {
    let socket = std::io::stdin().as_fd().try_clone_to_owned().map_err(|error| error.to_string())?;
    echo(&UnixStream::from(socket));
    Ok(())
}

/// Says everything back until nobody asks any more.
fn echo(mut socket: &UnixStream) {
    let mut question = [0; QUESTION.len()];
    while socket.read_exact(&mut question).and_then(|()| socket.write_all(&question)).is_ok() {}
}

/// Keeps every processor busy with something that never waits, as a build does.
fn while_busy<T>(work: impl FnOnce() -> T) -> T {
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        for _ in 0..ThisMachine.cores() {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        let went = work();
        stop.store(true, Ordering::Relaxed);
        went
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_answers_goes_on_until_nobody_asks() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let other = thread::spawn(move || echo(&theirs));
        for _ in 0..3 {
            ask(&ours).unwrap();
        }
        drop(ours);
        other.join().unwrap();
    }

    #[test]
    fn being_busy_ends_with_the_work() {
        assert_eq!(while_busy(|| 3), 3);
    }
}
