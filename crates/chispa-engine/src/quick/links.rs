//! Links programs without starting anybody.
//!
//! After most edits that is all that there is to do for the programs above, and a workspace can have fifty. Cargo has
//! whoever is in the place of rustc start for each of them. If somebody knows here how that one links, nobody has to.

use std::sync::atomic::AtomicBool;

use super::launch::Launch;

/// Somebody who can link a program in the place of whoever Cargo starts for it.
pub trait Links: Send + Sync {
    /// Leaves everything as this launch would. Nothing if only the launch can do it, and it can start as if nobody had
    /// tried before. Several threads ask at the same time. Once `stop` is set, nobody waits for it.
    fn link(&self, launch: &Launch, stop: &AtomicBool) -> Option<Linked>;
}

/// What a launch would have said, and what it took to do without it.
#[derive(Debug, Default)]
pub struct Linked {
    /// Through its standard error, where the compiler says what it thinks of the program.
    pub said: String,
    /// Through its standard output.
    pub printed: String,
    /// Processor time.
    pub cpu_seconds: f64,
}

/// Nobody can.
impl Links for () {
    fn link(&self, _: &Launch, _: &AtomicBool) -> Option<Linked> {
        None
    }
}
