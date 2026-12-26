//! Whose turn it is to confirm behind, among all the worktrees of this machine.
//!
//! Each confirmation is a whole Cargo, for minutes, and nobody is looking at it. Its compilers ask for a turn of their
//! own, with those of everybody else (`chispa-cache`), and its tests do not. So this decides how many of them there are
//! at all, going by how large they were the last time.

use std::io;
use std::time::Duration;

use chispa_permits::{Capacity, Peaks, Permit, Permits, Priority, Request, Turn};

use crate::home::Home;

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
    /// The one of everybody, also if this home is only for a worktree under review: it is the same machine. `machine`
    /// is what there is for all the builds together.
    pub fn new(home: &Home, machine: Capacity) -> Self {
        // The other half of the memory is for what somebody is waiting for.
        let room = Capacity { cores: machine.cores.div_ceil(CORES_EACH), bytes: machine.bytes / 2 };
        let dir = home.of_everybody().state.join("confirmations");
        Self { peaks: Peaks::new(dir.join("peaks")), permits: Permits::new(dir, room) }
    }

    /// Asks for a turn for a `worktree` of this repository.
    pub fn ask(&self, worktree: &str, repository: &str, priority: Priority, patience: Duration) -> io::Result<Turn> {
        let bytes = self.peaks.expected(repository);
        self.permits.ask(Request { name: worktree.into(), client: BUILD, cores: 1, bytes, priority }, patience)
    }

    /// Remembers for the next time how large the largest process of a confirmation was: a compiler, or a test. Somebody
    /// may have stopped it before it was done.
    pub fn learn(&self, permit: &Permit, repository: &str, largest_process: u64, is_done: bool) {
        // Not knowing it only makes the next time less exact.
        _ = permit.remember(&self.peaks, repository, largest_process, is_done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn queue(cores: u32) -> (tempfile::TempDir, Queue) {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().join("state"), dir.path().join("cache"));
        (dir, Queue::new(&home, Capacity { cores, bytes: 24 * GB }))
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
        let turn = |repository| match queue.ask("worktree", repository, Priority::Background, Duration::ZERO).unwrap() {
            Turn::Now(permit) => permit,
            Turn::NotYet(_) => panic!("there is room"),
        };
        let asked = |repository| turn(repository).bytes();
        let learn = |bytes| queue.learn(&turn("repository"), "repository", bytes, true);
        let unknown = asked("repository");
        learn(4 * GB);
        assert_eq!((asked("repository"), asked("another")), (5 * GB, unknown));
        learn(40 * GB);
        assert_eq!(asked("repository"), 12 * GB, "nobody can ask for more than half of the machine");
    }
}
