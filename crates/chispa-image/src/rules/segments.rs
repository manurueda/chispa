//! The stretches of the file that the system maps, and with which permissions.

use std::fmt;

use object::macho::{self, VM_PROT_EXECUTE, VM_PROT_READ, VM_PROT_WRITE, VmProt};

use crate::Rule;
use crate::budget::Budget;
use crate::image::{ENDIAN, Image, PAGE, Section, Segment};
use crate::report::Report;

/// Each segment comes after the previous one, in the file and in memory.
///
/// Source:
/// [`UnsafeHeader::validSemanticsSegments`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L975).
pub const ORDER: Rule = "segments/order";

/// No two segments share a byte, in the file or in memory, and no two sections do.
///
/// Sources:
/// [`UnsafeHeader::validSemanticsSegments`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L959)
/// for segments, and LLVM for sections: its tools [refuse the
/// file](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/llvm/lib/Object/MachOObjectFile.cpp#L367).
pub const OVERLAP: Rule = "segments/overlap";

/// They start at a page of 16 KB, in the file and in memory. Each section starts at a multiple of what it says that
/// it needs.
///
/// Sources:
/// [`load_segment`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/mach_loader.c#L2323)
/// in the kernel for segments, and LLVM's linker, which [writes
/// sections](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/Writer.cpp#L1343).
pub const ALIGNMENT: Rule = "segments/alignment";

/// Their content is inside the file and fits in the memory they ask for, and their sections are inside of them and
/// say so.
///
/// Sources:
/// [`UnsafeHeader::validSegment`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L793),
/// and LLVM's debugger, which finds the segment of a section [by its
/// name](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lldb/source/Plugins/ObjectFile/Mach-O/ObjectFileMachO.cpp#L1752).
pub const BOUNDS: Rule = "segments/bounds";

/// Code can be read and run, data read and written, and nothing written and run. Constants that the loader
/// adjusts say that they become read-only later, and variables do not. A program does not limit a segment to less than
/// what it asks for, and only one of its segments becomes read-only.
///
/// Sources:
/// [`UnsafeHeader::validSegment`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L809)
/// in the loader. In the kernel,
/// [`load_segment`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/mach_loader.c#L2499)
/// refuses a second one that becomes read-only, and [what maps
/// them](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/osfmk/vm/vm_sanitize_error_compat.c#L251)
/// takes away what is over the limit.
pub const PERMISSIONS: Rule = "segments/permissions";

/// The code comes first and starts with the header: the loader finds the header at the start of the code.
///
/// Source:
/// [`UnsafeHeader::validSemanticsSegments`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L936).
pub const FIRST: Rule = "segments/first";

/// The last one holds the tables for the loader, and is read-only.
///
/// Source:
/// [`UnsafeHeader::validSegment`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L816)
/// for the permission, and
/// [`Image::validStructureLinkedit`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/Image.cpp#L445)
/// for the rest.
pub const LAST: Rule = "segments/last";

/// A program leaves the first 4 GB of memory alone, so that a wrong pointer stops it.
///
/// Source:
/// [`load_machfile`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/mach_loader.c#L897)
/// in the kernel.
pub const PAGE_ZERO: Rule = "segments/page-zero";

const NONE: VmProt = VmProt(0);
const READ: VmProt = VM_PROT_READ;
const READ_WRITE: VmProt = VmProt(VM_PROT_READ.0 | VM_PROT_WRITE.0);
const READ_RUN: VmProt = VmProt(VM_PROT_READ.0 | VM_PROT_EXECUTE.0);
const WRITE_RUN: VmProt = VmProt(VM_PROT_WRITE.0 | VM_PROT_EXECUTE.0);
const ALL: VmProt = VmProt(VM_PROT_READ.0 | VM_PROT_WRITE.0 | VM_PROT_EXECUTE.0);

/// The first SDK whose programs have to declare their constants: 15.4. The loader forgives older ones.
const CONSTANTS_DECLARED: u32 = 0x000f_0400;

const FOUR_GB: u64 = 1 << 32;

pub(super) fn check(image: &Image, report: &mut Report) {
    for segment in &image.segments {
        bounds(image, segment, report);
        if is_mapped(segment) {
            alignment(image, segment, report);
            permissions(image, segment, report);
        }
    }
    pairs(&image.segments, Budget::new(image.bytes.len()), report);
    for section in &image.sections {
        let segment = &image.segments[section.segment];
        if is_mapped(segment) {
            section_bounds(segment, section, report);
        }
    }
    sections_overlap(image, report);
    first(image, report);
    last(image, report);
    if image.header.filetype.get(ENDIAN) == macho::MH_EXECUTE {
        page_zero(image, report);
        limits(image, report);
        read_only(image, report);
    }
}

/// Some compilers keep notes in segments that nobody maps, and the loader accepts them. Their content still has to be
/// in the file, and in a place of its own.
fn is_mapped(segment: &Segment) -> bool {
    !(segment.address.is_empty() && segment.protection == NONE)
}

fn bounds(image: &Image, segment: &Segment, report: &mut Report) {
    let Segment { name, address, file, .. } = segment;
    let (size, room) = (file.end - file.start, address.end - address.start);
    if file.end > image.bytes.len() as u64 {
        let length = image.bytes.len();
        report.broken(BOUNDS, format_args!("{name} goes up to byte {:#x}, but the file ends at {length:#x}", file.end));
    } else if address.end == u64::MAX {
        report.broken(BOUNDS, format_args!("{name} starts at {:#x}, and memory ends before it does", address.start));
    } else if size > room && is_mapped(segment) {
        report.broken(BOUNDS, format_args!("{name} has {size:#x} bytes in the file and room for {room:#x} in memory"));
    }
}

fn section_bounds(segment: &Segment, section: &Section, report: &mut Report) {
    let name = format!("{},{}", segment.name, section.name);
    let Section { address, offset, alignment, owner, .. } = section;
    let unit = 1u64.checked_shl(*alignment);
    if !address.is_empty() && !unit.is_some_and(|it| address.start.is_multiple_of(it)) {
        let start = address.start;
        report.broken(ALIGNMENT, format_args!("{name} is at {start:#x}, and needs a multiple of 2 to the {alignment}"));
    }
    if *owner != segment.name {
        report.broken(BOUNDS, format_args!("{name} says that it is in {owner}"));
    } else if address.start < segment.address.start || address.end > segment.address.end {
        report.broken(BOUNDS, format_args!("{name} is at {address:#x?}, outside of its segment"));
    } else if !section.is_zeroed() && !address.is_empty() {
        // What tools read has to be what the system maps.
        let expected = segment.file.start.saturating_add(address.start - segment.address.start);
        let end = expected.saturating_add(address.end - address.start);
        if *offset != expected {
            report.broken(
                BOUNDS,
                format_args!("{name} says it is at byte {offset:#x}, but {expected:#x} is mapped there"),
            );
        } else if end > segment.file.end {
            report.broken(BOUNDS, format_args!("{name} goes up to byte {end:#x}, past the end of its segment"));
        }
    }
}

fn sections_overlap(image: &Image, report: &mut Report) {
    let is_inside = |it: &&Section| it.address.end <= image.segments[it.segment].address.end;
    let mut sections: Vec<_> = image.sections.iter().filter(|it| !it.address.is_empty()).filter(is_inside).collect();
    sections.sort_by_key(|it| it.address.start);
    for pair in sections.windows(2) {
        let (one, other) = (pair[0], pair[1]);
        if one.address.end > other.address.start && one.segment == other.segment {
            let (one, other, place) = (&one.name, &other.name, other.address.start);
            report.broken(OVERLAP, format_args!("{one} and {other} share a part of memory, from {place:#x}"));
        }
    }
}

fn alignment(image: &Image, segment: &Segment, report: &mut Report) {
    let Segment { name, address, file, .. } = segment;
    let offset = image.start.saturating_add(file.start);
    if !address.start.is_multiple_of(PAGE) {
        report
            .broken(ALIGNMENT, format_args!("{name} starts at address {:#x}, in the middle of a page", address.start));
    } else if !offset.is_multiple_of(PAGE) {
        report.broken(ALIGNMENT, format_args!("{name} starts at byte {offset:#x}, in the middle of a page"));
    }
}

fn permissions(image: &Image, segment: &Segment, report: &mut Report) {
    let Segment { name, protection, flags, .. } = segment;
    let expected = match name.as_ref() {
        "__TEXT" => READ_RUN,
        "__DATA" | "__DATA_CONST" => READ_WRITE,
        _ if protection.contains(WRITE_RUN) => VmProt(protection.0 & !VM_PROT_WRITE.0),
        _ => *protection,
    };
    let is_constant = flags.contains(macho::SG_READ_ONLY);
    if !ALL.contains(*protection) {
        report.broken(PERMISSIONS, format_args!("{name} has a permission that does not exist, in {:#x}", protection.0));
    } else if *protection != expected {
        let (is, expected) = (letters(*protection), letters(expected));
        report.broken(PERMISSIONS, format_args!("{name} has permissions {is} instead of {expected}"));
    } else if name == "__DATA" && is_constant {
        report.broken(
            PERMISSIONS,
            "__DATA says that it is read-only once adjusted, and nobody could change its variables",
        );
    } else if name == "__DATA_CONST" && !is_constant && sdk(image) >= CONSTANTS_DECLARED {
        report.broken(PERMISSIONS, "__DATA_CONST does not say that it is read-only once adjusted");
    }
}

/// As `ls` and `otool` write them.
fn letters(protection: VmProt) -> String {
    let letter = |bit, letter| if protection.contains(bit) { letter } else { '-' };
    [letter(VM_PROT_READ, 'r'), letter(VM_PROT_WRITE, 'w'), letter(VM_PROT_EXECUTE, 'x')].iter().collect()
}

/// The version of macOS it was built for. Zero if it does not say. That of another system has numbers of its own.
pub(super) fn sdk(image: &Image) -> u32 {
    let versions = image.commands.iter().filter_map(|it| it.build_version(ENDIAN).ok().flatten());
    let for_macos = versions.map(|(it, _)| it).filter(|it| it.platform.get(ENDIAN) == macho::PLATFORM_MACOS);
    for_macos.map(|it| it.sdk.get(ENDIAN).0).max().unwrap_or(0)
}

/// Compares each segment with all those before it: between two of them there may be one with nothing in the file, such
/// as data that is all zeros. The loader looks at every pair too. This takes from a budget, because a file that is full
/// of segments could ask for hours of it.
fn pairs(segments: &[Segment], mut budget: Budget, report: &mut Report) {
    for (place, segment) in segments.iter().enumerate() {
        if !budget.take(place) {
            return report.not_checked(ORDER, "there are so many segments that we do not compare them all");
        }
        segments[..place].iter().for_each(|it| order(it, segment, report));
    }
}

fn order(a: &Segment, b: &Segment, report: &mut Report) {
    // Only for a message, and there can be millions of pairs.
    let names = fmt::from_fn(|it| write!(it, "{} and {}", a.name, b.name));
    for (place, a, b) in [("memory", &a.address, &b.address), ("the file", &a.file, &b.file)] {
        // An empty one shares something if it is in the middle of the other.
        if a.start < b.end && b.start < a.end {
            report.broken(OVERLAP, format_args!("{names} share a part of {place}: {a:#x?} and {b:#x?}"));
        } else if b.start < a.start && !a.is_empty() && !b.is_empty() {
            report.broken(ORDER, format_args!("{names} are in the wrong order in {place}: {a:#x?} and {b:#x?}"));
        }
    }
}

fn first(image: &Image, report: &mut Report) {
    let used =
        size_of::<macho::MachHeader64<object::LittleEndian>>() as u64 + u64::from(image.header.sizeofcmds.get(ENDIAN));
    match image.segments.iter().find(|it| it.name == "__TEXT") {
        None => report.broken(FIRST, "there is no __TEXT segment"),
        Some(text) if text.file.start != 0 => {
            report.broken(FIRST, format_args!("__TEXT starts at byte {:#x}, not with the header", text.file.start));
        }
        Some(text) if text.file.end < used => {
            report
                .broken(FIRST, format_args!("__TEXT ends at byte {:#x}, in the middle of the commands", text.file.end));
        }
        Some(_) => {}
    }
}

fn last(image: &Image, report: &mut Report) {
    match image.segments.last() {
        Some(last) if last.name != "__LINKEDIT" => {
            report.broken(LAST, format_args!("the last segment is {}, not __LINKEDIT", last.name));
        }
        Some(last) if last.protection != READ => {
            let is = letters(last.protection);
            report.broken(LAST, format_args!("__LINKEDIT, the last segment, has permissions {is} instead of r--"));
        }
        // Without any segment there is no code either, and that is reported already.
        _ => {}
    }
}

fn page_zero(image: &Image, report: &mut Report) {
    let is_closed = |it: &Segment| it.protection == NONE && it.most == NONE;
    let blocks = |it: &&Segment| it.address.start == 0 && it.file.is_empty() && is_closed(it);
    let blocked = image.segments.iter().find(blocks).map_or(0, |it| it.address.end);
    if blocked < FOUR_GB {
        report.broken(PAGE_ZERO, format_args!("memory is left alone only up to {blocked:#x}, and programs need 4 GB"));
    }
}

/// The kernel says nothing when it takes a permission away. The program stops when it needs it.
fn limits(image: &Image, report: &mut Report) {
    for Segment { name, protection, most, .. } in image.segments.iter().filter(|it| !it.most.contains(it.protection)) {
        let (is, most) = (letters(*protection), letters(*most));
        report.broken(PERMISSIONS, format_args!("{name} has permissions {is}, and its limit is {most}"));
    }
}

/// The kernel remembers one, and does not start a program with two.
fn read_only(image: &Image, report: &mut Report) {
    let is_one = |it: &&Segment| it.flags.contains(macho::SG_READ_ONLY) && !it.address.is_empty();
    let mut all = image.segments.iter().filter(is_one);
    if let Some((one, other)) = all.next().zip(all.next()) {
        let (one, other) = (&one.name, &other.name);
        report.broken(PERMISSIONS, format_args!("both {one} and {other} say that they are read-only once adjusted"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{MACOS_11, MACOS_12, Sample, breaks};

    /// Where each field is in the command of a segment, and in the header of a section.
    const NAME: usize = 8;
    const ADDRESS: usize = 24;
    const SIZE: usize = 32;
    const OFFSET: usize = 40;
    const FILE_SIZE: usize = 48;
    const MOST: usize = 56;
    const PROTECTION: usize = 60;
    const FLAGS: usize = 68;
    const SECTION_SEGMENT: usize = 16;
    const SECTION_ADDRESS: usize = 32;
    const SECTION_SIZE: usize = 40;
    const SECTION_OFFSET: usize = 48;
    const SECTION_ALIGNMENT: usize = 52;
    const SECTION_FLAGS: usize = 64;

    #[test]
    fn order_is_noticed() {
        for sample in [MACOS_11, MACOS_12] {
            // Swaps the places in memory of constants and data, which have the same size.
            breaks(sample, ORDER, |it| {
                let (a, b) = (it.segment("__DATA_CONST"), it.segment("__DATA"));
                for name in it.sections_of("__DATA_CONST") {
                    let section = it.section("__DATA_CONST", &name);
                    it.set(section + SECTION_ADDRESS, it.get(section + SECTION_ADDRESS) + 0x4000);
                }
                for name in it.sections_of("__DATA") {
                    let section = it.section("__DATA", &name);
                    it.set(section + SECTION_ADDRESS, it.get(section + SECTION_ADDRESS) - 0x4000);
                }
                it.set(a + ADDRESS, it.get(a + ADDRESS) + 0x4000);
                it.set(b + ADDRESS, it.get(b + ADDRESS) - 0x4000);
            });
        }
    }

    #[test]
    fn overlap_is_noticed() {
        breaks(MACOS_12, OVERLAP, |it| it.set(it.segment("__TEXT") + SIZE, 0x8000));
        breaks(MACOS_12, OVERLAP, |it| {
            let data = it.segment("__DATA");
            it.set(data + SIZE, 0x8000);
        });
    }

    #[test]
    fn overlap_is_noticed_on_both_sides_of_data_that_is_all_zeros() {
        let with_tables_at = |distance: u32| {
            let mut sample = Sample::new(MACOS_12);
            for name in sample.sections_of("__DATA") {
                sample.set(sample.section("__DATA", &name) + SECTION_FLAGS, macho::S_ZEROFILL.0.into());
            }
            // It is nowhere in the file, so only the tables and the constants can say it.
            [OFFSET, FILE_SIZE].iter().for_each(|place| sample.set(sample.segment("__DATA") + place, 0));
            // The tables start earlier in the file, and have there what they had.
            let last = sample.segment("__LINKEDIT");
            sample.set(last + OFFSET, sample.get(last + OFFSET) - distance);
            for size in [SIZE, FILE_SIZE] {
                sample.set(last + size, sample.get(last + size) + distance);
            }
            sample.broken()
        };
        assert!(!with_tables_at(0x4000).iter().any(|it| it.starts_with("segments/")), "where the data was");
        assert_eq!(with_tables_at(0x8000), [OVERLAP], "on top of the constants");
    }

    #[test]
    fn a_file_full_of_segments_does_not_ask_for_hours_of_work() {
        let sample = Sample::new(MACOS_12);
        let segments = Image::read(&sample.0).unwrap().segments;
        let compare = |size: usize| {
            let mut report = Report::default();
            pairs(&segments, Budget::new(size), &mut report);
            assert_eq!(report.broken, []);
            report.not_checked.iter().map(|it| it.rule).collect::<Vec<_>>()
        };
        // As if there was nothing else in the file, and then as if it had a byte.
        assert_eq!(compare(0), [ORDER]);
        assert_eq!(compare(1), [""; 0]);
    }

    #[test]
    fn alignment_is_noticed() {
        breaks(MACOS_12, ALIGNMENT, |it| {
            let last = it.segment("__LINKEDIT");
            it.set(last + ADDRESS, it.get(last + ADDRESS) + 0x1000);
        });
        breaks(MACOS_12, ALIGNMENT, |it| {
            let last = it.segment("__LINKEDIT");
            it.set(last + OFFSET, it.get(last + OFFSET) + 8);
            it.set(last + FILE_SIZE, it.get(last + FILE_SIZE) - 8);
        });
    }

    #[test]
    fn content_outside_is_noticed() {
        breaks(MACOS_12, BOUNDS, |it| {
            let last = it.segment("__LINKEDIT");
            it.set(last + FILE_SIZE, it.get(last + FILE_SIZE) + 1);
        });
        breaks(MACOS_12, BOUNDS, |it| it.0.truncate(it.0.len() - 1));
        breaks(MACOS_12, BOUNDS, |it| it.set(it.segment("__LINKEDIT") + SIZE, 0));
        breaks(MACOS_12, BOUNDS, |it| it.set(it.segment("__LINKEDIT") + SIZE + 4, u32::MAX));
        breaks(MACOS_12, BOUNDS, |it| it.set(it.section("__TEXT", "__unwind_info") + SECTION_SIZE, 0x4000));
        breaks(MACOS_12, BOUNDS, |it| it.set(it.section("__TEXT", "__unwind_info") + SECTION_SIZE + 4, u32::MAX));
        breaks(MACOS_12, BOUNDS, |it| it.set(it.section("__DATA", "__data") + SECTION_ADDRESS, 0));
        breaks(MACOS_12, BOUNDS, |it| {
            let text = it.section("__TEXT", "__text") + SECTION_OFFSET;
            it.set(text, it.get(text) + 4);
        });
    }

    #[test]
    fn notes_that_nobody_maps_have_a_place_of_their_own_in_the_file() {
        let with_notes = |start: u32, size: u32| {
            let mut sample = Sample::new(MACOS_12);
            let notes = sample.segment("__DATA");
            for (place, value) in [(SIZE, 0), (PROTECTION, 0), (OFFSET, start), (FILE_SIZE, size)] {
                sample.set(notes + place, value);
            }
            sample.broken()
        };
        assert!(!with_notes(0x8000, 0x4000).iter().any(|it| it.starts_with("segments/")));
        assert_eq!(with_notes(0x4000, 0x10), [OVERLAP], "on top of the constants");
        assert_eq!(with_notes(0x10_0000, 0x10), [BOUNDS, ORDER], "after the end");
    }

    #[test]
    fn permissions_are_noticed() {
        breaks(MACOS_12, PERMISSIONS, |it| it.set(it.segment("__TEXT") + PROTECTION, 7));
        breaks(MACOS_12, PERMISSIONS, |it| it.set(it.segment("__TEXT") + PROTECTION, 1));
        breaks(MACOS_12, PERMISSIONS, |it| it.set(it.segment("__DATA") + PROTECTION, 7));
        breaks(MACOS_12, PERMISSIONS, |it| it.set(it.segment("__DATA") + PROTECTION, 1));
        breaks(MACOS_12, PERMISSIONS, |it| it.set(it.segment("__DATA_CONST") + FLAGS, 0));
        // The kernel only looks at how many are read-only later in a program. The loader looks at this one everywhere.
        let mut library = Sample::library();
        assert_eq!(library.broken(), [""; 0]);
        library.set(library.segment("__DATA") + FLAGS, macho::SG_READ_ONLY.0);
        assert_eq!(library.broken(), [PERMISSIONS]);
    }

    #[test]
    fn permissions_over_the_limit_of_a_segment_are_noticed() {
        breaks(MACOS_12, PERMISSIONS, |it| it.set(it.segment("__TEXT") + MOST, VM_PROT_READ.0));
        breaks(MACOS_12, PERMISSIONS, |it| it.set(it.segment("__DATA") + MOST, 0));
        // More than what it needs now is what older linkers wrote.
        let mut sample = Sample::new(MACOS_12);
        sample.set(sample.segment("__TEXT") + MOST, ALL.0);
        assert_eq!(sample.broken(), [""; 0]);
    }

    /// A segment can have any name, and nobody says then which permissions it needs.
    #[test]
    fn permissions_of_other_segments_are_noticed() {
        let renamed = |mut sample: Sample, place: usize, value: u32| {
            for name in sample.sections_of("__DATA") {
                sample.flip(sample.section("__DATA", &name) + SECTION_SEGMENT + 2);
            }
            let segment = sample.segment("__DATA");
            sample.flip(segment + NAME + 2);
            sample.set(segment + place, value);
            sample.broken()
        };
        // In a library nothing else looks at the limit, nor at how many are read-only later.
        let (program, library) = (Sample::new(MACOS_12), Sample::library());
        for sample in [&program, &library] {
            let usual = renamed(sample.clone(), PROTECTION, READ_WRITE.0);
            assert!(!usual.iter().any(|it| it.starts_with("segments/")), "{usual:?}");
            assert_eq!(renamed(sample.clone(), PROTECTION, READ_WRITE.0 | 8), [PERMISSIONS], "nobody knows that one");
            assert_eq!(renamed(sample.clone(), PROTECTION, ALL.0), [PERMISSIONS]);
        }
        assert_eq!(
            renamed(program, FLAGS, macho::SG_READ_ONLY.0),
            [PERMISSIONS],
            "a second one that is read-only later"
        );
    }

    #[test]
    fn the_header_goes_first() {
        breaks(MACOS_12, FIRST, |it| {
            for name in it.sections_of("__TEXT") {
                it.flip(it.section("__TEXT", &name) + SECTION_SEGMENT + 2);
            }
            it.flip(it.segment("__TEXT") + NAME + 2);
        });
    }

    #[test]
    fn the_tables_go_last_and_read_only() {
        breaks(MACOS_12, LAST, |it| {
            [PROTECTION, MOST].iter().for_each(|place| it.set(it.segment("__LINKEDIT") + place, 3));
        });
        breaks(MACOS_12, LAST, |it| it.flip(it.segment("__LINKEDIT") + NAME + 2));
    }

    #[test]
    fn the_first_4_gb_are_left_alone() {
        breaks(MACOS_12, PAGE_ZERO, |it| {
            let zero = it.segment("__PAGEZERO");
            it.set(zero + SIZE + 4, 0);
            it.set(zero + SIZE, 0x4000);
        });
        breaks(MACOS_12, PAGE_ZERO, |it| {
            [PROTECTION, MOST].iter().for_each(|place| it.set(it.segment("__PAGEZERO") + place, 1));
        });
        breaks(MACOS_12, PAGE_ZERO, |it| it.set(it.segment("__PAGEZERO") + MOST, 1));
    }

    #[test]
    fn numbers_at_the_end_of_the_world_do_not_overflow() {
        for (place, value) in [(OFFSET, u32::MAX), (SIZE, u32::MAX), (ADDRESS, u32::MAX)] {
            for half in [0, 4] {
                let mut sample = Sample::new(MACOS_12);
                let segment = sample.segment("__DATA");
                sample.set(segment + place + half, value);
                sample.set(segment + place, value & !0x3fff);
                assert!(!sample.broken().is_empty());
            }
        }
    }

    #[test]
    fn sections_on_top_of_each_other_are_noticed() {
        // The texts, on top of the unwind table that comes next.
        for program in [MACOS_11, MACOS_12] {
            breaks(program, OVERLAP, |it| {
                let texts = it.section("__TEXT", "__cstring");
                it.set(texts + SECTION_SIZE, it.get(texts + SECTION_SIZE) + 8);
            });
        }
    }

    #[test]
    fn a_section_that_does_not_start_where_it_needs_is_noticed() {
        // A multiple of 4 KB, and of more than there is.
        for alignment in [12, 63, 64, u32::MAX] {
            breaks(MACOS_12, ALIGNMENT, |it| it.set(it.section("__TEXT", "__text") + SECTION_ALIGNMENT, alignment));
        }
    }

    #[test]
    fn a_section_that_says_it_is_in_another_segment_is_noticed() {
        breaks(MACOS_12, BOUNDS, |it| it.flip(it.section("__DATA", "__data") + SECTION_SEGMENT + 2));
    }

    #[test]
    fn only_new_programs_have_to_say_that_their_constants_are_constant() {
        for (sdk, expected) in [(0x000f_0300, vec![]), (0x000f_0400, vec![PERMISSIONS])] {
            let mut sample = Sample::new(MACOS_12);
            let (version, constants) = (sample.command(macho::LC_BUILD_VERSION), sample.segment("__DATA_CONST"));
            sample.set(version + 16, sdk);
            sample.set(constants + FLAGS, 0);
            assert_eq!(sample.broken(), expected);
        }
    }

    #[test]
    fn the_version_of_another_system_says_nothing_about_macos() {
        let mut sample = Sample::library();
        let (version, constants) = (sample.command(macho::LC_BUILD_VERSION), sample.segment("__DATA_CONST"));
        sample.set(version + 16, 0x000f_0300);
        sample.set(constants + FLAGS, 0);
        // The programs of iPad had version 18.4 at the time of macOS 15.4.
        sample.add(&[macho::LC_BUILD_VERSION.0, 24, macho::PLATFORM_MACCATALYST.0, 0x000e_0000, 0x0012_0300, 0]);
        assert!(!sample.broken().contains(&PERMISSIONS));
        sample.set(version + 16, 0x000f_0400);
        assert!(sample.broken().contains(&PERMISSIONS));
    }

    #[test]
    fn a_section_can_end_with_its_segment() {
        // The last one of the code, with all the zeros that follow it.
        let last = |more: u32| {
            let mut sample = Sample::new(MACOS_12);
            let details = sample.section("__TEXT", "__eh_frame");
            let size = 0x4000 - sample.get(details + 48) + more;
            sample.set(details + 40, size);
            sample.broken()
        };
        assert_eq!(last(0), [""; 0]);
        assert_eq!(last(8), [BOUNDS]);
    }
}
