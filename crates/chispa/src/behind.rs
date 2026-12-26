//! Starts work that goes on after us, without slowing down what somebody is waiting for.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

/// When a log is as long as this, it starts again.
const LONG: u64 = 1 << 20;

/// Starts a program that nobody waits for. What it prints is added to `log`, and `holds` is what it has in
/// the place of its input: a lock, for example, that is then never free while the program starts.
///
/// It has a process group of its own, so closing the terminal or stopping us does not stop it.
pub fn start(mut command: Command, holds: File, log: &Path) -> io::Result<()> {
    let output = OpenOptions::new().create(true).append(true).open(log)?;
    if output.metadata()?.len() > LONG {
        output.set_len(0)?;
    }
    command.process_group(0).stdin(holds).stdout(output.try_clone()?).stderr(output).spawn().map(drop)
}

/// A program that gives way to whatever a person is waiting for, and so does everything that it starts. On macOS
/// that is the *utility* class and not *background*, which would keep it on the slow cores even when nobody else
/// wants the fast ones.
///
/// It has the same variables as we do. macOS takes those that start with `DYLD_` away from its own programs, and
/// `taskpolicy` is one, so they go as words for `env`, which puts them back.
pub fn giving_way(program: &Path) -> Command {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("/usr/sbin/taskpolicy");
        command.args(["-c", "utility", "/usr/bin/env"]);
        for (name, value) in std::env::vars_os().filter(|(name, _)| name.as_encoded_bytes().starts_with(b"DYLD_")) {
            command.arg([name, value].join("=".as_ref()));
        }
        command
    } else {
        let mut command = Command::new("nice");
        command.args(["-n", "10"]);
        command
    };
    command.arg(program);
    command
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread;
    use std::time::Duration;

    use super::*;

    fn eventually(what: impl Fn() -> bool) -> bool {
        (0..300).any(|_| {
            what() || {
                thread::sleep(Duration::from_millis(10));
                false
            }
        })
    }

    fn sh(script: &str, log: &Path) {
        let nothing = File::open("/dev/null").unwrap();
        let mut command = giving_way(Path::new("/bin/sh"));
        command.args(["-c", script]);
        start(command, nothing, log).unwrap();
    }

    #[test]
    fn what_it_holds_is_never_free_until_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let [lock, log] = ["lock", "log"].map(|it| dir.path().join(it));
        let ours = File::create(&lock).unwrap();
        ours.lock().unwrap();
        let mut command = giving_way(Path::new("/bin/sh"));
        command.args(["-c", "read line < \"$0\""]).arg(dir.path().join("pipe"));
        start(command, ours, &log).unwrap();
        let theirs = File::open(&lock).unwrap();
        assert!(theirs.try_lock().is_err(), "it has it, though it may not have started yet");
        assert!(eventually(|| theirs.try_lock().is_ok()), "and it goes with it");
    }

    #[test]
    fn it_goes_on_alone_and_what_it_says_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        fs::write(&log, "before\n").unwrap();
        sh("echo out; echo err >&2; cat; echo end", &log);
        assert!(eventually(|| fs::read_to_string(&log).unwrap() == "before\nout\nerr\nend\n"));
    }

    #[test]
    fn it_gives_way_and_so_does_what_it_starts() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        // On macOS the priority shows it, and on Linux the niceness.
        let column = if cfg!(target_os = "macos") { "pri" } else { "ni" };
        sh(&format!("sh -c 'ps -o {column}= -p $$; ps -o pgid= -p $$'"), &log);
        assert!(eventually(|| fs::read_to_string(&log).unwrap().lines().count() == 2));
        let text = fs::read_to_string(&log).unwrap();
        let numbers: Vec<i64> = text.lines().map(|it| it.trim().parse().unwrap()).collect();
        assert!(if cfg!(target_os = "macos") { numbers[0] <= 20 } else { numbers[0] >= 10 }, "{text}");
        let ours = Command::new("ps").args(["-o", "pgid=", "-p", &std::process::id().to_string()]).output().unwrap();
        assert_ne!(numbers[1].to_string(), String::from_utf8(ours.stdout).unwrap().trim());
    }
}
