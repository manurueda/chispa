//! How much memory everything that runs for us uses at once, and how many of its threads want to run.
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

/// What everything that ran for us had while something was being done.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Seen {
    /// The most memory that all of it had at one moment, in bytes.
    pub peak_bytes: u64,
    /// The most threads that wanted to run at one moment, whether or not there was a processor for each of them.
    pub most_threads: u64,
    /// The threads of all the looks together.
    threads: u64,
    looks: u32,
}

/// Looks at our children, at all that they started and at the daemon, until it is dropped.
#[derive(Debug)]
pub struct Memory {
    seen: Arc<Mutex<Open>>,
    looking: Option<(Sender<()>, JoinHandle<()>)>,
}

impl Memory {
    /// Starts looking.
    pub fn watch(daemon: Option<Daemon>) -> Self {
        let seen = Arc::new(Mutex::new(Open::default()));
        let (looking, stopped) = mpsc::channel();
        let ours = Arc::clone(&seen);
        let thread = thread::spawn(move || look(daemon.as_ref(), &ours, &stopped));
        Self { seen, looking: Some((looking, thread)) }
    }

    /// Does something and says what everybody together had meanwhile. There is nothing to say if it was too short to
    /// look.
    pub fn seen_during<T>(&self, work: impl FnOnce() -> T) -> (T, Option<Seen>) {
        let number = lock(&self.seen).open();
        let done = work();
        (done, lock(&self.seen).0.remove(&number).filter(|it| it.looks > 0))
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

impl Seen {
    /// How many threads wanted to run, on average.
    pub fn threads(&self) -> f64 {
        self.threads as f64 / f64::from(self.looks.max(1))
    }

    fn add(&mut self, bytes: u64, threads: u64) {
        self.peak_bytes = self.peak_bytes.max(bytes);
        self.most_threads = self.most_threads.max(threads);
        self.threads += threads;
        self.looks += 1;
    }
}

/// What has been seen of each piece of work that has not ended.
#[derive(Debug, Default)]
struct Open(BTreeMap<u64, Seen>);

impl Open {
    fn open(&mut self) -> u64 {
        let number = self.0.last_key_value().map_or(0, |(last, _)| last + 1);
        self.0.insert(number, Seen::default());
        number
    }
}

fn lock(seen: &Mutex<Open>) -> MutexGuard<'_, Open> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

fn look(daemon: Option<&Daemon>, seen: &Mutex<Open>, stopped: &Receiver<()>) {
    let mut pause = TICK;
    while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(pause) {
        let started = Instant::now();
        // Work that begins while we look may not have anything to do with what we see.
        let open: Vec<u64> = lock(seen).0.keys().copied().collect();
        if let Some((bytes, threads)) = in_use(daemon) {
            let mut seen = lock(seen);
            for number in open {
                seen.0.entry(number).and_modify(|it| it.add(bytes, threads));
            }
        }
        pause = (started.elapsed() * (REST - 1)).clamp(TICK, LONGEST_REST);
    }
}

/// The memory of everything that runs for us right now, and its threads that want to run. Nothing if there is nobody.
fn in_use(daemon: Option<&Daemon>) -> Option<(u64, u64)> {
    let mut processes = daemon.map_or(Vec::new(), Daemon::processes);
    processes.extend(sys::children(std::process::id()));
    let there = families(processes).into_iter().filter_map(|it| Some((sys::usage(it)?.footprint, sys::running(it))));
    there.reduce(|(bytes, threads), (more_bytes, more_threads)| (bytes + more_bytes, threads + more_threads))
}

#[cfg(test)]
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
        let (well, seen) = memory.seen_during(|| sh(&script));
        assert!(well);
        assert!(seen.unwrap().peak_bytes >= 120 << 20, "{seen:?}");
    }

    /// Other tests start programs too, so there is no saying how many there are at most.
    #[test]
    fn threads_that_want_to_run_count_whether_or_not_there_is_a_processor_for_them() {
        let memory = Memory::watch(None);
        let many = 2 * thread::available_parallelism().unwrap().get();
        // They work until some moment, and not until they have used so much of a processor.
        let works = "perl -e '$end = time + 2; 1 while time < $end' &";
        let (_, busy) = memory.seen_during(|| sh(&format!("{} wait", works.repeat(many))));
        let (_, asleep) = memory.seen_during(|| sh("sleep 0.5"));
        let (busy, asleep) = (busy.unwrap(), asleep.unwrap());
        // Where others are at work too, some of them begin when the first ones have ended.
        assert!(busy.most_threads >= many as u64 && busy.threads() > many as f64 / 4.0, "{busy:?}");
        assert!(asleep.threads() < busy.threads() / 2.0, "{asleep:?}");
    }

    #[test]
    fn each_piece_of_work_has_its_own_peak() {
        let memory = Memory::watch(None);
        let [large, small] = [400, 1].map(|megabytes| memory.seen_during(|| sh(&hold(megabytes, 1))).1.unwrap());
        assert!(large.peak_bytes >= 400 << 20 && small.peak_bytes < 400 << 20, "{large:?} {small:?}");
    }

    #[test]
    fn what_was_never_seen_is_not_zero() {
        let memory = Memory::watch(None);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(memory.seen_during(|| ()).1, None);
    }
}
