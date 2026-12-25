//! What whoever builds gives to whoever runs the tests.
//!
//! This is all that there is between the two. Who runs the tests does not know who has built.

use std::path::PathBuf;

use super::launch::Launch;
use crate::Event;

/// How a build ended.
pub(super) enum Build {
    Ready(Ready),
    /// There is nothing to run, and this is the whole answer.
    Over(Vec<Event>),
}

/// All that was asked for is built.
pub(super) struct Ready {
    /// In the order in which Cargo would run them.
    pub starts: Vec<Start>,
    /// How many things the compiler has warned about.
    pub warnings: usize,
    pub cpu_seconds: f64,
}

/// A test program that can start.
pub(super) struct Start {
    /// As Cargo would start it.
    pub launch: Launch,
    /// What the answer calls it.
    pub name: String,
    /// What people read before its output.
    pub title: String,
    /// What to give Cargo so that it runs only this one.
    pub rerun: String,
    /// The programs that it can run without anybody telling it now where they are.
    pub untold: Vec<PathBuf>,
}
