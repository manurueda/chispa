//! What several crates do with files.

use std::fs::{self, File, Metadata, TryLockError};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

/// It is not an error that something is not there: nobody has made it yet, or somebody else was faster.
pub fn if_there<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

/// Writes a file whole or not at all, in the place of what was there. Only this user can read it. Several can do it at
/// once, and whoever reads finds what one of them has written.
///
/// If somebody kills us meanwhile, one stays with our number at the end of its name, and whoever tidies up knows those.
pub fn write_whole(file: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let ours = format!("{}-{}", process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let unfinished = file.with_added_extension(ours);
    let mut new = File::options().write(true).create(true).truncate(true).mode(0o600).open(&unfinished)?;
    let done = new.write_all(bytes).and_then(|()| fs::rename(&unfinished, file));
    done.inspect_err(|_| _ = fs::remove_file(&unfinished))
}

/// Whether nobody else has this lock. If so, it is ours for as long as the file is open.
pub fn is_free(lock: &File) -> io::Result<bool> {
    match lock.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Whether a file is still the one that others find with this name. Somebody can have taken it away before we had its
/// lock, and then they make another one.
pub fn is_at(file: &File, path: &Path) -> bool {
    let place = |it: Metadata| (it.dev(), it.ino());
    file.metadata().and_then(|ours| Ok(place(ours) == place(fs::metadata(path)?))).unwrap_or(false)
}

/// Whether a link is called like the one that Emacs has next to a file as long as somebody has not saved it, such as
/// `.#lib.rs`. That one leads nowhere, and Cargo looks at nothing whose name begins with a dot.
pub fn is_called_as_by_emacs(link: &Path) -> bool {
    link.file_name().is_some_and(|it| it.as_encoded_bytes().starts_with(b".#"))
}

/// The top directory of the disk where something is.
pub fn disk(path: &Path) -> &Path {
    let device = |it: &Path| fs::metadata(it).map(|it| it.dev()).ok();
    let here = device(path);
    path.ancestors().take_while(|it| device(it) == here).last().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_written_whole_and_nothing_else_stays() {
        let dir = tempfile::tempdir().unwrap();
        let [file, folder] = ["file", "folder"].map(|it| dir.path().join(it));
        fs::create_dir(&folder).unwrap();
        fs::write(&file, "it was longer and for everybody").unwrap();
        write_whole(&file, b"new").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(file.metadata().unwrap().mode() & 0o777, 0o600);
        assert!(write_whole(&folder, b"new").is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_lock_is_only_ours_if_the_file_is_still_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lock");
        let ours = File::create(&path).unwrap();
        assert!(is_free(&ours).unwrap() && is_at(&ours, &path));
        assert!(!is_free(&File::open(&path).unwrap()).unwrap());
        fs::remove_file(&path).unwrap();
        assert!(!is_at(&ours, &path));
        let theirs = File::create(&path).unwrap();
        assert!(is_free(&theirs).unwrap() && !is_at(&ours, &path));
    }
}
