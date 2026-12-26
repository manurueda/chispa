//! In only one of these files, a function calls a macro that writes something for others.

#[macro_use]
mod write;
mod loud;
pub mod quiet;

pub use loud::{Late, Stamp, stamp};

pub struct Free;
