//! The few things that every file of ours needs.

use std::fs::{self, DirBuilder, File};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// Makes sure that a directory exists. Only this user can enter the ones that are new.
pub fn directory(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

/// Makes sure that a directory exists where there is one for it. If there is none, somebody has taken away everything
/// of ours, and whoever was still working behind must not bring it back.
pub fn folder(dir: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(dir) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        other => other,
    }
}

/// The content of a file, if it is there.
pub fn read(file: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        other => other.map(Some),
    }
}

/// What there is in a directory, if it is there.
pub fn list(dir: &Path) -> io::Result<Vec<PathBuf>> {
    match fs::read_dir(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        entries => entries?.map(|it| Ok(it?.path())).collect(),
    }
}

/// Makes sure that a file does not exist.
pub fn remove(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Opens a file to write in it, and creates it for this user only.
pub fn open(file: &Path, options: impl Fn(&mut fs::OpenOptions) -> &mut fs::OpenOptions) -> io::Result<File> {
    options(File::options().create(true).mode(0o600)).open(file)
}
