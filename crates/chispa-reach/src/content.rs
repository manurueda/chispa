//! What the files of a program have in them, but for what nobody here looks at.
//!
//! Most of a file can be there for debuggers, or for other compilations. It is not in the program, so it does not have
//! to be in memory either.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use object::read::archive::ArchiveFile;
use object::read::{self, Object as _, ObjectSection, ReadCache, ReadRef};
use object::{SectionFlags, elf};

/// To leave out less than this, in bytes, is more work than to read it.
const LEAST: u64 = 1 << 14;

/// What is in a file, with zeros in the place of what [`groups`](crate::groups) does not look at.
pub fn content(path: &Path) -> io::Result<Vec<u8>> {
    without_holes(File::open(path)?)
}

fn without_holes(mut file: impl Read + Seek) -> io::Result<Vec<u8>> {
    let length = file.seek(SeekFrom::End(0))?;
    // One that makes no sense is read whole, and whoever looks at it says why.
    let mut holes = holes(&mut file).unwrap_or_default();
    holes.retain(|it| it.end <= length);
    holes.push(length..length);
    holes.sort_unstable_by_key(|it| it.start);
    // The system gives no memory for zeros until somebody writes there.
    let (mut bytes, mut at) = (vec![0; length as usize], 0);
    for hole in holes {
        if at < hole.start {
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut bytes[at as usize..hole.start as usize])?;
        }
        at = at.max(hole.end);
    }
    Ok(bytes)
}

/// Where that is.
fn holes(file: &mut (impl Read + Seek)) -> read::Result<Vec<Range<u64>>> {
    let mut holes = Vec::new();
    for (start, size) in members(file)? {
        // What it reads to find them does not stay.
        let cache = ReadCache::new(&mut *file);
        let Ok(object) = read::File::parse(cache.range(start, size)) else { continue };
        let is_inside = |it: &(u64, u64)| it.0.checked_add(it.1).is_some_and(|end| end <= size);
        let unused = object.sections().filter(is_for_others).filter_map(|it| it.file_range());
        holes.extend(unused.filter(is_inside).filter(|it| it.1 >= LEAST).map(|(at, size)| {
            let at = start + at;
            at..at + size
        }));
    }
    Ok(holes)
}

/// Where each object file starts, and its size: those of a library, or the only one.
fn members(file: &mut (impl Read + Seek)) -> read::Result<Vec<(u64, u64)>> {
    let cache = ReadCache::new(file);
    let magic = object::archive::MAGIC;
    if (&cache).read_bytes_at(0, magic.len() as u64) != Ok(&magic[..]) {
        return Ok((&cache).len().into_iter().map(|it| (0, it)).collect());
    }
    ArchiveFile::parse(&cache)?.members().map(|it| it.map(|it| it.file_range())).collect()
}

/// Whether a section is not in the program. [`pieces`](crate::pieces) looks at no byte of those, only at how they are.
fn is_for_others<'a>(section: &impl ObjectSection<'a>) -> bool {
    match section.flags() {
        SectionFlags::Elf { sh_type, sh_flags } => sh_type == elf::SHT_PROGBITS && !sh_flags.contains(elf::SHF_ALLOC),
        SectionFlags::MachO { .. } => matches!(section.segment_name(), Ok(Some("__DWARF" | "__LLVM"))),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::testing::object;

    /// Something with enough in it for a debugger.
    fn large() -> Vec<u8> {
        let one = |it| format!("struct s{it} {{ int first{it}; long second{it}; }}; struct s{it} it{it};\n");
        object(&(0..500).map(one).collect::<String>())
    }

    #[test]
    fn what_is_left_out_is_only_for_debuggers() {
        let whole = large();
        let bytes = without_holes(Cursor::new(&whole)).unwrap();
        assert!(bytes.len() == whole.len() && bytes != whole);
        let sections = |bytes| {
            let file = read::File::parse(bytes).unwrap();
            let own = file.sections().filter(|it| !is_for_others(it));
            own.map(|it| it.data().unwrap().to_vec()).collect::<Vec<_>>()
        };
        assert_eq!(sections(&bytes[..]), sections(&whole[..]));
    }

    #[test]
    fn what_the_program_reads_stays_however_large_it_is() {
        let size = 2 * LEAST as usize;
        let bytes = object(&format!("const char table[] = {{{}}};", "7,".repeat(size)));
        let bytes = without_holes(Cursor::new(&bytes)).unwrap();
        assert!(bytes.iter().filter(|it| **it == 7).count() >= size);
    }

    #[test]
    fn a_damaged_file_is_as_it_is_or_has_zeros() {
        chispa_vandal::read_damaged(&[large()], |damaged| {
            let bytes = without_holes(Cursor::new(damaged)).unwrap();
            assert_eq!(bytes.len(), damaged.len());
            assert!(bytes.iter().zip(damaged).all(|(it, was)| it == was || *it == 0));
        });
    }
}
