//! What we do when Cargo starts us to link a program, done here for our own engine.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use chispa_engine::{Launch, Linked, Links};

/// This program, as Cargo starts it in the place of rustc.
pub struct Ourselves {
    program: PathBuf,
    links: chispa_cache::Links,
}

impl Ourselves {
    /// `program` is where this one is.
    pub fn new(program: PathBuf) -> Self {
        Self { links: chispa_cache::Links::new(program.clone()), program }
    }
}

impl Links for Ourselves {
    fn link(&self, launch: &Launch, stop: &AtomicBool) -> Option<Linked> {
        // Somebody can have put another one in the place of rustc, and nobody knows what that one does.
        if launch.program != self.program {
            return None;
        }
        let linked = self.links.link(&launch.args, &launch.dir, &launch.variables, stop)?;
        Some(Linked { said: linked.stderr, printed: linked.stdout, cpu_seconds: linked.cpu_seconds })
    }
}
