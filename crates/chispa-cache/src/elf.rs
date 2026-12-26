//! What a program or a library of Linux says of the libraries that it wants, which is in its dynamic section.

use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::FileExt;
use std::path::Path;

/// 64 bits, and the first byte of a number is the least one: all the machines that we know have these.
const START: &[u8] = b"\x7fELF\x02\x01";
const HEADER_SIZE: usize = 64;
const SEGMENT_SIZE: usize = 56;
const ENTRY_SIZE: usize = 16;

const PT_LOAD: u64 = 1;
const PT_DYNAMIC: u64 = 2;

const DT_NULL: u64 = 0;
const DT_NEEDED: u64 = 1;
const DT_STRTAB: u64 = 5;
const DT_STRSZ: u64 = 10;
const DT_SONAME: u64 = 14;
const DT_RPATH: u64 = 15;
const DT_RUNPATH: u64 = 29;

/// More than any of these parts has. What says that it has more is damaged.
const LARGEST: u64 = 64 << 20;

/// What it wants, and what it is called for whoever wants it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Wants {
    /// The name that a library gives itself, if it does. That of its file can be another one.
    pub own_name: Option<String>,
    /// The names of libraries.
    pub libraries: Vec<String>,
    /// Lists of folders where to look for them, divided by colons.
    pub folders: Vec<String>,
}

/// A part of the file that is somewhere else in memory.
struct Segment {
    kind: u64,
    offset: u64,
    address: u64,
    size: u64,
}

/// What a file wants. Nothing if it is no program or library for these machines.
pub(crate) fn wants(file: &Path) -> io::Result<Option<Wants>> {
    let file = File::open(file)?;
    let mut header = Vec::new();
    (&file).take(HEADER_SIZE as u64).read_to_end(&mut header)?;
    if header.len() < HEADER_SIZE || !header.starts_with(START) {
        return Ok(None);
    }
    let segments = segments(&file, &header)?;
    let Some(dynamic) = segments.iter().find(|it| it.kind == PT_DYNAMIC) else { return Ok(Some(Wants::default())) };
    let dynamic = part(&file, dynamic.offset, dynamic.size)?;
    let entries = dynamic.as_chunks::<ENTRY_SIZE>().0.iter().map(|it| (number(it, 0, 8), number(it, 8, 8)));
    let entries: Vec<_> = entries.take_while(|(tag, _)| *tag != DT_NULL).collect();
    let value = |wanted: u64| entries.iter().find(|(tag, _)| *tag == wanted).map(|it| it.1);
    let (Some(address), Some(size)) = (value(DT_STRTAB), value(DT_STRSZ)) else { return Ok(Some(Wants::default())) };
    let texts = Texts { file: &file, at: offset(&segments, address).ok_or_else(damaged)?, size };
    let all = |tags: &[u64]| {
        let entries = entries.iter().filter(|(tag, _)| tags.contains(tag));
        entries.map(|(_, at)| texts.read(*at)).collect::<io::Result<Vec<_>>>()
    };
    let (libraries, folders) = (all(&[DT_NEEDED])?, all(&[DT_RPATH, DT_RUNPATH])?);
    Ok(Some(Wants { own_name: all(&[DT_SONAME])?.pop(), libraries, folders }))
}

fn segments(file: &File, header: &[u8]) -> io::Result<Vec<Segment>> {
    let (at, size, count) = (number(header, 32, 8), number(header, 54, 2), number(header, 56, 2));
    if count > 0 && size != SEGMENT_SIZE as u64 {
        return Err(damaged());
    }
    let segment = |it: &[u8; SEGMENT_SIZE]| Segment {
        kind: number(it, 0, 4),
        offset: number(it, 8, 8),
        address: number(it, 16, 8),
        size: number(it, 32, 8),
    };
    Ok(part(file, at, size * count)?.as_chunks().0.iter().map(segment).collect())
}

/// Where in the file is what will be at an address.
fn offset(segments: &[Segment], address: u64) -> Option<u64> {
    let mut loaded = segments.iter().filter(|it| it.kind == PT_LOAD);
    loaded.find_map(|it| it.offset.checked_add(address.checked_sub(it.address).filter(|inside| *inside < it.size)?))
}

fn part(file: &File, at: u64, size: u64) -> io::Result<Vec<u8>> {
    if size > LARGEST {
        return Err(damaged());
    }
    let mut bytes = vec![0; size as usize];
    file.read_exact_at(&mut bytes, at)?;
    Ok(bytes)
}

/// The number of so many bytes that is there. Who calls has made sure that they are.
fn number(bytes: &[u8], at: usize, size: usize) -> u64 {
    bytes[at..at + size].iter().rev().fold(0, |all, byte| (all << 8) | u64::from(*byte))
}

/// All the texts of a file, each one until its zero. The names of all that a library offers are there too: megabytes,
/// in those of the compiler. So nobody reads more than the ones that they want.
struct Texts<'a> {
    file: &'a File,
    /// Where in the file they are.
    at: u64,
    size: u64,
}

impl Texts<'_> {
    /// The one that starts there.
    fn read(&self, start: u64) -> io::Result<String> {
        /// Longer than most names.
        const PIECE: u64 = 256;
        let (mut text, mut left) = (Vec::new(), self.size.checked_sub(start).ok_or_else(damaged)?);
        while left > 0 {
            let at = self.at.checked_add(self.size - left).ok_or_else(damaged)?;
            let piece = part(self.file, at, left.min(PIECE))?;
            left -= piece.len() as u64;
            if let Some(end) = piece.iter().position(|it| *it == 0) {
                text.extend(&piece[..end]);
                return Ok(String::from_utf8_lossy(&text).into_owned());
            }
            text.extend(piece);
        }
        Err(damaged())
    }
}

fn damaged() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "its dynamic section is damaged")
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// Where the file is in memory.
    const ADDRESS: u64 = 0x1000;

    /// The smallest library that wants others.
    pub fn library(libraries: &[&str], folders: &[&str]) -> Vec<u8> {
        called(None, libraries, folders)
    }

    /// The same, and it gives itself a name.
    pub fn called(own_name: Option<&str>, libraries: &[&str], folders: &[&str]) -> Vec<u8> {
        made(own_name, libraries, folders, 0)
    }

    /// One that wants others, and has so many bytes of names for whoever wants something of it.
    #[cfg(target_os = "linux")]
    pub fn offering(libraries: &[&str], names: usize) -> Vec<u8> {
        made(None, libraries, &[], names)
    }

    fn made(own_name: Option<&str>, libraries: &[&str], folders: &[&str], names: usize) -> Vec<u8> {
        let mut texts = vec![0];
        let mut entries = Vec::new();
        let wanted = libraries.iter().map(|it| (DT_NEEDED, *it)).chain(folders.iter().map(|it| (DT_RUNPATH, *it)));
        let all = own_name.map(|it| (DT_SONAME, it)).into_iter().chain(wanted);
        for (tag, name) in all {
            entries.push((tag, texts.len() as u64));
            texts.extend(name.bytes().chain([0]));
        }
        texts.resize(texts.len() + names, 0);
        let dynamic = (HEADER_SIZE + 2 * SEGMENT_SIZE) as u64;
        let size = ((entries.len() + 3) * ENTRY_SIZE) as u64;
        entries.extend([(DT_STRTAB, ADDRESS + dynamic + size), (DT_STRSZ, texts.len() as u64), (DT_NULL, 0)]);

        let mut file = START.to_vec();
        file.resize(HEADER_SIZE, 0);
        file[32] = HEADER_SIZE as u8;
        file[54] = SEGMENT_SIZE as u8;
        file[56] = 2;
        let whole = dynamic + size + texts.len() as u64;
        for (kind, offset, size) in [(PT_LOAD, 0, whole), (PT_DYNAMIC, dynamic, size)] {
            let numbers = [kind, offset, ADDRESS + offset, ADDRESS + offset, size, size, 0];
            file.extend(numbers.iter().flat_map(|it| it.to_le_bytes()));
        }
        file.extend(entries.iter().flat_map(|(tag, value)| [tag.to_le_bytes(), value.to_le_bytes()]).flatten());
        file.extend(texts);
        file
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn read(bytes: &[u8]) -> io::Result<Option<Wants>> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, bytes).unwrap();
        wants(&file)
    }

    #[test]
    fn a_library_says_what_it_wants_and_where_that_is() {
        let library = testing::called(Some("liba.so.1"), &["libb.so.1", "libc.so.6"], &["/opt/lib:$ORIGIN"]);
        let texts = |all: &[&str]| all.iter().map(|it| (*it).to_owned()).collect::<Vec<_>>();
        let expected = Wants {
            own_name: Some("liba.so.1".into()),
            libraries: texts(&["libb.so.1", "libc.so.6"]),
            folders: texts(&["/opt/lib:$ORIGIN"]),
        };
        assert_eq!(read(&library).unwrap(), Some(expected));
        assert_eq!(read(&testing::library(&[], &[])).unwrap(), Some(Wants::default()));
    }

    /// Before there was the other one, this was the only way to say it, and some linkers still do.
    #[test]
    fn the_folders_can_be_written_in_the_old_way() {
        let mut library = testing::library(&["libb.so.1"], &["/opt/lib"]);
        let at = library.windows(8).position(|it| it == DT_RUNPATH.to_le_bytes()).unwrap();
        library[at] = DT_RPATH as u8;
        assert_eq!(read(&library).unwrap().unwrap().folders, ["/opt/lib"]);
    }

    #[test]
    fn what_is_no_library_wants_nothing() {
        for other in [&b""[..], b"!<arch>\n", b"GROUP ( /lib/libc.so.6 )", &[0; 200]] {
            assert_eq!(read(other).unwrap(), None);
        }
    }

    #[test]
    fn a_name_can_be_long_but_it_has_to_end() {
        let long = "l".repeat(1000);
        let mut library = testing::library(&["libb.so.1", &long], &[]);
        assert_eq!(read(&library).unwrap().unwrap().libraries, ["libb.so.1", &long]);
        *library.last_mut().unwrap() = b'l';
        assert!(read(&library).is_err());
    }

    /// The compiler comes with libraries that have megabytes of names, and every program wants one of them.
    #[cfg(target_os = "linux")]
    #[test]
    fn nobody_reads_the_names_of_all_that_a_library_offers() {
        let has_read = || {
            let said = fs::read_to_string("/proc/thread-self/io").unwrap();
            said.lines().find_map(|it| it.strip_prefix("rchar: ")).unwrap().parse::<u64>().unwrap()
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("liba.so");
        fs::write(&file, testing::offering(&["libb.so.1"], 1 << 20)).unwrap();
        let before = has_read();
        assert_eq!(wants(&file).unwrap().unwrap().libraries, ["libb.so.1"]);
        let read = has_read() - before;
        assert!(read < 10_000, "{read} bytes");
    }

    #[test]
    fn one_that_is_cut_is_an_error_wherever_that_is() {
        let library = testing::library(&["libb.so.1"], &["/opt/lib"]);
        for length in HEADER_SIZE..library.len() {
            assert!(read(&library[..length]).is_err(), "{length}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_program_wants_the_library_of_c() {
        let wants = wants(&std::env::current_exe().unwrap()).unwrap().unwrap();
        assert!(wants.libraries.iter().any(|it| it == "libc.so.6"), "{wants:?}");
    }
}
