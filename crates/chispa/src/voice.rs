//! What we print.
//!
//! Whoever reads it may stop at any moment, as `head` does, and that does not change what happens or how it ends.

use std::fmt::{self, Display};
use std::io::{self, ErrorKind, Write};

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

/// Several things, each on its own line. Programs find them under this name.
pub struct List<'a, T>(pub &'static str, pub &'a [T]);

impl<T: Display> Display for List<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lines: Vec<_> = self.1.iter().map(ToString::to_string).collect();
        f.write_str(&lines.join("\n"))
    }
}

impl<T: Serialize> Serialize for List<'_, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("schema", &1)?;
        map.serialize_entry(self.0, self.1)?;
        map.end()
    }
}

/// Prints the answer to what was asked. Returns whether somebody may have read it.
pub fn print(answer: impl Display) -> Result<bool, String> {
    match io::stdout().write_all(&whole(answer)) {
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(false),
        done => done.map(|()| true).map_err(|error| error.to_string()),
    }
}

/// The same, as a person wants it or as a program does.
pub fn show(answer: &(impl Display + Serialize), json: bool) -> Result<bool, String> {
    if json { print(serde_json::to_string(answer).map_err(|error| error.to_string())?) } else { print(answer) }
}

/// Says something about what is going on, to whoever wants to know.
pub fn say(line: impl Display) {
    _ = io::stderr().write_all(&whole(line));
}

/// What an error says, for whoever only passes it on.
pub fn text(error: impl Display) -> String {
    error.to_string()
}

/// A line with its end. If that went on its own, somebody else who writes to the same place could get in between.
fn whole(line: impl Display) -> Vec<u8> {
    format!("{line}\n").into_bytes()
}
