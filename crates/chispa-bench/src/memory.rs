//! How much memory everything that runs for us uses at once.
//!
//! What decides how many builds fit is the highest sum over all the processes at one moment. The system
//! does not keep it, so we look many times. A peak that comes and goes between two looks is missed.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::daemon::{Daemon, families};
use crate::sys;

/// How often we look, at most.
const TICK: Duration = Duration::from_millis(10);
/// And at least. A machine with too much to do is slow to look, and that is when it matters most.
const LONGEST_REST: Duration = Duration::from_millis(50);
/// In between, looking takes one part in this many of one processor.
const REST: u32 = 20;

/// Looks at our children, at all that they started and at the daemon, until it is dropped.
#[derive(Debug)]
pub struct Memory {
    peaks: Arc<Mutex<Peaks>>,
    looking: Option<(Sender<()>, JoinHandle<()>)>,
}

impl Memory {
    /// Starts looking.
    pub fn watch(daemon: Option<Daemon>) -> Self {
        let peaks = Arc::new(Mutex::new(Peaks::default()));
        let (looking, stopped) = mpsc::channel();
        let seen = Arc::clone(&peaks);
        let thread = thread::spawn(move || look(daemon.as_ref(), &seen, &stopped));
        Self { peaks, looking: Some((looking, thread)) }
    }

    /// Does something and says the most that was in use meanwhile, by everybody together. There is
    /// nothing to say if it was too short to look.
    pub fn peak_during<T>(&self, work: impl FnOnce() -> T) -> (T, Option<u64>) {
        let number = lock(&self.peaks).open();
        let done = work();
        (done, lock(&self.peaks).0.remove(&number).flatten())
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        if let Some((looking, thread)) = self.looking.take() {
            drop(looking);
            let _ = thread.join();
        }
    }
}

/// The highest sum for each piece of work that has not ended.
#[derive(Debug, Default)]
struct Peaks(BTreeMap<u64, Option<u64>>);

impl Peaks {
    fn open(&mut self) -> u64 {
        let number = self.0.last_key_value().map_or(0, |(last, _)| last + 1);
        self.0.insert(number, None);
        number
    }
}

fn lock(peaks: &Mutex<Peaks>) -> MutexGuard<'_, Peaks> {
    peaks.lock().unwrap_or_else(PoisonError::into_inner)
}

fn look(daemon: Option<&Daemon>, peaks: &Mutex<Peaks>, stopped: &Receiver<()>) {
    let mut pause = TICK;
    while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(pause) {
        let started = Instant::now();
        // Work that begins while we look may not have anything to do with what we see.
        let open: Vec<u64> = lock(peaks).0.keys().copied().collect();
        let sum = in_use(daemon);
        let mut peaks = lock(peaks);
        for number in open {
            if let Some(peak) = peaks.0.get_mut(&number) {
                *peak = (*peak).max(sum);
            }
        }
        pause = (started.elapsed() * (REST - 1)).clamp(TICK, LONGEST_REST);
    }
}

/// What everything that runs for us uses right now. Nothing if there is nobody.
fn in_use(daemon: Option<&Daemon>) -> Option<u64> {
    let mut processes = daemon.map_or(Vec::new(), Daemon::processes);
    processes.extend(sys::children(std::process::id()));
    let used: Vec<u64> = families(processes).into_iter().filter_map(sys::usage).map(|usage| usage.footprint).collect();
    (!used.is_empty()).then(|| used.iter().sum())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::process::Command;

    use super::*;

    /// Holds this many megabytes for a while, once there are so many that do.
    fn hold(megabytes: u64, together: usize) -> String {
        format!(
            "perl -e '$x = \"a\" x ({megabytes} << 20); mkdir $$; select(undef, undef, undef, 0.01) until (@all = glob \"*\") >= {together}; select(undef, undef, undef, 0.6)'"
        )
    }

    /// Runs a script in a directory of its own.
    fn sh(script: &str) -> bool {
        let directory = tempfile::tempdir().unwrap();
        Command::new("sh").args(["-c", script]).current_dir(&directory).status().unwrap().success()
    }

    #[test]
    fn processes_that_run_together_are_added_up() {
        let memory = Memory::watch(None);
        let script = format!("{} & {} & wait", hold(60, 2), hold(60, 2));
        let (well, peak) = memory.peak_during(|| sh(&script));
        assert!(well);
        assert!(peak.unwrap() >= 120 << 20, "{peak:?}");
    }

    #[test]
    fn each_piece_of_work_has_its_own_peak() {
        let memory = Memory::watch(None);
        let (_, large) = memory.peak_during(|| sh(&hold(400, 1)));
        let (_, small) = memory.peak_during(|| sh(&hold(1, 1)));
        assert!(large.unwrap() >= 400 << 20 && small.unwrap() < 400 << 20, "{large:?} {small:?}");
    }

    #[test]
    fn what_was_never_seen_is_not_zero() {
        let memory = Memory::watch(None);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(memory.peak_during(|| ()).1, None);
    }
}
