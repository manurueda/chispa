//! What this machine has.

use std::{io, thread};

use crate::{Capacity, sys};

impl Capacity {
    /// All the cores of this machine, and its memory without what is set aside for everything else. However
    /// much that is, a quarter of the memory stays.
    pub fn here(reserve: u64) -> io::Result<Self> {
        let cores = u32::try_from(thread::available_parallelism()?.get()).unwrap_or(u32::MAX);
        let memory = sys::memory()?;
        Ok(Self { cores, bytes: memory.saturating_sub(reserve).max(memory / 4) })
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
}
