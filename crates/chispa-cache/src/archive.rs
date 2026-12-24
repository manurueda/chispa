//! Many objects in one file, in the format of `ar`, which is where debuggers look for `archive(member)`.
//!
//! A program can have hundreds of objects of its own. Putting one file in its place is much faster than
//! putting hundreds.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use crate::beside;

const START: &[u8] = b"!<arch>\n";

/// What comes before each member: name, time, user, group, permissions and size, all as text.
const HEADER: usize = 60;

/// No name is longer.
const LONGEST: u64 = 1024;

/// Writes a new archive with some files, in order.
pub(crate) fn write(files: &[PathBuf], to: &Path) -> io::Result<()> {
    let mut archive = BufWriter::new(beside::create(to)?);
    archive.write_all(START)?;
    let mut at = START.len();
    for file in files {
        let (name, content) = (file.file_name().unwrap_or_default().as_bytes(), fs::read(file)?);
        // The name is right before the content. Zeroes after it put the content where it is aligned.
        let content_at = (at + HEADER + name.len()).next_multiple_of(8);
        let name_size = content_at - at - HEADER;
        let size = name_size + content.len();
        let name_size_as_text = format!("#1/{name_size}");
        writeln!(archive, "{name_size_as_text:<16}{:<12}{:<6}{:<6}{:<8}{size:<10}`", 0, 0, 0, "644")?;
        archive.write_all(name)?;
        archive.write_all(&[0; 8][..name_size - name.len()])?;
        archive.write_all(&content)?;
        // Every member starts at an even place.
        archive.write_all(if size.is_multiple_of(2) { b"" } else { b"\n" })?;
        at += HEADER + size.next_multiple_of(2);
    }
    archive.flush()
}

/// Puts files of an archive in these places, which have the same names. It is an error if one of them is not in it.
pub(crate) fn extract(archive: &Path, places: &[PathBuf]) -> io::Result<()> {
    let archive = File::open(archive)?;
    let name = |it: &PathBuf| it.file_name().unwrap_or_default().as_bytes().to_owned();
    let mut missing: HashMap<_, _> = places.iter().map(|it| (name(it), it)).collect();
    for member in Members::of(&archive)? {
        let Member { name, content, .. } = member?;
        let Some(place) = missing.remove(&name) else { continue };
        let mut bytes = vec![0; (content.end - content.start) as usize];
        archive.read_exact_at(&mut bytes, content.start)?;
        beside::write(place, bytes)?;
    }
    match missing.values().next() {
        Some(place) => Err(io::Error::other(format!("{} is not in the archive", place.display()))),
        None => Ok(()),
    }
}

/// A file in an archive.
pub(crate) struct Member {
    pub name: Vec<u8>,
    /// Where its name is.
    pub name_at: u64,
    pub content: Range<u64>,
    /// The content, and what comes before it.
    pub whole: Range<u64>,
}

/// The files of an archive, in order, whoever wrote it.
pub(crate) struct Members<'a> {
    archive: &'a File,
    at: u64,
    length: u64,
}

impl<'a> Members<'a> {
    pub fn of(archive: &'a File) -> io::Result<Self> {
        let mut start = [0; START.len()];
        archive.read_exact_at(&mut start, 0)?;
        if start != START { Err(broken()) } else { Ok(Self { archive, at: 8, length: archive.metadata()?.len() }) }
    }

    fn read(&mut self) -> io::Result<Member> {
        let mut header = [0; HEADER];
        self.archive.read_exact_at(&mut header, self.at)?;
        let (mut name, mut name_at) = (header[..16].to_vec(), self.at);
        let mut content = self.at + HEADER as u64..self.at + HEADER as u64;
        content.end += number(&header[48..58])?;
        // On a Mac, a name can be after the header, and then this is how long it is.
        if let Some(size) = header[..16].strip_prefix(b"#1/").map(number).transpose()? {
            if size > LONGEST {
                return Err(broken());
            }
            (name, name_at) = (vec![0; size as usize], content.start);
            self.archive.read_exact_at(&mut name, name_at)?;
            content.start += size;
        }
        // Whoever believes a number takes as much memory as it says.
        if content.start > content.end || content.end > self.length {
            return Err(broken());
        }
        let whole = self.at..content.end;
        // On Linux there is a bar after each name.
        name.truncate(name.iter().rposition(|it| !b"/ \0".contains(it)).map_or(0, |last| last + 1));
        // Every member starts at an even place.
        self.at = content.end.next_multiple_of(2);
        Ok(Member { name, name_at, content, whole })
    }
}

impl Iterator for Members<'_> {
    type Item = io::Result<Member>;

    fn next(&mut self) -> Option<Self::Item> {
        (self.at < self.length).then(|| self.read())
    }
}

fn number(digits: &[u8]) -> io::Result<u64> {
    std::str::from_utf8(digits).ok().and_then(|it| it.trim_end().parse().ok()).ok_or_else(broken)
}

fn broken() -> io::Error {
    io::Error::other("it is not an archive")
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use chispa_vandal::read_damaged;

    use super::*;

    #[test]
    fn others_can_read_it() {
        let dir = tempfile::tempdir().unwrap();
        let files = [("app.0f5gmswdbss0ytyfa270v57me.1qmyg3x.rcgu.o", "odd"), ("b.o", "even"), ("c c.o", "")];
        let paths = files.map(|(name, text)| {
            fs::write(dir.path().join(name), text).unwrap();
            dir.path().join(name)
        });
        let archive = dir.path().join("app.objects.a");
        write(&paths, &archive).unwrap();
        let ar = |args: &[&str]| {
            let output = Command::new("ar").args(args).current_dir(dir.path()).output().unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        assert_eq!(ar(&["t", "app.objects.a"]).lines().collect::<Vec<_>>(), files.map(|(name, _)| name));
        for (name, text) in files {
            assert_eq!(ar(&["p", "app.objects.a", name]), text);
        }

        // And we can read that of others.
        assert_eq!(ar(&["qcS", "theirs.a", "b.o", "c c.o", files[0].0]), "");
        for archive in [archive, dir.path().join("theirs.a")] {
            let places = ["b.o", files[0].0].map(|it| dir.path().join("out").join(it));
            let _ = fs::remove_dir_all(dir.path().join("out"));
            fs::create_dir(dir.path().join("out")).unwrap();
            extract(&archive, &places).unwrap();
            assert_eq!(places.map(|it| fs::read_to_string(it).unwrap()), ["even", "odd"], "{archive:?}");
            let missing = extract(&archive, &[dir.path().join("out/d.o")]).unwrap_err().to_string();
            assert!(missing.contains("d.o"), "{missing}");
        }
    }

    #[test]
    fn half_an_archive_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let (object, archive) = (dir.path().join("a.o"), dir.path().join("a.a"));
        fs::write(&object, "an object").unwrap();
        write(std::slice::from_ref(&object), &archive).unwrap();
        let whole = fs::read(&archive).unwrap();
        for end in 0..whole.len() - 1 {
            fs::write(&archive, &whole[..end]).unwrap();
            assert!(extract(&archive, std::slice::from_ref(&object)).is_err(), "{end} bytes");
        }
        for (at, digit) in [(0, b'?'), (START.len() + 48, b'x'), (START.len() + 3, b'9')] {
            let mut broken = whole.clone();
            broken[at] = digit;
            fs::write(&archive, broken).unwrap();
            assert!(extract(&archive, std::slice::from_ref(&object)).is_err(), "at {at}");
        }
    }

    #[test]
    fn a_damaged_archive_breaks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("archive");
        let places = ["b.o", "a longer name than the others.o"].map(|it| dir.path().join(it));
        places.iter().for_each(|it| fs::write(it, "an object").unwrap());
        write(&places, &archive).unwrap();
        // The other one is as on Linux.
        let theirs = format!("!<arch>\n{:<48}{:<10}`\nan index{:<48}{:<10}`\ncode", "/", 8, "b.o/", 4);
        let samples = [fs::read(&archive).unwrap(), theirs.into_bytes()];
        read_damaged(&samples, move |bytes| {
            let archive = dir.path().join("archive");
            fs::write(&archive, bytes).unwrap();
            let _ = extract(&archive, &places);
            let _ = extract(&archive, &places[..1]);
        });
    }

    #[test]
    fn objects_start_where_processors_like_them() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<_> = (0..9).map(|n| dir.path().join("x".repeat(n + 1) + ".o")).collect();
        paths.iter().enumerate().for_each(|(n, it)| fs::write(it, format!("#here{}", "y".repeat(n))).unwrap());
        let archive = dir.path().join("a.a");
        write(&paths, &archive).unwrap();
        let bytes = fs::read(archive).unwrap();
        let places: Vec<_> = (0..bytes.len()).filter(|at| bytes[*at..].starts_with(b"#here")).collect();
        assert_eq!(places.len(), 9);
        assert!(places.iter().all(|it| it % 8 == 0), "{places:?}");
    }
}
