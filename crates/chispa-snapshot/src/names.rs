//! Remembers what files say, so that nobody reads them twice.

use std::path::Path;

use crate::content::Oid;
use crate::memory::{Memory, What};
use crate::stat::Stat;

/// What is known of the files of a worktree, or of a submodule in it, from the last time.
#[derive(Clone)]
pub(crate) struct Names<'a> {
    memory: &'a Memory,
    /// Where this submodule is.
    below: Vec<u8>,
}

impl<'a> Names<'a> {
    pub fn new(memory: &'a Memory) -> Self {
        Self { memory, below: Vec::new() }
    }

    /// What is known of a submodule.
    pub fn below(&self, directory: &[u8]) -> Self {
        Self { memory: self.memory, below: [&self.below[..], directory, b"/"].concat() }
    }

    /// The content of a file, if nobody has touched it since it was read.
    pub fn find(&self, path: &[u8], now: &Stat) -> Option<Oid> {
        let known = self.memory.find(&[&self.below[..], path].concat())?;
        match known.what {
            What::Content(name) if self.memory.vouches(known, now) => Some(name),
            _ => None,
        }
    }
}

/// Reads what was remembered. If that is not possible, nothing is known.
pub(crate) fn recall(file: Option<&Path>) -> Memory {
    file.and_then(|it| Memory::read(it).ok().flatten()).unwrap_or_default()
}
