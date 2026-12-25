//! The names of what the program has inside and of what it takes from others.

use std::ops::Range;

use object::macho;
use object::read::macho::LoadCommandVariant;

use crate::Rule;
use crate::image::{ENDIAN, Image};
use crate::report::Report;
use crate::symbols::{Symbol, Symbols};

/// Three groups, one after another: symbols of its own, those that others can use, and those it takes from
/// others.
///
/// Source:
/// [`Image::validStructureLinkedit`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/Image.cpp#L318)
/// for where each group starts, and
/// [`NListSymbolTable`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/NListSymbolTable.cpp#L184)
/// for what is looked up in each one.
pub const GROUPS: Rule = "symbols/groups";

/// Each name starts and ends inside the table of strings.
///
/// Source: LLVM, whose tools [refuse the
/// file](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/llvm/lib/Object/MachOObjectFile.cpp#L1804).
/// The loader [skips the
/// symbol](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/NListSymbolTable.cpp#L244).
pub const STRINGS: Rule = "symbols/strings";

/// A symbol of its own is where it says: in a section that exists, and inside of it.
///
/// Source: LLVM, whose tools [refuse the
/// file](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/llvm/lib/Object/MachOObjectFile.cpp#L1780)
/// if the section does not exist.
pub const SECTION: Rule = "symbols/section";

/// A symbol from another library says from which one, and it is one that the program loads.
///
/// Source: LLVM, whose tools [refuse the
/// file](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/llvm/lib/Object/MachOObjectFile.cpp#L1791).
pub const LIBRARY: Rule = "symbols/library";

/// Each pointer to something external, and each jump to one, says which symbol it is for.
///
/// Source: Apple's
/// [`mach-o/loader.h`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/EXTERNAL_HEADERS/mach-o/loader.h#L482).
pub const INDIRECT: Rule = "symbols/indirect";

pub(super) fn check(image: &Image, symbols: &Symbols, report: &mut Report) {
    strings(symbols, report);
    groups(image, symbols, report);
    let libraries = image.libraries().len();
    for symbol in symbols.all.iter().filter(|it| !it.flags.is_stab()) {
        match symbol.flags.typ() {
            macho::N_SECT => section(image, symbol, report),
            macho::N_UNDF => library(symbol, libraries, report),
            _ => {}
        }
    }
    indirect(image, symbols, report);
}

fn strings(symbols: &Symbols, report: &mut Report) {
    for (place, _) in symbols.all.iter().enumerate().filter(|(_, it)| it.name == Symbol::NO_END) {
        let message = "goes past the end of the table of strings, or shares too much of it with others";
        report.broken(STRINGS, format_args!("the name of symbol {place} {message}"));
    }
}

fn groups(image: &Image, symbols: &Symbols, report: &mut Report) {
    let mut commands = image.commands.iter().map(|it| it.variant());
    let Some(Ok(LoadCommandVariant::Dysymtab(it))) =
        commands.find(|it| matches!(it, Ok(LoadCommandVariant::Dysymtab(_))))
    else {
        if !symbols.all.is_empty() {
            report.broken(GROUPS, "there is a table of symbols, but nothing says where each group starts");
        }
        return;
    };
    let mut expected = 0u64;
    let mut starts = Vec::new();
    for (group, start, count) in [
        ("its own symbols", it.ilocalsym, it.nlocalsym),
        ("the symbols for others", it.iextdefsym, it.nextdefsym),
        ("the symbols from others", it.iundefsym, it.nundefsym),
    ] {
        let start = u64::from(start.get(ENDIAN));
        if start != expected {
            return report.broken(GROUPS, format_args!("{group} start at place {start}, and should at {expected}"));
        }
        starts.push(start as usize);
        expected += u64::from(count.get(ENDIAN));
    }
    let total = symbols.all.len();
    if expected != total as u64 {
        return report.broken(GROUPS, format_args!("the groups have {expected} symbols, and the table has {total}"));
    }
    for (place, symbol) in symbols.all.iter().enumerate() {
        let group = match (symbol.is_from_others(), symbol.flags.is_stab() || !symbol.flags.is_ext()) {
            (_, true) => 0,
            (false, false) => 1,
            (true, false) => 2,
        };
        let is = starts.iter().filter(|it| **it <= place).count() - 1;
        if group != is {
            let name = symbol.display();
            report
                .broken(GROUPS, format_args!("{name}, symbol {place}, is in group {is} and belongs in group {group}"));
        }
    }
}

fn section(image: &Image, symbol: &Symbol, report: &mut Report) {
    let (name, address) = (symbol.display(), symbol.value);
    let place = usize::from(symbol.section);
    let Some(section) = place.checked_sub(1).and_then(|it| image.sections.get(it)) else {
        let count = image.sections.len();
        return report.broken(SECTION, format_args!("{name} is in section {place}, and there are {count}"));
    };
    // The one for the header of the file is in no section, and names the first one.
    let is_header = place == 1 && address == image.base();
    // Some mark the end of something.
    let Range { start, end } = section.address;
    if !(start..=end).contains(&address) && !is_header {
        let section = &section.name;
        report.broken(SECTION, format_args!("{name} is at {address:#x}, outside of its section, {section}"));
    }
}

fn library(symbol: &Symbol, libraries: usize, report: &mut Report) {
    let library = symbol.description.library();
    let is_special =
        matches!(library, macho::SELF_LIBRARY_ORDINAL | macho::DYNAMIC_LOOKUP_ORDINAL | macho::EXECUTABLE_ORDINAL);
    if !is_special && usize::from(library.0) > libraries {
        let (name, library) = (symbol.display(), library.0);
        report.broken(LIBRARY, format_args!("{name} comes from library {library}, and it loads {libraries}"));
    }
}

fn indirect(image: &Image, symbols: &Symbols, report: &mut Report) {
    for section in &image.sections {
        let entries = section.indirect_count();
        let first = u64::from(section.first_indirect);
        let total = symbols.indirect.len() as u64;
        if entries > 0 && first + entries > total {
            let (name, last) = (&section.name, first + entries);
            report.broken(INDIRECT, format_args!("{name} needs entries up to {last}, and the table has {total}"));
        }
    }
    for (place, symbol) in symbols.indirect.iter().enumerate() {
        if symbol.get(ENDIAN).is_abs() && !symbol.get(ENDIAN).is_local() {
            report.broken(INDIRECT, format_args!("entry {place} is for a symbol and for none at the same time"));
        }
        if let Some(index) = symbol.get(ENDIAN).index()
            && index as usize >= symbols.all.len()
        {
            let total = symbols.all.len();
            report.broken(INDIRECT, format_args!("entry {place} is for symbol {index}, and there are {total}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::samples::{MACOS_11, MACOS_12, Sample, breaks, check};

    /// Where each field is in the entry of a symbol.
    const TYPE: usize = 4;
    const SECTION_NUMBER: usize = 5;
    const LIBRARY_NUMBER: usize = 7;
    const VALUE: usize = 8;

    /// Where each field is in the command with the groups.
    const LOCAL_COUNT: usize = 12;
    const DEFINED_START: usize = 16;
    const DEFINED_COUNT: usize = 20;
    const UNDEFINED_START: usize = 24;
    const UNDEFINED_COUNT: usize = 28;
    const INDIRECT_OFFSET: usize = 56;

    #[test]
    fn groups_that_do_not_follow_each_other_are_noticed() {
        for field in [8, LOCAL_COUNT, DEFINED_START, DEFINED_COUNT, UNDEFINED_START, UNDEFINED_COUNT] {
            for sample in [MACOS_11, MACOS_12] {
                breaks(sample, GROUPS, |it| {
                    let field = it.command(macho::LC_DYSYMTAB) + field;
                    it.set(field, it.get(field) + 1);
                });
            }
        }
    }

    #[test]
    fn a_symbol_in_the_wrong_group_is_noticed() {
        // The first of those that others can use, among those of its own.
        breaks(MACOS_12, GROUPS, |it| {
            let groups = it.command(macho::LC_DYSYMTAB);
            for (field, more) in [(LOCAL_COUNT, 1), (DEFINED_START, 1), (DEFINED_COUNT, u32::MAX)] {
                it.set(groups + field, it.get(groups + field).wrapping_add(more));
            }
        });
        // The first of those from others, among those that others can use.
        breaks(MACOS_12, GROUPS, |it| {
            let groups = it.command(macho::LC_DYSYMTAB);
            for (field, more) in [(DEFINED_COUNT, 1), (UNDEFINED_START, 1), (UNDEFINED_COUNT, u32::MAX)] {
                it.set(groups + field, it.get(groups + field).wrapping_add(more));
            }
        });
        breaks(MACOS_12, GROUPS, |it| it.flip(it.symbol("_main") + TYPE));
    }

    #[test]
    fn a_name_outside_the_table_is_noticed() {
        breaks(MACOS_12, STRINGS, |it| it.set(it.symbol("_main"), 0x10000));
        breaks(MACOS_12, STRINGS, |it| {
            let table = it.command(macho::LC_SYMTAB);
            let end = (it.get(table + 16) + it.get(table + 20)) as usize;
            it.0[end - 16..end].fill(b'x');
        });
    }

    #[test]
    fn a_symbol_outside_its_section_is_noticed() {
        for section in [0, 200] {
            breaks(MACOS_12, SECTION, |it| {
                let counter = it.symbol("_counter");
                it.0[counter + SECTION_NUMBER] = section;
            });
        }
        breaks(MACOS_12, SECTION, |it| it.set(it.symbol("_counter") + VALUE, 0));
    }

    #[test]
    fn a_library_that_is_not_loaded_is_noticed() {
        breaks(MACOS_12, LIBRARY, |it| {
            let printf = it.symbol("_printf");
            it.0[printf + LIBRARY_NUMBER] = 2;
        });
    }

    #[test]
    fn a_pointer_for_no_symbol_is_noticed() {
        breaks(MACOS_12, INDIRECT, |it| {
            let table = it.get(it.command(macho::LC_DYSYMTAB) + INDIRECT_OFFSET) as usize;
            it.set(table, 10_000);
        });
        // Where its entries start in the table: after the end.
        breaks(MACOS_12, INDIRECT, |it| it.set(it.section("__TEXT", "__stubs") + 68, 7));
    }

    /// Half of the file is one name, and the other half are symbols with it. Only the last one has another, `a`.
    fn with_one_name_for_all(end: &[u8]) -> Sample {
        let mut sample = Sample::new(MACOS_12);
        let (command, segment) = (sample.command(macho::LC_SYMTAB), sample.segment("__LINKEDIT"));
        let (start, count) = (sample.0.len().next_multiple_of(8), 1 << 17);
        let names = start + count * 16;
        sample.0.resize(names, 1);
        sample.0.extend(b"\0a\0");
        sample.0.resize(names + (1 << 21), b'x');
        sample.0.extend(end);
        for entry in 0..count {
            sample.set(start + entry * 16, if entry + 1 == count { 1 } else { 3 });
        }
        for (place, value) in [(8, start), (12, count), (16, names), (20, sample.0.len() - names)] {
            sample.set(command + place, value as u32);
        }
        let file = sample.0.len() - sample.get(segment + 40) as usize;
        sample.set(segment + 48, file as u32);
        sample.set(segment + 32, file.next_multiple_of(0x4000) as u32);
        sample
    }

    #[test]
    fn names_that_overlap_too_much_are_not_read() {
        // Reading all of them, or looking for an end that they do not have, would take the square of the file's size.
        for end in [&b"\0"[..], b""] {
            let sample = with_one_name_for_all(end);
            let symbols = Symbols::read(&Image::read(&sample.0).unwrap()).all;
            assert_eq!(symbols.last().unwrap().name, Symbol::NO_END, "nobody gets there, with {end:?} at the end");
            assert!(sample.broken().contains(&STRINGS));
        }
    }

    #[test]
    fn an_entry_for_a_symbol_and_for_none_is_noticed() {
        breaks(MACOS_12, INDIRECT, |it| {
            let table = it.get(it.command(macho::LC_DYSYMTAB) + 56) as usize;
            it.set(table, it.get(table) | macho::INDIRECT_SYMBOL_ABS.0);
        });
    }

    #[test]
    fn a_section_without_entries_can_say_that_they_are_anywhere() {
        let mut sample = Sample::new(MACOS_12);
        let first = sample.section("__TEXT", "__text") + 68;
        sample.set(first, u32::MAX);
        assert_eq!(sample.broken(), [""; 0]);
    }

    #[test]
    fn symbols_without_groups_are_noticed() {
        // Something that nobody reads, instead of the groups.
        let mut sample = Sample::new(MACOS_12);
        let groups = sample.command(macho::LC_DYSYMTAB);
        sample.set(groups, macho::LC_PREBIND_CKSUM.0);
        assert!(sample.broken().contains(&GROUPS), "{:?}", check(&sample.0));
    }
}
