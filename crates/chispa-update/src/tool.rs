//! The programs that come with macOS, which know more of the network and of signatures than this one has to.

use std::process::{Command, Stdio};

/// What it says, or what it complains about.
pub(crate) fn run(tool: &mut Command) -> Result<String, String> {
    let done = tool.stdin(Stdio::null()).output().map_err(|error| error.to_string())?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    if done.status.success() { Ok(text(&done.stdout)) } else { Err(text(&done.stderr)) }
}
