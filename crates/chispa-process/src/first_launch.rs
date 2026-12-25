//! What macOS does before a new program runs for the first time, done before somebody starts it.
//!
//! The system looks through each new program, and whoever has started it waits for that: some 150 ms on an M3 Max with
//! macOS 27, measured on 25 December 2026 and an indication. Each edit makes new programs with tests, and Cargo starts
//! one after another, so `cargo test` waits for that as many times as there are programs.
//!
//! It looks in the same way when somebody asks whether a file may be loaded as a library, which is how the loader
//! begins with each one. It goes on if whoever has asked is gone, and it can look through several at once. So we ask as
//! soon as a program is there, and whoever starts it later only waits for what is left. The answer is no use to us.
//!
//! Nothing is left out: it is the same look, only earlier, and nothing of the program runs.

use std::fs::File;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use crate::sys;

/// Whoever has not even begun to ask after this is not worth waiting for.
const PATIENCE: Duration = Duration::from_millis(20);

/// From when somebody asks until the system has heard it, and a good deal more.
const ON_ITS_WAY: Duration = Duration::from_millis(1);

/// The programs that the system looks through because we have asked it to.
///
/// Nobody waits for that. But a process takes its threads with it when it ends, so whoever drops this waits until each
/// question has got to the system.
#[derive(Debug, Default)]
pub struct Looks {
    /// When each one was asked.
    asked: Vec<Receiver<Instant>>,
}

impl Looks {
    /// Has the system look through a program that somebody is going to start soon. If that cannot be, its first launch
    /// is as it would be without us.
    pub fn at(&mut self, program: PathBuf) {
        if !cfg!(target_os = "macos") {
            return;
        }
        let (asks, asked) = mpsc::channel();
        let ask = move || {
            let Ok(program) = File::open(program) else { return };
            _ = asks.send(Instant::now());
            sys::look_through(&program);
        };
        if thread::Builder::new().spawn(ask).is_ok() {
            self.asked.push(asked);
        }
    }
}

impl Drop for Looks {
    fn drop(&mut self) {
        if let Some(last) = self.asked.iter().filter_map(|it| it.recv_timeout(PATIENCE).ok()).max() {
            thread::sleep(ON_ITS_WAY.saturating_sub(last.elapsed()));
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::path::Path;
    use std::process::Command;
    use std::time::SystemTime;
    use std::{env, fs};

    use super::*;

    const ASKED: &str = "CHISPA_PROCESS_LOOKS_AT";

    /// This program, signed with a name that nobody has ever had. So for the system it is a new one.
    fn new_program(folder: &Path) -> PathBuf {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        let name = format!("chispa.new.{}.{now}", std::process::id());
        let program = folder.join(&name);
        fs::copy(env::current_exe().unwrap(), &program).unwrap();
        let sign =
            Command::new("/usr/bin/codesign").args(["-s", "-", "-f", "-i", &name]).arg(&program).output().unwrap();
        assert!(sign.status.success(), "{sign:?}");
        program
    }

    fn launch(program: &Path) -> Duration {
        let start = Instant::now();
        assert!(Command::new(program).args(["--exact", "none"]).output().unwrap().status.success());
        start.elapsed()
    }

    #[test]
    fn the_first_launch_does_not_wait_if_somebody_has_asked_before_who_is_gone_by_then() {
        if let Some(program) = env::var_os(ASKED) {
            Looks::default().at(program.into());
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let test =
            "first_launch::tests::the_first_launch_does_not_wait_if_somebody_has_asked_before_who_is_gone_by_then";
        // Others may be taking the processors, so the fastest of some.
        let fastest = |is_asked: bool| {
            let launches = (0..4).map(|_| {
                let program = new_program(folder.path());
                if is_asked {
                    let mut us = Command::new(env::current_exe().unwrap());
                    assert!(us.args(["--exact", test]).env(ASKED, &program).output().unwrap().status.success());
                    thread::sleep(Duration::from_millis(500));
                }
                launch(&program)
            });
            launches.min().unwrap()
        };
        let (asked, unasked) = (fastest(true), fastest(false));
        // Somebody can have told the system not to look at what this terminal starts. Then all of them are fast.
        let looks = unasked > Duration::from_millis(60);
        assert!(!looks || asked < unasked / 2, "{asked:?} with a question before, {unasked:?} without");
    }

    #[test]
    fn what_is_no_program_or_is_not_there_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let text = folder.path().join("text");
        fs::write(&text, "no program").unwrap();
        let mut looks = Looks::default();
        for it in [folder.path().join("nothing"), folder.path().into(), text.clone()] {
            looks.at(it);
        }
        drop(looks);
        assert_eq!(fs::read_to_string(text).unwrap(), "no program");
    }
}
