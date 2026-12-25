//! The addresses that the loader writes when a program starts.
//!
//! A program can be anywhere in memory, and so can the other images. So wherever it has an address, the loader adjusts
//! it. In each page of 16 KB those places are a chain: every one says what it wants and how far the next one is. A
//! table says where each chain starts, and what the program wants of others.
//!
//! There are two ways to write an address of the program itself. Apple's linker chooses the newer one, the distance
//! from the start of the program, for macOS 12 and later. Here it is always the older one, the whole address, as in
//! LLVM's linker: the kernel and every loader that knows these chains read both.

use std::collections::HashMap;

use object::macho::{self, DyldChainedFixupsHeader, DyldChainedStartsInImage, DyldChainedStartsInSegment};
use object::{U16, U32, U64, bytes_of};

use crate::layout::{Layout, Mapped};
use crate::outside::Import;
use crate::part::{BASE, PAGE, Segment};
use crate::{ENDIAN, LittleEndian, Reason};

/// What the loader writes, and where.
#[derive(Default)]
pub(crate) struct Fixups<'a> {
    /// The first place of each chain, in order.
    starts: Vec<u32>,
    /// The last place of the last one.
    last: Option<u32>,
    /// What the program wants of others: the number of a library, a name there, and how far from it.
    imports: Vec<(u8, &'a str, i32)>,
    /// The place in the list above of each import, by its number and what is added to it.
    numbers: HashMap<(u32, i32), u32>,
}

/// The size of an address.
const ADDRESS: usize = 8;

/// Each chain has the distance to its next place in these bits of an address, in steps of 4 bytes.
const NEXT: u32 = 51;

/// The mark of an address in another image.
const IS_OUTSIDE: u64 = 1 << 63;

impl<'a> Fixups<'a> {
    /// Writes the address of something of the program itself. Whoever calls goes from the first place to the last.
    pub fn own(&mut self, bytes: &mut [u8], at: u32, target: u32) {
        self.link(bytes, at, BASE + u64::from(target));
    }

    /// Writes the address of something of another image, or of what is some bytes after it.
    pub fn outside(
        &mut self,
        bytes: &mut [u8],
        at: u32,
        (number, import): (u32, &Import<'a>),
        more: i32,
    ) -> Result<(), Reason> {
        let distance =
            import.distance.checked_add(more).ok_or("it refers to something too far away in another image")?;
        let next = self.imports.len() as u32;
        let place = *self.numbers.entry((number, more)).or_insert(next);
        if place == next {
            self.imports.push((import.library, import.offered, distance));
        }
        self.link(bytes, at, IS_OUTSIDE | u64::from(place));
        Ok(())
    }

    /// Adds a place to its chain, or starts another one if it is in another page.
    fn link(&mut self, bytes: &mut [u8], at: u32, value: u64) {
        match self.last.replace(at) {
            Some(last) if last / PAGE == at / PAGE => {
                let previous = bytes[last as usize..].first_chunk_mut().expect("it is before this one");
                let steps = u64::from((at - last) / 4) << NEXT;
                *previous = (u64::from_le_bytes(*previous) | steps).to_le_bytes();
            }
            _ => self.starts.push(at),
        }
        bytes[at as usize..][..ADDRESS].copy_from_slice(&value.to_le_bytes());
    }

    /// The table for the loader.
    pub fn table(&self, layout: &Layout) -> Result<Vec<u8>, Reason> {
        let word = |it: usize| U32::new(ENDIAN, it as u32);
        // The loader counts the segments that nobody can touch and the one of the tables too.
        let count = layout.segments.len() + 2;
        let mut starts = Vec::new();
        let mut places = vec![0_u32; count];
        for (at, own) in layout.segments.iter().enumerate().filter(|it| it.1.segment != Segment::Text) {
            if let Some(chains) = self.chains(own) {
                places[at + 1] = (starts_size(count) + starts.len()) as u32;
                starts.extend(chains);
            }
        }
        let (imports, names) = self.names()?;
        let first = size_of::<DyldChainedFixupsHeader<LittleEndian>>().next_multiple_of(ADDRESS);
        let imports_start = first + starts_size(count) + starts.len();
        let header = DyldChainedFixupsHeader {
            fixups_version: word(0),
            starts_offset: word(first),
            imports_offset: word(imports_start),
            symbols_offset: word(imports_start + imports.len()),
            imports_count: word(self.imports.len()),
            imports_format: U32::new(ENDIAN, macho::DYLD_CHAINED_IMPORT_ADDEND),
            symbols_format: word(0),
        };
        let mut table = bytes_of(&header).to_vec();
        table.resize(first, 0);
        table.extend(bytes_of(&DyldChainedStartsInImage { seg_count: word(count) }));
        table.extend(places.iter().flat_map(|it| it.to_le_bytes()));
        table.resize(first + starts_size(count), 0);
        table.extend([starts, imports, names].concat());
        Ok(table)
    }

    /// Where the chains of a segment start: one number for each of its pages.
    fn chains(&self, own: &Mapped) -> Option<Vec<u8>> {
        let mut pages = vec![macho::DYLD_CHAINED_PTR_START_NONE; (own.file / PAGE) as usize];
        for at in self.starts.iter().filter(|it| (own.start..own.start + own.file).contains(*it)) {
            pages[((at - own.start) / PAGE) as usize] = (at % PAGE) as u16;
        }
        // Those at the end do not count.
        let count = pages.iter().rposition(|it| *it != macho::DYLD_CHAINED_PTR_START_NONE)? + 1;
        let size = size_of::<DyldChainedStartsInSegment<LittleEndian>>() + count * size_of::<u16>();
        let header = DyldChainedStartsInSegment {
            size: U32::new(ENDIAN, size as u32),
            page_size: U16::new(ENDIAN, PAGE as u16),
            pointer_format: U16::new(ENDIAN, macho::DYLD_CHAINED_PTR_64),
            segment_offset: U64::new(ENDIAN, own.start.into()),
            max_valid_pointer: U32::new(ENDIAN, 0),
            page_count: U16::new(ENDIAN, count as u16),
        };
        let mut table = bytes_of(&header).to_vec();
        table.extend(pages[..count].iter().flat_map(|it| it.to_le_bytes()));
        table.resize(size.next_multiple_of(ADDRESS), 0);
        Some(table)
    }

    /// What the program wants of others, and the names for it. Most of them are the same: the one of the shared part.
    fn names(&self) -> Result<(Vec<u8>, Vec<u8>), Reason> {
        let (mut imports, mut names) = (Vec::new(), vec![0]);
        let mut places = HashMap::new();
        for (library, name, distance) in &self.imports {
            let place = *places.entry(name).or_insert(names.len() as u32);
            if place as usize == names.len() {
                names.extend(name.as_bytes());
                names.push(0);
            }
            imports.extend((u32::from(*library) | place << 9).to_le_bytes());
            imports.extend(distance.to_le_bytes());
        }
        // There are 23 bits for the place of a name.
        if names.len() >> 23 != 0 { Err("it has too many names of the system".into()) } else { Ok((imports, names)) }
    }
}

/// How much the list of where the chains of each segment are takes.
fn starts_size(segments: usize) -> usize {
    ((segments + 1) * size_of::<u32>()).next_multiple_of(ADDRESS)
}
