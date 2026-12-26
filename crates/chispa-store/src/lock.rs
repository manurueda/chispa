//! Taking turns, with locks that the kernel releases when their holder dies.

use std::fs::{File, TryLockError};
use std::io;
use std::thread;
use std::time::{Duration, Instant};

/// How long to wait for whoever changes a file of a folder, which takes less than a thousandth of a second. Whoever
/// takes longer than this was stopped in the middle of it, for example with Ctrl-Z, and nobody knows until when.
const PATIENCE: Duration = Duration::from_secs(2);

const A_MOMENT: Duration = Duration::from_millis(1);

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

/// The same for what nobody needs for long. It is an error if somebody does not let go of it.
pub(crate) fn lock_soon(file: File) -> io::Result<File> {
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Err(TryLockError::WouldBlock) if started.elapsed() < PATIENCE => thread::sleep(A_MOMENT),
            Err(TryLockError::WouldBlock) => return Err(io::ErrorKind::TimedOut.into()),
            Err(TryLockError::Error(error)) => return Err(error),
            Ok(()) => return Ok(file),
        }
    }
}
