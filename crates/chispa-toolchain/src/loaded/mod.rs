//! Which libraries a compiler loads from outside of its own directory.
//!
//! Those of rustup only need what comes with the system. Homebrew and the distributions of Linux have one LLVM for
//! everybody, somewhere else, and they update it without touching the compiler. After that it can make something else.
//!
//! Each one has the name by which the system finds it, links included. So it also shows if that leads to another file.
//! On Linux what comes with the system is among them, such as the library of C. On a Mac that is not in any file.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[cfg(not(target_os = "macos"))]
use linux::find;
#[cfg(target_os = "macos")]
use mac::find;

#[cfg(not(target_os = "macos"))]
mod linux;
// It only reads files, so its tests can run anywhere.
#[cfg(any(target_os = "macos", test))]
mod mac;

/// Where Linux has written down which file each library is. After a change there the same name can lead to another
/// file, and the one from before may still be as it was. A Mac has none, because there each name says where its library
/// is.
pub const LIST: &str = "/etc/ld.so.cache";

/// All that a compiler loads when it starts, except from `own`, where its toolchain has the others. It is an error if
/// we cannot tell where one is.
pub fn by(compiler: &Path, own: &Path) -> io::Result<BTreeSet<PathBuf>> {
    let mut start = Vec::new();
    File::open(compiler)?.take(2).read_to_end(&mut start)?;
    // A script loads nothing by itself.
    if start == b"#!" { Ok(BTreeSet::new()) } else { find(compiler, own) }
}

fn unknown(name: &str) -> io::Error {
    io::Error::other(format!("we cannot tell what it loads: {name}"))
}
