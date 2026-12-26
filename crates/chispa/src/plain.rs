//! Cargo, as if Chispa were not here. It is what happens when we cannot work somewhere.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use crate::cli::Ask;

/// Becomes Cargo, so nothing of what it prints, waits for or ends with is different. Returns only if it cannot.
pub fn cargo(ask: &Ask, json: bool) -> io::Error {
    let mut cargo = Command::new("cargo");
    let color = ask.color.map(|it| if it { "--color=always" } else { "--color=never" });
    cargo.arg(ask.action.name()).args(ask.quiet.then_some("--quiet")).args(color).args(&ask.args);
    if json {
        // There, programs expect only what we say.
        cargo.stdout(Stdio::from(io::stderr()));
    }
    cargo.exec()
}
