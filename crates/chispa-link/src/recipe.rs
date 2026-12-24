//! How to link a program in another place.
//!
//! What is written next to a program says how its files are on the disk, so it is only good there. This is the rest of
//! it: the words of rustc, the linker, and the names of the files. Whoever has the same files in another folder can
//! link the same program there without rustc.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::linker::Linker;

/// How a program was linked, for whoever has the same files in another place. It is of no use with another linker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipe {
    pub(crate) format: u32,
    pub(crate) args: Vec<String>,
    pub(crate) linker: Linker,
    pub(crate) files: Vec<String>,
}

impl Recipe {
    /// The object files of the program, those that rustc deletes included.
    pub fn objects(&self) -> impl Iterator<Item = &Path> {
        self.files.iter().filter(|it| self.args.contains(it)).map(Path::new)
    }

    /// The other files that the linker reads. Those of Rust are not here, because they can change, nor are those of the
    /// system.
    pub fn others(&self) -> impl Iterator<Item = &Path> {
        self.files.iter().filter(|it| !self.args.contains(it)).map(Path::new)
    }

    /// The libraries of Rust, those of the compiler included. They can be others each time, so this is all that we know
    /// of them.
    pub fn libraries(&self) -> impl Iterator<Item = &Path> {
        self.args.iter().map(Path::new).filter(|it| it.extension().is_some_and(|it| it == "rlib"))
    }

    /// The same in another place, given how a text with paths is written there.
    pub fn moved(&self, text: &dyn Fn(&str) -> String) -> Self {
        let all = |texts: &[String]| texts.iter().map(|it| text(it)).collect();
        Self { args: all(&self.args), files: all(&self.files), ..self.clone() }
    }
}
