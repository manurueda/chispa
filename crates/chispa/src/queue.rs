//! Whose turn it is to confirm behind, among all the worktrees of this machine.
//!
//! Each confirmation is a whole Cargo, for minutes, and nobody is looking at it. Its compilers ask for a turn of their
//! own, with those of everybody else (`chispa-cache`), and its tests do not. So this decides how many of them there are
//! at all, going by how large they were the last time.

use std::io;
use std::path::Path;
use std::time::Duration;

use chispa_permits::{Capacity, Peaks, Permits, Priority, Request, Turn};

/// One at a time for so many cores. A guess: a build keeps all of them busy at first, and only one or two at the end.
const CORES_EACH: u32 = 6;

/// All of them are one build for the permits. Of what is asked for by several builds, each one runs something in the
/// end, whether there is room for it or not. That is right for a compiler, which takes seconds.
const BUILD: u32 = 0;

/// The confirmations that run or wait, whoever asked for them.
pub struct Queue {
    permits: Permits,
    peaks: Peaks,
}

impl Queue {
    /// The one that is kept in this directory. `machine` is what there is for all the builds together.
    pub fn new(state: &Path, machine: Capacity) -> Self {
        // The other half of the memory is for what somebody is waiting for.
        let room = Capacity { cores: machine.cores.div_ceil(CORES_EACH), bytes: machine.bytes / 2 };
        let dir = state.join("confirmations");
        Self { peaks: Peaks::new(dir.join("peaks")), permits: Permits::new(dir, room) }
    }

    /// Asks for a turn for a `worktree` of this repository.
    pub fn ask(&self, worktree: &str, repository: &str, priority: Priority, patience: Duration) -> io::Result<Turn> {
        let bytes = self.peaks.expected(repository);
        self.permits.ask(Request { name: worktree.into(), client: BUILD, cores: 1, bytes, priority }, patience)
    }

    /// Remembers for the next time how large the largest process of a confirmation was: a compiler, or a test.
    pub fn learn(&self, repository: &str, largest_process: u64) {
        // Not knowing it only makes the next time less exact.
        _ = self.peaks.record(repository, largest_process);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn queue(cores: u32) -> (tempfile::TempDir, Queue) {
        let dir = tempfile::tempdir().unwrap();
        let queue = Queue::new(dir.path(), Capacity { cores, bytes: 24 * GB });
        (dir, queue)
    }

    fn ask(queue: &Queue, worktree: &str) -> Turn {
        queue.ask(worktree, "repository", Priority::Background, Duration::ZERO).unwrap()
    }

    /// The first job of a build starts in the end, whatever there is room for.
    #[test]
    fn nobody_starts_only_because_they_have_waited_for_long() {
        let (_dir, queue) = queue(6);
        let turns = [ask(&queue, "one"), ask(&queue, "two")];
        assert!(matches!(turns, [Turn::Now(_), Turn::NotYet(_)]), "six cores are for one");
        // Whoever is not waiting at this moment is not in the queue.
        let [first, Turn::NotYet(second)] = turns else { unreachable!() };
        let waiting = std::thread::spawn(|| second.wait(Duration::from_secs(20)));
        let claims = loop {
            let claims = queue.permits.claims().unwrap();
            if claims.len() == 2 {
                break claims;
            }
            assert!(!waiting.is_finished());
        };
        assert_eq!(claims[0].client, claims[1].client);
        drop(first);
        assert!(matches!(waiting.join().unwrap().unwrap(), Turn::Now(_)), "it starts when the other one ends");
    }

    #[test]
    fn it_asks_for_the_memory_that_the_last_one_took_there() {
        let (_dir, queue) = queue(12);
        let asked = |repository| {
            let _turn = queue.ask("worktree", repository, Priority::Background, Duration::ZERO).unwrap();
            queue.permits.claims().unwrap()[0].bytes
        };
        let unknown = asked("repository");
        queue.learn("repository", 4 * GB);
        assert_eq!((asked("repository"), asked("another")), (5 * GB, unknown));
        queue.learn("repository", 40 * GB);
        assert_eq!(asked("repository"), 12 * GB, "nobody can ask for more than half of the machine");
    }
}
