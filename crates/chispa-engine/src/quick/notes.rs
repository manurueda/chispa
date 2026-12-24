//! Small files of ours next to what Cargo builds. They go away with it, so there is nothing to clean.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// What a file says. Nothing, if it is not there or cannot be read.
pub(super) fn read<T: DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

/// Writes something that can be read again.
pub(super) fn write<T: Serialize>(file: &Path, what: &T) -> io::Result<()> {
    write_whole(file, &serde_json::to_vec(what)?)
}

/// Writes a file whole or not at all.
pub(super) fn write_whole(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut new = tempfile::NamedTempFile::new_in(file.parent().unwrap_or(Path::new("/")))?;
    new.write_all(bytes)?;
    new.persist(file).map(drop).map_err(Into::into)
}
