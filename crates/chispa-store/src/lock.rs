//! Taking turns, with locks that the kernel releases when their holder dies.

use std::fs::File;
use std::io;

/// Waits for a file or a folder to be free, and keeps it until dropped.
pub(crate) fn lock(file: File) -> io::Result<File> {
    loop {
        match file.lock() {
            // A signal woke us up, and whoever wanted to know about it already does.
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            locked => return locked.map(|()| file),
        }
    }
}
