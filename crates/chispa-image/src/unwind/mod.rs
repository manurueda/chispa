//! How to leave each function when there is a panic: a compact table, and in DWARF what does not fit in it.

mod compact;
mod dwarf;
mod saved;

pub(crate) use compact::{Encoding, Entry, Unwind};
pub(crate) use dwarf::{Dwarf, Kept};
pub(crate) use saved::difference;
