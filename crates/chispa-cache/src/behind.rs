//! What nobody waits for: a process of our own does it when Cargo already has what it wanted.

use std::ffi::OsStr;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

/// To delete what was used longest ago.
pub(crate) const MAKE_ROOM: &str = "--make-room";
/// To keep what rustc remembers of a crate. When the compiler started and its command line come after it.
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
    leave(Command::new(std::env::current_exe()?.canonicalize()?).args(words))
}

/// Starts a program of ours that nobody waits for.
pub(crate) fn leave(program: &mut Command) -> io::Result<()> {
    program.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // It goes on when Cargo ends, or when somebody presses Ctrl-C.
    program.process_group(0).spawn().map(drop)
}
