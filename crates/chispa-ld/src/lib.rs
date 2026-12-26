//! Links again the part of a program that changes, for quick answers on a Mac with an Apple processor.
//!
//! Apple's linker takes most of an edit: for each program it reads what the system offers, looks for libraries and
//! starts another process, and all that to join a few small object files with a library that is there already. Here the
//! same is a function: in go the object files, the libraries that change and what Apple's linker said of this program
//! the last time, and out come the bytes of the program.
//!
//! # What it is for
//!
//! Only for answers that somebody confirms later, and only for what we know: arm64, plain Rust and C, and a program
//! that Apple's linker has linked before. At the first thing that we do not know [`write()`] says what it is, and
//! whoever calls has Apple's linker make the whole program. Nothing is guessed. The reason comes before anything is
//! copied, because then the other linker has to work too.
//!
//! # How it works
//!
//! 1. Every object file is cut into pieces, at its names ([`Input`]). That is done once for all the programs that use
//!    it.
//! 2. The names lead to the members of the libraries that the program needs.
//! 3. The references lead from what the system runs to everything that is alive. The rest stays out.
//! 4. Each piece gets its place, in the order in which Apple's linker would put it, and is copied there. Whoever refers
//!    to it gets its address.
//! 5. The tables for the loader, the debugger and the unwinder say where everything is, and the signature vouches for
//!    nobody, as the one of Apple's linker does.
//!
//! It opens no files, starts no threads and keeps nothing. Many threads can call it at once.

#![forbid(unsafe_code)]

mod alive;
mod code;
mod commands;
mod content;
mod exits;
mod exports;
mod file;
mod files;
mod first;
mod fixups;
mod input;
mod layout;
mod number;
mod outside;
mod part;
mod references;
mod sections;
mod signature;
mod source;
mod symbols;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod unwinding;

pub use first::First;
pub use input::Input;

use alive::Alive;
use content::Content;
use files::Files;
use layout::Layout;
use object::LittleEndian;
use outside::Outside;

/// Everything that an Apple processor reads has the small end first, but for signatures.
const ENDIAN: LittleEndian = LittleEndian;

/// Why something cannot be linked here, for people.
pub type Reason = String;

/// How the reason starts if the program asks the system for something that nobody had asked for. Then it is enough that
/// Apple's linker links it once, because [`First::read`] finds there who has it.
pub const NEW_NAME: &str = "the last time nobody asked the system for ";

/// A program that somebody wants to link.
#[derive(Clone, Copy)]
pub struct Program<'a> {
    /// Its own object files, in the order of the command line. All of each one is in the program.
    pub objects: &'a [&'a Input],
    /// The libraries that end up in it, in the order of the command line. Only the members that somebody uses are in
    /// the program.
    pub libraries: &'a [&'a Input],
    /// The library with everything that does not change. Nothing if the program is in one part.
    pub shared: Option<Shared<'a>>,
    /// What Apple's linker said of the system when it linked this program, or its shared part.
    pub first: &'a First,
    /// What its signature calls it. Apple's linker takes the name of the file.
    pub name: &'a str,
    /// Where it looks for the libraries that say `@rpath`, in order. One that comes twice counts once.
    pub run_paths: &'a [&'a str],
    /// Whether it says where debuggers find more.
    pub is_for_debuggers: bool,
}

/// A library of the loader that many programs share. It offers one name, the anchor, and everything else is at some
/// distance from it.
#[derive(Clone, Copy)]
pub struct Shared<'a> {
    /// What the loader looks for.
    pub name: &'a str,
    /// The name that it offers.
    pub anchor: &'a str,
    /// Where something of it is. Nothing if it does not have that name. The reason if it does and nobody can say where,
    /// because then the name must not come from the system.
    pub place: &'a dyn Fn(&str) -> Result<Option<Place>, Reason>,
    /// What it looks for in the program when that starts. So the program offers these names even if the object file
    /// that has them keeps them for itself.
    pub wants: &'a [String],
}

/// Where something is, seen from the anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// How many bytes after the anchor.
    pub distance: i32,
    /// Whether each thread has its own. Code uses those in another way.
    pub is_of_thread: bool,
}

/// Links a program, or says why it cannot be done here.
pub fn write(program: &Program) -> Result<Vec<u8>, Reason> {
    let files = Files::gather(program)?;
    let alive = Alive::mark(program, &files)?;
    let outside = Outside::find(program, &files, &alive)?;
    let layout = Layout::new(program, &files, &alive, &outside)?;
    let content = Content::write(&files, &outside, &layout)?;
    commands::finish(program, (&files, &alive), &outside, &layout, content)
}
