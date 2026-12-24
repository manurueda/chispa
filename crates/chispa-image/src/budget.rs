//! A limit for what a small file can ask for.

/// How many times over a table can be read. Real ones have each name once or twice.
const TIMES: usize = 64;

/// How much is left to read of a table whose entries can share bytes. Without it, a damaged file of a few MB
/// could ask for the same long name a million times.
pub(crate) struct Budget(usize);

impl Budget {
    /// For a table of some bytes.
    pub fn new(size: usize) -> Self {
        Self(size.saturating_mul(TIMES))
    }

    pub fn is_over(&self) -> bool {
        self.0 == 0
    }

    /// Takes something out of it. Whether there was enough. If not, it is over.
    pub fn take(&mut self, size: usize) -> bool {
        let left = self.0.checked_sub(size);
        self.0 = left.unwrap_or(0);
        left.is_some()
    }
}
