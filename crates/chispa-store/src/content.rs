//! What a file holds: its name, a quick way to check it, and a copy of it.

use std::fmt;
use std::fs::File;
use std::hash::Hasher;
use std::io::{self, Write};
use std::os::unix::fs::FileExt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use twox_hash::XxHash3_64;

use crate::{Digest, sys};

/// A summary that finds damage many times faster than a digest does. It proves nothing about who
/// wrote the content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Check(u64);

impl Check {
    pub(crate) fn of(bytes: &[u8]) -> Self {
        Self(XxHash3_64::oneshot(bytes))
    }

    pub(crate) fn of_file(file: &File) -> io::Result<Self> {
        let mut check = XxHash3_64::new();
        for_each_piece(file, |piece| {
            check.write(piece);
            Ok(())
        })?;
        Ok(Self(check.finish()))
    }
}

impl fmt::Display for Check {
    /// Always 16 digits.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

/// The digest and the check of what a file holds, from reading it once.
pub(crate) fn identify(file: &File) -> io::Result<(Digest, Check)> {
    let (mut digest, mut check) = (blake3::Hasher::new(), XxHash3_64::new());
    for_each_piece(file, |piece| {
        digest.update(piece);
        check.write(piece);
        Ok(())
    })?;
    Ok((digest.into(), Check(check.finish())))
}

/// Makes `to`, a new file with the same content, which shares its blocks if the volume can.
pub(crate) fn copy(from: &File, to: &Path) -> io::Result<()> {
    if sys::clone(from, to)? {
        return Ok(());
    }
    let mut copy = File::create_new(to)?;
    for_each_piece(from, |piece| copy.write_all(piece))
}

/// Reads a whole file, however much of it was read before.
fn for_each_piece(file: &File, mut take: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
    // Small enough to be still in the processor's cache when it is hashed after being read.
    let mut piece = [0; 64 * 1024];
    let mut at = 0;
    loop {
        match file.read_at(&mut piece, at) {
            Ok(0) => return Ok(()),
            Ok(count) => {
                take(&piece[..count])?;
                at += count as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}
