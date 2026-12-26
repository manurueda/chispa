//! A program that stands in for a compiler: rustup, which chooses one, or what somebody wrote to do something more.
//!
//! Nobody wants to know what it does, so it writes nothing. But it has to pass our variables on to the compiler, and to
//! nobody who cannot take our library, because the system stops a program that has to load one for another processor.
//! Those for Intel are like that, and so are its own where somebody has told it not to protect them. So our variables
//! are not among those of this program, and only go with the programs that let us in (`programs`). If one of them is
//! not a compiler either, it does the same.
//!
//! Unlike in a test, nobody tells us here that a program is going to start in another folder, or for another processor.
//! Whoever stands in for a compiler does not do that.

use core::ffi::c_void;

use crate::libraries::brought;
use crate::shared::call::place_of;
use crate::shared::images::Change;
use crate::shared::system;

/// The system tells us of the program and of each of its libraries, before any of their code runs.
pub extern "C" fn loaded(header: *const c_void, slide: isize) {
    if let Some(image) = brought(header, slide) {
        image.change_calls(&changes());
    }
}

fn changes() -> [Change; 5] {
    macro_rules! change {
        ($name:ident) => {
            Change::new(stringify!($name), system::$name as *const c_void, const { place_of(stringify!($name)) })
        };
    }
    [change!(posix_spawn), change!(posix_spawnp), change!(execv), change!(execve), change!(execvp)]
}
