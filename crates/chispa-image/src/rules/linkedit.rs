//! The tables of the last segment: where each one is.

use object::macho;
use object::read::macho::LoadCommandVariant;

use crate::Rule;
use crate::image::{ENDIAN, Image};
use crate::report::Report;

/// Each table is inside the last segment.
///
/// Source:
/// [`Image::validStructureLinkedit`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/Image.cpp#L479).
pub const BOUNDS: Rule = "linkedit/bounds";

/// No two tables share a byte.
///
/// Source:
/// [`Image::validStructureLinkedit`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/Image.cpp#L476).
pub const OVERLAP: Rule = "linkedit/overlap";

/// Each table starts where the loader can read it at once: at a multiple of 8 bytes, or of 4 the indirect
/// symbols. Strings start anywhere.
///
/// Source:
/// [`Image::validStructureLinkedit`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/Image.cpp#L482).
pub const ALIGNMENT: Rule = "linkedit/alignment";

struct Table {
    name: String,
    start: u64,
    size: u64,
    alignment: u64,
}

impl Table {
    /// Never overflows: both come from 32 bits, and no entry is that large.
    fn end(&self) -> u64 {
        self.start + self.size
    }
}

pub(super) fn check(image: &Image, report: &mut Report) {
    let Some(segment) = image.segments.last() else { return };
    let (mut tables, outside): (Vec<_>, Vec<_>) =
        tables(image).into_iter().partition(|it| segment.file.start <= it.start && it.end() <= segment.file.end);
    for table in outside {
        let Table { name, start, .. } = &table;
        let end = table.end();
        report.broken(BOUNDS, format_args!("{name} takes bytes {start:#x} to {end:#x}, outside of __LINKEDIT"));
    }
    for Table { name, start, alignment, .. } in tables.iter().filter(|it| !it.start.is_multiple_of(it.alignment)) {
        report.broken(ALIGNMENT, format_args!("{name} starts at byte {start:#x}, not at a multiple of {alignment}"));
    }
    tables.sort_by_key(|it| it.start);
    for pair in tables.windows(2) {
        let (a, b, end) = (&pair[0].name, &pair[1], pair[0].end());
        if b.start < end {
            report.broken(
                OVERLAP,
                format_args!("{} starts at byte {:#x}, before the end of {a} at {end:#x}", b.name, b.start),
            );
        }
    }
}

/// Every table that the commands mention, but for the empty ones: those can be anywhere.
fn tables(image: &Image) -> Vec<Table> {
    let mut tables = Vec::new();
    let mut add = |name: &str, start: u32, size: u64, alignment| {
        if size > 0 {
            tables.push(Table { name: name.into(), start: start.into(), size, alignment });
        }
    };
    for command in &image.commands {
        match command.variant() {
            Ok(LoadCommandVariant::Symtab(it)) => {
                let symbols =
                    u64::from(it.nsyms.get(ENDIAN)) * size_of::<macho::Nlist64<object::LittleEndian>>() as u64;
                add("the table of symbols", it.symoff.get(ENDIAN), symbols, 8);
                add("the table of strings", it.stroff.get(ENDIAN), it.strsize.get(ENDIAN).into(), 1);
            }
            Ok(LoadCommandVariant::Dysymtab(it)) => {
                let indirect = u64::from(it.nindirectsyms.get(ENDIAN)) * 4;
                add("the table of indirect symbols", it.indirectsymoff.get(ENDIAN), indirect, 4);
            }
            Ok(LoadCommandVariant::DyldInfo(it)) => {
                for (name, start, size) in [
                    ("the list of rebases", it.rebase_off, it.rebase_size),
                    ("the list of binds", it.bind_off, it.bind_size),
                    ("the list of weak binds", it.weak_bind_off, it.weak_bind_size),
                    ("the list of lazy binds", it.lazy_bind_off, it.lazy_bind_size),
                    ("the list of exports", it.export_off, it.export_size),
                ] {
                    add(name, start.get(ENDIAN), size.get(ENDIAN).into(), 8);
                }
            }
            Ok(LoadCommandVariant::LinkeditData(it)) => {
                let name = format!("the table of {:?}", command.cmd());
                add(&name, it.dataoff.get(ENDIAN), it.datasize.get(ENDIAN).into(), 8);
            }
            _ => {}
        }
    }
    tables
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::samples::{MACOS_11, MACOS_12, breaks};

    /// Where each field is in its command.
    const OFFSET: usize = 8;
    const SIZE: usize = 12;
    const STRINGS: usize = 16;
    const STRINGS_SIZE: usize = 20;

    #[test]
    fn a_table_outside_is_noticed() {
        breaks(MACOS_12, BOUNDS, |it| it.set(it.command(macho::LC_FUNCTION_STARTS) + OFFSET, 0x1000));
        breaks(MACOS_12, BOUNDS, |it| it.set(it.command(macho::LC_CODE_SIGNATURE) + SIZE, 0x10000));
        breaks(MACOS_12, BOUNDS, |it| it.set(it.command(macho::LC_SYMTAB) + SIZE, u32::MAX));
    }

    #[test]
    fn two_tables_in_one_place_are_noticed() {
        breaks(MACOS_12, OVERLAP, |it| {
            let symbols = it.command(macho::LC_SYMTAB);
            it.set(symbols + STRINGS_SIZE, it.get(symbols + STRINGS_SIZE) + 16);
        });
        breaks(MACOS_11, OVERLAP, |it| {
            let lists = it.command(macho::LC_DYLD_INFO_ONLY);
            it.set(lists + SIZE, it.get(lists + SIZE) + 8);
        });
    }

    #[test]
    fn a_table_at_an_odd_place_is_noticed() {
        breaks(MACOS_12, ALIGNMENT, |it| {
            let starts = it.command(macho::LC_FUNCTION_STARTS);
            it.set(starts + OFFSET, it.get(starts + OFFSET) + 1);
            it.set(starts + SIZE, it.get(starts + SIZE) - 1);
        });
    }

    #[test]
    fn strings_can_start_anywhere() {
        let mut sample = crate::samples::Sample::new(MACOS_12);
        let symbols = sample.command(macho::LC_SYMTAB);
        sample.set(symbols + STRINGS, sample.get(symbols + STRINGS) + 1);
        sample.set(symbols + STRINGS_SIZE, sample.get(symbols + STRINGS_SIZE) - 1);
        assert!(!sample.broken().contains(&ALIGNMENT));
    }
}
