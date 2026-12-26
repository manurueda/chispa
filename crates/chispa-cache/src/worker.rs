//! Whoever does a compile: a process that Cargo has started only for that, or a thread of somebody who links many
//! programs at the same time.

use std::ffi::OsStr;
use std::io::{self, Write};
use std::sync::Arc;

use chispa_link::{Run, Shelf};

use crate::behind;
use crate::digests::Digests;

/// What is not the same for both.
pub(crate) struct Worker<'a> {
    /// What is known about the libraries, and what somebody has read in them. The threads of a process share both.
    pub digests: Arc<Digests>,
    pub shelf: Arc<Shelf>,
    /// Runs the linker.
    pub run: Run<'a>,
    /// Passes on what the compiler said: through its standard output, and through its standard error.
    pub say: &'a dyn Fn(&str, &str),
    /// Starts our program with some words, for what nobody waits for.
    pub behind: &'a dyn Fn(&[&OsStr]) -> io::Result<()>,
}

/// A process that Cargo has started. It has nothing to share, and Cargo reads what it says.
impl Default for Worker<'_> {
    fn default() -> Self {
        Self {
            digests: Arc::default(),
            shelf: Arc::default(),
            run: &|mut it| it.output(),
            say: &say,
            behind: &|words| behind::start(words),
        }
    }
}

/// If Cargo is not there any more, there is nobody to tell.
fn say(stdout: &str, stderr: &str) {
    let _ = io::stdout().write_all(stdout.as_bytes()).and_then(|()| io::stdout().flush());
    let _ = io::stderr().write_all(stderr.as_bytes());
}
