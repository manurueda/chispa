//! What this machine has.

use std::{io, thread};

use crate::{Capacity, sys};

/// What to expect of a job that nobody has seen before, in bytes. Large compilations and links take about
/// this much. To expect too much makes a job wait, and to expect too little makes the whole Mac wait.
const LARGE: u64 = 5 << 29;

impl Capacity {
    /// All the cores of this machine, and its memory without what is set aside for everything else. However
    /// much that is, a quarter of the memory stays.
    pub fn here(reserve: u64) -> io::Result<Self> {
        let cores = u32::try_from(thread::available_parallelism()?.get()).unwrap_or(u32::MAX);
        let memory = sys::memory()?;
        Ok(Self { cores, bytes: memory.saturating_sub(reserve).max(memory / 4) })
    }

    /// The memory to count for a job that nobody has seen before. It is never more than what there is for its cores:
    /// where there is little, the first build of a project would run one job after another. If they all turn out to be
    /// large, macOS says that memory is short, and then fewer start.
    pub(crate) fn guess(self, cores: u32) -> u64 {
        LARGE.min(self.bytes / u64::from(self.cores.max(1)) * u64::from(cores))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_keeps_a_reserve_but_never_all_of_it() {
        let all = Capacity::here(0).unwrap();
        assert!(all.cores >= 1 && all.bytes >= 1 << 30);
        assert_eq!(Capacity::here(1 << 28).unwrap(), Capacity { bytes: all.bytes - (1 << 28), ..all });
        assert_eq!(Capacity::here(u64::MAX).unwrap(), Capacity { bytes: all.bytes / 4, ..all });
    }

    #[test]
    fn what_nobody_has_seen_is_large_only_where_there_is_room() {
        let guess = |cores, gigabytes: u64, asked| Capacity { cores, bytes: gigabytes << 30 }.guess(asked);
        assert_eq!([guess(16, 44, 1), guess(16, 44, 8)], [LARGE; 2]);
        // A Mac with 8 GB, without what is set aside.
        assert_eq!([guess(8, 4, 1), guess(8, 4, 4)], [1 << 29, 2 << 30]);
        assert_eq!(guess(0, 4, 1), LARGE, "nobody has such a machine, and it does not break");
    }
}
