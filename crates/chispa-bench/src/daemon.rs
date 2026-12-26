//! Programs that go on working after the command that started them has ended. What they do was caused by
//! the build, so it counts.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::sys;

/// How often it is looked at while it works. It does nothing in one look if it uses less than a twentieth
/// of a processor and none of it is waiting for one.
const LOOK: Duration = Duration::from_millis(100);
/// Looks in a row without doing anything until it is quiet. It may have been waiting for the disk, or not
/// have started yet.
const QUIET_LOOKS: u32 = 3;

/// Every process with one name that started after us. An older one is of somebody else.
#[derive(Debug, Clone)]
pub struct Daemon {
    name: String,
    since: u64,
}

impl Daemon {
    /// Looks for it by the name of its program.
    pub fn named(name: &str) -> Self {
        let since = sys::usage(std::process::id()).map_or(0, |us| us.started);
        Self { name: name.chars().take(sys::LONGEST_NAME).collect(), since }
    }

    /// Its processes, with all that they started.
    pub fn processes(&self) -> Vec<u32> {
        let is_it = |process: &u32| {
            sys::name(*process).is_some_and(|name| name == self.name)
                && sys::usage(*process).is_some_and(|usage| usage.started > self.since)
        };
        families(sys::processes().into_iter().filter(is_it).collect())
    }

    /// Processor time that it has used in its life.
    pub fn cpu(&self) -> Duration {
        self.processes().into_iter().filter_map(sys::usage).map(|usage| usage.cpu).sum()
    }

    /// Whether it has something to do right now. On a busy machine it can go without a processor for long,
    /// and then the time that it uses says nothing.
    fn is_busy(&self) -> bool {
        self.processes().into_iter().any(|it| sys::running(it) > 0)
    }

    /// Waits until it has nothing to do, and says how long it went on working.
    pub fn settle(&self, patience: Duration, stop: &AtomicBool) -> Duration {
        let started = Instant::now();
        let mut worked = Duration::ZERO;
        let mut used = self.cpu();
        let mut quiet = 0;
        while quiet < QUIET_LOOKS && started.elapsed() < patience && !stop.load(Ordering::Relaxed) {
            thread::sleep(LOOK);
            let now = self.cpu();
            if now.saturating_sub(used) < LOOK / 20 && !self.is_busy() {
                quiet += 1;
            } else {
                quiet = 0;
                worked = started.elapsed();
            }
            used = now;
        }
        worked
    }
}

/// Some processes and all that they started.
pub(crate) fn families(of: Vec<u32>) -> Vec<u32> {
    let mut found = of;
    let mut next = 0;
    while let Some(process) = found.get(next) {
        found.extend(sys::children(*process));
        next += 1;
    }
    found.sort_unstable();
    found.dedup();
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::io::ErrorKind;
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    use super::*;
    use crate::testing::words;

    struct Killed(Child);

    impl Drop for Killed {
        fn drop(&mut self) {
            // With all that it started, which is its whole group.
            let _ = Command::new("kill").args(["-9", "--", &format!("-{}", self.0.id())]).status();
            let _ = self.0.wait();
        }
    }

    /// A command that plays a daemon with this name. It is a copy of this very program, because macOS does not
    /// let copies of its own run. The variable `ROLE` says what it does.
    pub(crate) fn command(name: &str, directory: &Path) -> Vec<String> {
        let path = directory.join(name);
        fs::copy(std::env::current_exe().unwrap(), &path).unwrap();
        // Whatever another test starts at this moment can still have the copy open, and until it lets go of it the
        // system does not start it.
        let list = || Command::new(&path).arg("--list").stdout(Stdio::null()).status();
        while list().is_err_and(|error| error.kind() == ErrorKind::ExecutableFileBusy) {
            thread::sleep(Duration::from_millis(5));
        }
        words(&[path.to_str().unwrap(), "--ignored", "--exact", "daemon::tests::play_the_daemon"])
    }

    #[test]
    #[ignore = "it is not a test: it is what the copies of this program do"]
    fn play_the_daemon() {
        // With its whole path, because looking for it starts a process in each place where it is not.
        let nap = || Command::new("/bin/sleep").arg("60").spawn().unwrap();
        match std::env::var("ROLE").as_deref() {
            Ok("parent") => [nap(), nap()].iter_mut().for_each(|child| drop(child.wait())),
            // It works for a while and stays. The file `STATE` says how it goes, if somebody wants to know.
            Ok("worker") => {
                let say = |how: &str| std::env::var_os("STATE").iter().for_each(|file| fs::write(file, how).unwrap());
                say("working");
                while sys::own_cpu() < Duration::from_millis(500) {}
                say("done");
                thread::sleep(Duration::from_secs(60));
            }
            _ => {}
        }
    }

    fn start(name: &str, role: &str, directory: &Path) -> Killed {
        let words = command(name, directory);
        let mut command = Command::new(&words[0]);
        command.args(&words[1..]).env("ROLE", role).stdout(Stdio::null()).process_group(0);
        Killed(command.spawn().unwrap())
    }

    #[test]
    fn it_is_found_by_name_with_all_that_it_started() {
        let directory = tempfile::tempdir().unwrap();
        let child = start("bench-daemon-parent", "parent", directory.path());
        let daemon = Daemon::named("bench-daemon-parent");
        let asleep = || daemon.processes().into_iter().filter(|it| sys::name(*it).as_deref() == Some("sleep")).count();
        let started = Instant::now();
        while asleep() < 2 && started.elapsed() < Duration::from_secs(30) {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(asleep(), 2);
        assert!(daemon.processes().contains(&child.0.id()));
    }

    #[test]
    fn it_settles_when_it_stops_working() {
        let directory = tempfile::tempdir().unwrap();
        let _child = start("bench-daemon-worker", "worker", directory.path());
        let daemon = Daemon::named("bench-daemon-worker");
        while daemon.cpu() < Duration::from_millis(20) {
            thread::sleep(Duration::from_millis(5));
        }
        let worked = daemon.settle(Duration::from_secs(30), &AtomicBool::new(false));
        let cpu = daemon.cpu();
        assert!(worked > Duration::ZERO && cpu > Duration::from_millis(100), "{cpu:?} in {worked:?}");
        assert_eq!(daemon.settle(Duration::from_secs(30), &AtomicBool::new(false)), Duration::ZERO);
    }

    #[test]
    fn nobody_else_is_taken_for_it() {
        // The first process of the machine started long before us. It has another name in each system.
        for name in ["launchd", "systemd", "bench-daemon-nobody"] {
            let daemon = Daemon::named(name);
            assert!(daemon.processes().is_empty());
            let started = Instant::now();
            assert_eq!(daemon.settle(Duration::from_secs(30), &AtomicBool::new(false)), Duration::ZERO);
            assert!(started.elapsed() >= LOOK * QUIET_LOOKS, "it may be about to start");
        }
    }
}
