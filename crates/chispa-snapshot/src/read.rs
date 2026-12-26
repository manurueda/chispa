//! Reads files, and makes sure that nobody changes them meanwhile.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;

use rustix::fs::{CWD, FileType, Mode, OFlags, fstat, openat, readlinkat};
use rustix::io::Errno;

use crate::content::{Format, Oid};
use crate::stat::Stat;

/// Somebody who saves this many times while we read one file is not going to stop.
const TRIES: usize = 10;

/// The name of what a file says and what the system says of it, both at the same moment. There may be
/// no file. If somebody wants the text too, it is left there.
pub(crate) fn read(
    root: BorrowedFd,
    path: &[u8],
    format: Format,
    mut text: Option<&mut Vec<u8>>,
) -> io::Result<Option<(Stat, Oid)>> {
    for _ in 0..TRIES {
        let Some(before) = Stat::at(root, path)? else { return Ok(None) };
        // What changes from now on has another time, so whatever we read is what goes with this one.
        before.settle();
        let content = match before.kind() {
            FileType::RegularFile => file(root, path, &before, format, text.as_deref_mut())?,
            FileType::Symlink => match readlinkat(root, path, Vec::new()) {
                Ok(target) => {
                    if let Some(text) = text.as_deref_mut() {
                        target.as_bytes().clone_into(text);
                    }
                    Some(format.name_bytes(target.as_bytes()))
                }
                Err(Errno::NOENT | Errno::INVAL) => None,
                Err(error) => return Err(error.into()),
            },
            _ => return Ok(None),
        };
        if let Some(content) = content
            && Stat::at(root, path)? == Some(before)
        {
            return Ok(Some((before, content)));
        }
    }
    Err(io::Error::new(ErrorKind::ResourceBusy, "it changes all the time"))
}

/// What a file says, wherever its name leads. If it is a pipe or a device, that could go on forever, so it is an error.
pub(crate) fn whole(path: &Path) -> io::Result<Vec<u8>> {
    let not_a_file = || io::Error::new(ErrorKind::InvalidInput, "it is not a file");
    let is_file = |it: fs::Metadata| if it.is_file() { Ok(()) } else { Err(not_a_file()) };
    // To open a pipe is not harmless: whoever is writing there would go on.
    is_file(fs::metadata(path)?)?;
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let mut file = File::from(openat(CWD, path, flags, Mode::empty())?);
    is_file(file.metadata()?)?;
    let mut text = Vec::new();
    file.read_to_end(&mut text)?;
    Ok(text)
}

/// Reads a file, if it is still the one that we saw.
fn file(
    root: BorrowedFd,
    path: &[u8],
    seen: &Stat,
    format: Format,
    text: Option<&mut Vec<u8>>,
) -> io::Result<Option<Oid>> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = match openat(root, path, flags, Mode::empty()) {
        Ok(file) => file,
        Err(Errno::NOENT | Errno::LOOP) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let is_same = |file: BorrowedFd| fstat(file).map(|it| Stat::from(it) == *seen);
    if !is_same(file.as_fd())? {
        return Ok(None);
    }
    let mut file = File::from(file);
    let Some(text) = text else { return format.name(seen.size, file) };
    text.clear();
    file.read_to_end(text)?;
    Ok(Some(format.name_bytes(text)))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;
    use std::os::unix::ffi::OsStrExt;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn whoever_changes_a_file_that_was_read_gives_it_another_time() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("file");
        for round in 0..200 {
            fs::write(&path, "one").unwrap();
            let path = path.as_os_str().as_encoded_bytes();
            let (stat, _) = read(CWD, path, Format::Sha1, None).unwrap().unwrap();
            fs::write(OsStr::from_bytes(path), "two").unwrap();
            assert_ne!(Stat::at(CWD, path).unwrap(), Some(stat), "round {round}");
        }
    }

    #[test]
    fn it_says_what_is_there() {
        let dir = TempDir::new().unwrap();
        let path = |name: &str| [dir.path().as_os_str().as_encoded_bytes(), b"/", name.as_bytes()].concat();
        let read = |name: &str| {
            let mut text = b"from before".to_vec();
            let content = read(CWD, &path(name), Format::Sha1, None).unwrap().map(|(_, content)| content);
            let again = super::read(CWD, &path(name), Format::Sha1, Some(&mut text)).unwrap();
            assert_eq!(again.map(|(_, content)| content), content);
            assert!(content.is_none_or(|it| it == Format::Sha1.name_bytes(&text)));
            content
        };
        fs::write(dir.path().join("file"), "hello\n").unwrap();
        std::os::unix::fs::symlink("file", dir.path().join("link")).unwrap();
        assert_eq!(read("file"), Some(Format::Sha1.name_bytes(b"hello\n")));
        assert_eq!(read("link"), Some(Format::Sha1.name_bytes(b"file")));
        assert_eq!((read("nothing"), read("file/below"), read(".")), (None, None, None));
    }
}
