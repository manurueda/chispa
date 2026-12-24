//! What nobody waits for: a process of our own does it when Cargo already has what it wanted.

use std::ffi::OsStr;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

/// To delete what was used longest ago.
pub(crate) const MAKE_ROOM: &str = "--make-room";
/// To keep what rustc remembers of a crate. The command line of the compiler comes after it.
pub(crate) const KEEP_SESSION: &str = "--keep-session";
/// To make the part that a program can share with others. The program comes after it.
pub(crate) const PREPARE_PART: &str = "--prepare-part";

/// Whether this is the first word of one of those processes. No compiler has a name like these.
pub(crate) fn is_ours(word: &OsStr) -> bool {
    [MAKE_ROOM, KEEP_SESSION, PREPARE_PART].iter().any(|it| word == *it)
}

/// Starts this program again with these words.
pub(crate) fn start(words: impl IntoIterator<Item = impl AsRef<OsStr>>) -> io::Result<()> {
    // By its own name, and not by the one that rustc may have given us.
    let mut command = Command::new(std::env::current_exe()?.canonicalize()?);
    command.args(words).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // It goes on when Cargo ends, or when somebody presses Ctrl-C.
    command.process_group(0).spawn().map(drop)
}
