//! The format of macOS 12: in each page, every pointer says how far the next one is.

use object::LittleEndian;
use object::macho::{
    self, DyldChainedPtr64, DyldChainedPtrArm64e, DyldChainedPtrFormat, DyldChainedStartsInImage,
    DyldChainedStartsInSegment, LinkeditDataCommand,
};
use object::read::macho::{DyldChainedFixups, DyldChainedSegment, Fixup as Raw};

use super::{Fixup, Fixups, Import, SIZE, Target, on_top, writable};
use crate::budget::Budget;
use crate::image::{ENDIAN, Image};
use crate::report::{Report, broken, not_checked};
use crate::rules::fixups::{CHAIN, IMPORT, TABLE};

type U16 = object::U16<LittleEndian>;
type U32 = object::U32<LittleEndian>;

pub(super) fn read<'a>(image: &Image<'a>, command: &LinkeditDataCommand<LittleEndian>) -> Result<Fixups<'a>, Report> {
    let data = command.data(ENDIAN, image.bytes).map_err(wrong)?;
    let chains = DyldChainedFixups::parse(ENDIAN, data).map_err(wrong)?;
    let imports = imports(&chains, data.len())?;
    let mut fixups = Vec::new();
    let mut format = None;
    for segment in chains.segments(ENDIAN).map_err(wrong)? {
        let segment = segment.map_err(wrong)?;
        let own = segment.header().pointer_format.get(ENDIAN);
        if *format.get_or_insert(own) != own {
            return Err(broken(TABLE, "the chains of each segment have another format"));
        }
        follow(image, &segment, starts(image, &chains, data, &segment)?, &imports, &mut fixups)?;
    }
    Fixups::new(fixups)
}

fn wrong(error: object::Error) -> Report {
    broken(TABLE, format_args!("the table of chained pointers makes no sense: {error}"))
}

fn imports<'a>(chains: &DyldChainedFixups<'a, LittleEndian>, size: usize) -> Result<Vec<Import<'a>>, Report> {
    let mut budget = Budget::new(size);
    let mut imports = Vec::new();
    for import in chains.imports(ENDIAN).map_err(wrong)? {
        let import = import.map_err(wrong)?;
        if !budget.take(import.name.len()) {
            return Err(not_checked(TABLE, "the names of the imports overlap so much that we do not read them"));
        }
        imports.push(Import {
            name: import.name,
            library: import.dylib,
            addend: import.addend,
            is_optional: import.weak_import,
        });
    }
    Ok(imports)
}

/// Where the chain of each page of a segment starts.
fn starts<'a>(
    image: &Image,
    chains: &DyldChainedFixups<LittleEndian>,
    data: &'a [u8],
    segment: &DyldChainedSegment<LittleEndian>,
) -> Result<&'a [U16], Report> {
    let table = &data[chains.header().starts_offset.get(ENDIAN) as usize..];
    let count = u32_at(table, 0) as usize;
    let segments = image.segments.len();
    if count != segments {
        return Err(broken(TABLE, format_args!("the table of chains has {count} segments, and the file {segments}")));
    }
    let place = size_of::<DyldChainedStartsInImage<LittleEndian>>() + segment.index() as usize * size_of::<U32>();
    let header = segment.header();
    let (size, pages) = (header.size.get(ENDIAN) as usize, usize::from(header.page_count.get(ENDIAN)));
    let start = u32_at(table, place) as usize;
    let own =
        table.get(start + size_of::<DyldChainedStartsInSegment<LittleEndian>>()..start + size).unwrap_or_default();
    object::slice_from_bytes(own, pages).map(|(starts, _)| starts).map_err(|()| {
        broken(TABLE, format_args!("the table of chains has room for {} pages, and should have {pages}", own.len() / 2))
    })
}

fn u32_at(table: &[u8], place: usize) -> u32 {
    object::from_bytes::<U32>(&table[place..]).map_or(0, |(it, _)| it.get(ENDIAN))
}

/// Goes from pointer to pointer in each page of a segment.
fn follow<'a>(
    image: &Image<'a>,
    chained: &DyldChainedSegment<'a, LittleEndian>,
    starts: &[U16],
    imports: &[Import<'a>],
    fixups: &mut Vec<Fixup<'a>>,
) -> Result<(), Report> {
    let segment = writable(image, chained.index())?;
    let header = chained.header();
    let (name, page_size) = (&segment.name, u64::from(header.page_size.get(ENDIAN)));
    let (offset, expected) = (header.segment_offset.get(ENDIAN), segment.address.start.wrapping_sub(image.base()));
    if ![0x1000, 0x4000].contains(&page_size) {
        return Err(broken(TABLE, format_args!("the chains of {name} are for pages of {page_size} bytes")));
    } else if offset != expected {
        return Err(broken(TABLE, format_args!("the chains of {name} are for offset {offset:#x}, not {expected:#x}")));
    }
    // Only programs of 32 bits need it, to tell pointers from numbers.
    let last = u64::from(header.max_valid_pointer.get(ENDIAN));
    if last != 0 && image.sections.iter().any(|it| it.address.end > last) {
        return Err(broken(
            TABLE,
            format_args!("the chains of {name} are for pointers up to {last:#x}, and there are more"),
        ));
    }
    let step = step(header.pointer_format.get(ENDIAN))?;

    let file = segment.file.start as usize..segment.file.end as usize;
    let content = &image.bytes[file];
    let mut chain = chained.fixups(ENDIAN, image.base(), content);
    for (place, start) in starts.iter().enumerate().map(|(place, it)| (place as u64, it.get(ENDIAN))) {
        if start == macho::DYLD_CHAINED_PTR_START_NONE {
            continue;
        } else if start & macho::DYLD_CHAINED_PTR_START_MULTI != 0 {
            return Err(broken(TABLE, format_args!("page {place} of {name} has more than one chain")));
        }
        let page = place * page_size..(place + 1) * page_size;
        let left =
            |_| broken(CHAIN, format_args!("the chain of page {place} of {name} goes past the end of the segment"));
        while let Some((offset, raw)) = chain.next().map_err(left)? {
            if !page.contains(&offset) {
                let message = format_args!("the chain of page {place} of {name} leaves the page, up to {offset:#x}");
                return Err(broken(CHAIN, message));
            }
            let address = segment.address.start + offset;
            fixups.push(Fixup { address, target: target(image, imports, address, &raw)? });
            let pointer = content[offset as usize..][..SIZE as usize].try_into().expect("it has just been read");
            match step(u64::from_le_bytes(pointer)) {
                0 => break,
                next @ 1..SIZE => return Err(on_top(address, address + next)),
                _ => {}
            }
        }
    }
    Ok(())
}

/// How to know how far the next pointer is.
fn step(format: DyldChainedPtrFormat) -> Result<fn(u64) -> u64, Report> {
    Ok(match format {
        macho::DYLD_CHAINED_PTR_64 | macho::DYLD_CHAINED_PTR_64_OFFSET => |it| DyldChainedPtr64(it).next() * 4,
        macho::DYLD_CHAINED_PTR_ARM64E
        | macho::DYLD_CHAINED_PTR_ARM64E_USERLAND
        | macho::DYLD_CHAINED_PTR_ARM64E_USERLAND24 => |it| DyldChainedPtrArm64e(it).next() * 8,
        _ if (macho::DYLD_CHAINED_PTR_ARM64E.0..=macho::DYLD_CHAINED_PTR_ARM64E_SEGMENTED.0).contains(&format.0) => {
            return Err(not_checked(TABLE, format_args!("we do not read chains of {format:?}")));
        }
        _ => return Err(broken(TABLE, format_args!("there is no format {} of chained pointers", format.0))),
    })
}

fn target<'a>(image: &Image, imports: &[Import<'a>], address: u64, raw: &Raw) -> Result<Target<'a>, Report> {
    match raw {
        Raw::Rebase(it) => {
            // The highest byte is a mark, and does not count for the address.
            let (mark, offset) = (it.target_offset >> 56 << 56, it.target_offset << 8 >> 8);
            Ok(Target::Own(mark | image.base().wrapping_add(offset) << 8 >> 8))
        }
        Raw::Bind(it) => match imports.get(it.ordinal as usize) {
            Some(import) => {
                // The loader does not look at whether they fit either.
                let addend = import.addend.wrapping_add(it.addend.into());
                Ok(Target::Import(Import { addend, ..*import }))
            }
            None => {
                let (place, count) = (it.ordinal, imports.len());
                let message = format_args!("the pointer at {address:#x} is for import {place}, and there are {count}");
                Err(broken(IMPORT, message))
            }
        },
        _ => Err(not_checked(TABLE, "there are pointers of the kernel, which we do not read")),
    }
}
