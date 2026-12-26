//! Small files of ours next to what Cargo builds. They go away with it, so there is nothing to clean. Where there is
//! one for each thing that somebody asks, they are in a folder of their own, and only the newest ones stay.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Those that stay in a folder. A plan of a large workspace can have a megabyte.
pub(super) const MOST: usize = 32;

/// Where to write something about a program or a library. That is next to it, or next to its folder if it has one for
/// itself, because since 1.102 Cargo empties that one each time that it makes it again.
pub(super) fn about(file: &Path, what: &str) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{what}.chispa"));
    let folder = file.parent().unwrap_or(file);
    let is_own = folder.ends_with("out") && folder.with_file_name("fingerprint").is_dir();
    if is_own { folder.with_file_name(name) } else { folder.join(name) }
}

/// What a file says. Nothing, if it is not there or cannot be read.
pub(super) fn read<T: DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

/// Writes something that can be read again. If the file says that already it stays as it is, because to make a new one
/// takes much longer than to read it.
pub(super) fn write<T: Serialize>(file: &Path, what: &T) -> io::Result<()> {
    let text = serde_json::to_vec(what)?;
    if fs::read(file).is_ok_and(|it| it == text) { Ok(()) } else { write_whole(file, &text) }
}

/// The same in a folder where only the newest ones stay, each one called like the hash of a question.
pub(super) fn write_among<T: Serialize>(file: &Path, what: &T) -> io::Result<()> {
    let folder = file.parent().unwrap_or(Path::new("/"));
    // Only this one. If somebody has deleted all that is above it meanwhile, it has to stay away.
    _ = fs::create_dir(folder);
    let is_one_more = !file.exists();
    write(file, what)?;
    if is_one_more { keep_the_newest(folder) } else { Ok(()) }
}

fn keep_the_newest(folder: &Path) -> io::Result<()> {
    let time = |it: fs::DirEntry| Some((it.metadata().ok()?.modified().ok()?, it.path()));
    // The folder can be a link to somewhere else.
    let is_ours = |it: &fs::DirEntry| is_hash(&it.file_name());
    let mut all: Vec<_> = fs::read_dir(folder)?.flatten().filter(is_ours).filter_map(time).collect();
    all.sort();
    all.iter().rev().skip(MOST).try_for_each(|it| fs::remove_file(&it.1))
}

/// The beginning of a hash, for the name of a file.
pub(super) fn hash(key: &blake3::Hasher) -> String {
    key.finalize().to_hex()[..16].to_owned()
}

fn is_hash(name: &OsStr) -> bool {
    name.len() == 16 && name.as_bytes().iter().all(u8::is_ascii_hexdigit)
}

/// Writes a file whole or not at all.
fn write_whole(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut new = tempfile::NamedTempFile::new_in(file.parent().unwrap_or(Path::new("/")))?;
    new.write_all(bytes)?;
    new.persist(file).map(drop).map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;

    use super::*;

    #[test]
    fn what_is_about_a_program_stays_when_cargo_deletes_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = |it: &str| dir.path().join(it);
        ["1/out", "1/fingerprint", "mine/out"].iter().for_each(|it| fs::create_dir_all(path(it)).unwrap());
        for (file, found) in [
            ("1/out/leaf", "1/leaf.launch.chispa"),
            ("mine/out/leaf", "mine/out/leaf.launch.chispa"),
            ("debug/leaf", "debug/leaf.launch.chispa"),
        ] {
            assert_eq!(about(&path(file), "launch"), path(found));
        }
    }

    #[test]
    fn nobody_makes_a_file_again_that_says_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes");
        let written = |what: &str| {
            write(&file, &what).unwrap();
            assert_eq!(read(&file), Some(what.to_owned()));
            file.metadata().unwrap().ino()
        };
        let first = written("one");
        // As long as this one is open, no other file has its number.
        let _open = fs::File::open(&file).unwrap();
        assert_eq!(written("one"), first);
        assert_ne!(written("two"), first);
    }
}
