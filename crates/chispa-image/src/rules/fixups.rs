//! The pointers that the loader adjusts when it starts the program, in either of the two formats.

use std::fmt::{self, Display};

use object::macho::{self, IndirectSymbol};

use super::header::needs;
use crate::Rule;
use crate::budget::Budget;
use crate::fixups::{Fixup, Fixups, Import, Target, Waiting, waiting_at, without_mark};
use crate::image::{ENDIAN, Image};
use crate::report::Report;
use crate::request::Request;
use crate::symbols::Symbols;

/// Only one format: the chains of macOS 12, or the lists of before.
///
/// Source:
/// [`Image::validStructureLinkedit`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/Image.cpp#L399).
pub const FORMAT: Rule = "fixups/format";

/// The tables that say where the pointers are can be read to the end, and agree with the segments that they are for.
///
/// Sources:
/// [`ChainedFixups::validLinkedit`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/ChainedFixups.cpp#L193)
/// for chains, and
/// [`setUpPageInLinking`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/dyld/Loader.cpp#L2165)
/// for how many pages they are for. For lists,
/// [`RebaseOpcodes`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/RebaseOpcodes.cpp#L108)
/// and
/// [`BindOpcodes`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/BindOpcodes.cpp#L157).
pub const TABLE: Rule = "fixups/table";

/// Each chain starts in its page and never leaves it, not even with the last bytes of a pointer: the system follows
/// them page by page.
///
/// Sources:
/// [`forEachFixupLocationInChain`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/ChainedFixups.cpp#L364)
/// in the loader, and
/// [`fixupPage64`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/osfmk/vm/vm_dyld_pager.c#L390)
/// in the kernel, which does it when somebody uses the page.
pub const CHAIN: Rule = "fixups/chain";

/// No pointer is adjusted twice, and none shares a byte with another.
///
/// Source: the loader [adds the
/// distance](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/RebaseOpcodes.cpp#L206)
/// to what is there, so the second time it would be wrong.
pub const OVERLAP: Rule = "fixups/overlap";

/// Each pointer is in memory that the loader can write to, that nobody runs, and where there is something.
///
/// Source:
/// [`RebaseOpcodes::valid`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/RebaseOpcodes.cpp#L48),
/// but for the last part: no linker leaves pointers outside of every section.
pub const PLACE: Rule = "fixups/place";

/// A pointer to something of the program itself stays inside of it.
///
/// Source: Apple [asks for
/// it](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/common/MachOFile.cpp#L1042)
/// in the libraries that it keeps together.
pub const TARGET: Rule = "fixups/target";

/// A pointer to something of another library has a name, and names a library that the program loads.
///
/// Source:
/// [`BindOpcodes::valid`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/BindOpcodes.cpp#L103).
pub const IMPORT: Rule = "fixups/import";

/// Each pointer that the code uses for something external is adjusted, and for the symbol that the table of
/// indirect symbols says.
///
/// Source: Apple's
/// [`mach-o/loader.h`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/EXTERNAL_HEADERS/mach-o/loader.h#L482).
pub const SLOT: Rule = "fixups/slot";

/// In the older format, a pointer to a function of another library can wait until the first call. Until then it is
/// for a bit of code that asks the loader for that same symbol, and it moves with the program. The loader takes its
/// notes in a variable of the program.
///
/// Source: LLVM's linker, for [the
/// code](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/Arch/ARM64.cpp#L102)
/// and for [the
/// pointers](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/SyntheticSections.cpp#L1257).
pub const LAZY: Rule = "fixups/lazy";

pub(super) fn check<'a>(image: &Image<'a>, symbols: &Symbols, report: &mut Report) -> Option<Fixups<'a>> {
    let fixups = Fixups::read(image).map_err(|problem| report.extend(problem)).ok()?;
    let libraries = image.libraries().len();
    let is_weak =
        |it: &Fixup| matches!(it.target, Target::Import(it) if it.library == macho::BIND_SPECIAL_DYLIB_WEAK_LOOKUP);
    if fixups.iter().any(is_weak) {
        needs(image, macho::MH_BINDS_TO_WEAK, "it uses something that other libraries can replace", report);
    }
    for Fixup { address, target } in fixups.iter() {
        if image.section_at(*address).is_none() {
            report.broken(PLACE, format_args!("there is a pointer to adjust at {address:#x}, and nothing else there"));
        }
        match target {
            Target::Own(target) => own(image, *address, *target, report),
            Target::Import(it) => import(it, *address, libraries, report),
        }
    }
    for pointer in &fixups.waiting {
        waits(image, &fixups, pointer, report);
    }
    let mut budget = Budget::new(image.bytes.len());
    for section in &image.sections {
        let is_pointers = section.kind() != macho::S_SYMBOL_STUBS;
        for place in (0..section.indirect_count()).filter(|_| is_pointers) {
            let slot = section.address.start + place * 8;
            let entry = symbols.indirect.get(section.first_indirect as usize + place as usize);
            let problem = entry.and_then(|it| slot_problem(symbols, it.get(ENDIAN), fixups.at(slot), &mut budget));
            if let Some(problem) = problem {
                problem.tell(report, SLOT, format_args!("the pointer at {slot:#x}, in {}, ", section.name));
            }
        }
    }
    Some(fixups)
}

fn own(image: &Image, address: u64, target: u64, report: &mut Report) {
    let target = without_mark(target);
    if !image.has(target) {
        report.broken(TARGET, format_args!("the pointer at {address:#x} is for {target:#x}, outside of the program"));
    }
}

fn import(import: &Import, address: u64, libraries: usize, report: &mut Report) {
    // Only for a message: a million pointers can be for the same long name.
    let name = fmt::from_fn(|it| it.write_str(&String::from_utf8_lossy(import.name)));
    let library = import.library.0;
    if import.name.is_empty() {
        report.broken(IMPORT, format_args!("the pointer at {address:#x} is for a symbol without name"));
    } else if library < macho::BIND_SPECIAL_DYLIB_WEAK_LOOKUP.0 || library > libraries as i32 {
        let message =
            format_args!("the pointer at {address:#x} is for {name} of library {library}, and it loads {libraries}");
        report.broken(IMPORT, message);
    }
}

fn waits(image: &Image, fixups: &Fixups, pointer: &Waiting, report: &mut Report) {
    let address = pointer.address;
    let Some(Target::Own(code)) = pointer.first else {
        let message =
            format_args!("the pointer at {address:#x} waits for the first call, and does not move with the program");
        return report.broken(LAZY, message);
    };
    let Some(request) = Request::read(image, code) else {
        let message = format_args!(
            "we do not understand the code at {code:#x}, for the first use of the pointer at {address:#x}"
        );
        return report.not_checked(LAZY, message);
    };
    let loader = fixups.at(request.loader).map(|it| it.target);
    if waiting_at(image, request.record) != Some(address) {
        let message =
            format_args!("the pointer at {address:#x} waits for the first call, and asks for something else then");
        report.broken(LAZY, message);
    } else if !matches!(loader, Some(Target::Import(it)) if it.name == b"dyld_stub_binder") {
        report.broken(
            LAZY,
            format_args!("the pointer at {address:#x} waits for the first call, and does not ask the loader"),
        );
    } else if !image.is_variable(request.notes) {
        let message = format_args!(
            "until the first use of the pointer at {address:#x} the loader takes notes at {:#x}, and cannot",
            request.notes
        );
        report.broken(LAZY, message);
    }
}

/// What is wrong, or can be, with a pointer that the code uses for a symbol.
pub(super) enum SlotProblem {
    Wrong(String),
    /// Only the other library knows.
    Unknown(String),
}

impl SlotProblem {
    /// Adds it to a report, after which pointer it is.
    pub fn tell(&self, report: &mut Report, rule: Rule, place: impl Display) {
        match self {
            Self::Wrong(it) => report.broken(rule, format_args!("{place}{it}")),
            Self::Unknown(it) => report.not_checked(rule, format_args!("{place}{it}")),
        }
    }
}

/// Looks at a pointer that the code uses for a symbol.
///
/// A program can ask another library for one name, and for everything else by its distance from there. `chispa-link`
/// makes them so. The table still says what each pointer is for, and whether it is at that distance is something that
/// only the library can say.
///
/// Reading the names takes from a budget, because many pointers can be for the same one.
pub(super) fn slot_problem(
    symbols: &Symbols,
    entry: IndirectSymbol,
    fixup: Option<&Fixup>,
    budget: &mut Budget,
) -> Option<SlotProblem> {
    if entry.is_abs() {
        return None;
    }
    // Without an index it is for something of its own whose name is gone.
    let symbol = entry.index().and_then(|it| symbols.all.get(it as usize));
    let target = fixup.map(|it| it.target);
    let there = if let Some(Target::Import(it)) = target { it.name.len() } else { 0 };
    if !budget.take(there + symbol.map_or(0, |it| it.name.len())) {
        let message = "is one of so many for such long names that we do not compare them";
        return Some(SlotProblem::Unknown(message.into()));
    }
    let name = || symbol.map_or("something of its own".into(), |it| it.display());
    let problem = match (target, symbol) {
        (None, Some(it)) if it.flags.typ() == macho::N_ABS => return None,
        (None, _) => format!("is for {}, and the loader does not adjust it", name()),
        (Some(Target::Import(it)), Some(symbol)) if (it.name, it.addend) != (symbol.name, 0) => {
            let distance = if it.addend == 0 { String::new() } else { format!("{:+}", it.addend) };
            let there = String::from_utf8_lossy(it.name);
            let message = format!("is for {}, and the loader puts {there}{distance} there", name());
            if it.name != symbol.name && it.addend != 0 {
                return Some(SlotProblem::Unknown(message));
            }
            message
        }
        (Some(Target::Own(target)), Some(symbol)) if target != symbol.value => {
            format!("is for {}, at {:#x}, and the loader puts {target:#x} there", name(), symbol.value)
        }
        _ => return None,
    };
    Some(SlotProblem::Wrong(problem))
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::rules::symbols;
    use crate::samples::{MACOS_11, MACOS_12, Sample, breaks};
    use crate::symbols::Symbol;

    /// Where some fields are in the table of chains.
    const STARTS: usize = 0x20;
    const SEGMENTS: usize = STARTS + 4;
    const CONSTANTS: usize = STARTS + 0x18;
    const PAGE_SIZE: usize = CONSTANTS + 4;
    const POINTER_FORMAT: usize = CONSTANTS + 6;
    const SEGMENT_OFFSET: usize = CONSTANTS + 8;
    const LAST_POINTER: usize = CONSTANTS + 16;
    const PAGE_COUNT: usize = CONSTANTS + 20;
    const PAGE_START: usize = CONSTANTS + 22;
    const VARIABLES: usize = CONSTANTS + 24;
    const IMPORTS: usize = 0x68;

    /// The constants, and the pointers to other libraries that they have at the end.
    const CONTENT: usize = 0x4000;
    const SLOTS: usize = CONTENT + 0x20;

    fn chains(sample: &Sample) -> usize {
        sample.get(sample.command(macho::LC_DYLD_CHAINED_FIXUPS) + 8) as usize
    }

    /// The lists of rebases and of binds.
    fn rebases(sample: &Sample) -> usize {
        sample.get(sample.command(macho::LC_DYLD_INFO_ONLY) + 8) as usize
    }

    fn binds(sample: &Sample) -> usize {
        sample.get(sample.command(macho::LC_DYLD_INFO_ONLY) + 16) as usize
    }

    #[test]
    fn two_formats_at_once_are_noticed() {
        breaks(MACOS_11, FORMAT, |it| it.set(it.command(macho::LC_DATA_IN_CODE), macho::LC_DYLD_CHAINED_FIXUPS.0));
    }

    #[test]
    fn a_damaged_table_of_chains_is_noticed() {
        let damages: [(usize, &[u8]); 12] = [
            // An unknown version, and unknown formats of the imports and of their names.
            (0, &[1]),
            (20, &[9]),
            (24, &[1]),
            // More segments than there are, a size that pages do not have, one that those of the next segment do not
            // have, and an unknown kind of pointer.
            (STARTS, &[4]),
            (PAGE_SIZE, &[0, 0x20]),
            (PAGE_SIZE, &[0, 0x10]),
            (POINTER_FORMAT, &[99]),
            // Another kind than the next segment, and no pointer past the first page, which is for 32 bits.
            (POINTER_FORMAT, &[2]),
            (LAST_POINTER, &[0, 0x40]),
            // It is for another segment, it has more pages than starts, and starts with a list of its own.
            (SEGMENT_OFFSET, &[0, 0x80]),
            (PAGE_COUNT, &[9]),
            (PAGE_START, &[0, 0x80]),
        ];
        for (place, damage) in damages {
            breaks(MACOS_12, TABLE, |it| {
                let place = chains(it) + place;
                it.0[place..place + damage.len()].copy_from_slice(damage);
            });
        }
    }

    #[test]
    fn a_table_of_chains_whose_parts_share_bytes_is_noticed() {
        // The names start with the imports, and each import knows it.
        breaks(MACOS_12, TABLE, |it| {
            let chains = chains(it);
            let [imports, names, count] = [8, 12, 16].map(|place| it.get(chains + place));
            it.set(chains + 12, imports);
            for import in (0..count as usize).map(|place| chains + IMPORTS + place * 4) {
                it.set(import, it.get(import) + ((names - imports) << 9));
            }
        });
        // Where the chains of the last segment start goes on for one page more than there is room for.
        breaks(MACOS_12, TABLE, |it| {
            let last = chains(it) + VARIABLES;
            it.set(last, it.get(last) + 2);
        });
    }

    #[test]
    fn imports_that_nobody_can_read_are_noticed_before_somebody_needs_one() {
        breaks(MACOS_12, TABLE, |it| {
            let chains = chains(it);
            it.set(chains + 16, 0);
            it.set(chains + 20, 9);
        });
    }

    #[test]
    fn chains_for_pages_that_are_not_in_the_file_are_noticed() {
        // The second page of the constants has no pointers. Its place is where the next segment said the same.
        let with_pages = |count: u8| {
            let mut sample = Sample::new(MACOS_12);
            let chains = chains(&sample);
            sample.set(chains + SEGMENTS + 3 * 4, 0);
            sample.set(chains + CONSTANTS, 26);
            sample.0[chains + PAGE_COUNT] = count;
            sample.set(chains + PAGE_START + 2, 0xffff);
            sample.broken()
        };
        assert_eq!(with_pages(1), [""; 0]);
        assert_eq!(with_pages(2), [TABLE]);
    }

    #[test]
    fn a_list_that_goes_on_long_after_its_end_is_noticed() {
        // Without the list of what others can replace there is room for 24 bytes more before the second one.
        let with_ends = |more: u32| {
            let mut sample = Sample::new(MACOS_11);
            let command = sample.command(macho::LC_DYLD_INFO_ONLY);
            let (start, size) = (binds(&sample), sample.get(command + 20) as usize);
            sample.0.copy_within(start..start + size, start + 24);
            sample.0[start..start + 24].fill(0);
            sample.set(command + 16, start as u32 + 24);
            sample.set(command + 28, 0);
            sample.set(command + 12, sample.get(command + 12) + more);
            sample.broken()
        };
        // It ends after 10 of its 16 bytes.
        assert_eq!(with_ends(9), [""; 0]);
        assert_eq!(with_ends(10), [TABLE]);
    }

    #[test]
    fn a_damaged_list_is_noticed() {
        // An unknown instruction, and one that ends the list when there is more after it.
        for damage in [0xf0, 0x00] {
            breaks(MACOS_11, TABLE, |it| {
                let list = rebases(it);
                it.0[list] = damage;
            });
            breaks(MACOS_11, TABLE, |it| {
                let list = binds(it);
                it.0[list] = damage;
            });
        }
        // One that would go on for years: billions of times, going back 8 bytes after each one.
        breaks(MACOS_11, TABLE, |it| {
            let forever = binds(it) + 0x1b;
            let times = [0xc0, 0xff, 0xff, 0xff, 0xff, 0x7f];
            let back = [0xf8, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
            it.0[forever..forever + 16].copy_from_slice(&[&times[..], &back].concat());
            it.0[forever + 16..forever + 0x37].fill(0);
        });
    }

    #[test]
    fn a_chain_that_leaves_its_page_is_noticed() {
        breaks(MACOS_12, CHAIN, |it| {
            let start = chains(it) + PAGE_START;
            it.0[start..start + 2].copy_from_slice(&[0x08, 0x40]);
        });
        // The step to the next one is in the upper bits of each pointer, in units of 4 bytes.
        breaks(MACOS_12, CHAIN, |it| it.set(CONTENT + 4, 0xfff << 19 | 1 << 31));
        // Pages of 4 KB, and a pointer with half of its bytes in the second one.
        breaks(MACOS_12, CHAIN, |it| {
            smaller_pages(it);
            it.set(SLOTS + 0x1c, it.get(SLOTS + 0x1c) | ((0xffc - 0x38) / 4) << 19);
        });
    }

    /// Of 4 KB. The pointers are all in the first one, and there is only one in the table.
    fn smaller_pages(sample: &mut Sample) {
        for segment in [CONSTANTS, VARIABLES] {
            let size = chains(sample) + segment + 4;
            sample.0[size..size + 2].copy_from_slice(&[0, 0x10]);
        }
    }

    #[test]
    fn pointers_on_top_of_each_other_are_noticed() {
        breaks(MACOS_12, OVERLAP, |it| it.set(CONTENT + 4, 1 << 19 | 1 << 31));
        // The second step of the list goes back to where the first one started.
        breaks(MACOS_11, OVERLAP, |it| {
            let list = rebases(it);
            it.0[list + 6..list + 8].copy_from_slice(&[0x22, 0x08]);
        });
    }

    #[test]
    fn a_pointer_that_cannot_be_written_is_noticed() {
        // Those of the constants, said to be in the code.
        breaks(MACOS_12, PLACE, |it| {
            let segments = chains(it) + SEGMENTS;
            it.set(segments + 4, it.get(segments + 8));
            it.set(segments + 8, 0);
            it.set(chains(it) + SEGMENT_OFFSET, 0);
        });
        breaks(MACOS_11, PLACE, |it| {
            let list = rebases(it);
            it.0[list + 1] = 0x21;
        });
        // Past the end of the segment.
        breaks(MACOS_11, PLACE, |it| {
            let list = rebases(it);
            it.0[list + 6..list + 10].copy_from_slice(&[0x23, 0xfe, 0x7f, 0x51]);
        });
    }

    #[test]
    fn a_pointer_to_nowhere_is_noticed() {
        breaks(MACOS_12, TARGET, |it| it.set(CONTENT + 8, 0x20000));
        breaks(MACOS_11, TARGET, |it| it.set(CONTENT + 8, 0x20000));
    }

    #[test]
    fn a_pointer_to_a_library_that_is_not_loaded_is_noticed() {
        breaks(MACOS_12, IMPORT, |it| {
            let import = chains(it) + IMPORTS;
            it.0[import] = 9;
        });
        breaks(MACOS_11, IMPORT, |it| {
            let list = binds(it);
            it.0[list] = 0x19;
        });
        // One with a number that no import has.
        breaks(MACOS_12, IMPORT, |it| it.set(CONTENT, 77));
    }

    #[test]
    fn a_library_that_waits_until_somebody_uses_it_has_no_number() {
        // The loader does not know them any more. Before the SDK of macOS 15.4 a program can go without any other.
        let mut sample = Sample::new(MACOS_12);
        sample.set(sample.command(macho::LC_BUILD_VERSION) + 16, 0x000f_0000);
        sample.set(sample.command(macho::LC_LOAD_DYLIB), macho::LC_LAZY_LOAD_DYLIB.0);
        assert_eq!(sample.broken(), [symbols::LIBRARY]);
        // Nothing looks at the pointers while the symbols are wrong.
        let image = Image::read(&sample.0).unwrap();
        let mut report = Report::default();
        check(&image, &Symbols::read(&image), &mut report);
        assert_eq!(report.broken.iter().map(|it| it.rule).collect::<Vec<_>>(), [IMPORT]);
    }

    #[test]
    fn a_pointer_for_another_symbol_is_noticed() {
        breaks(MACOS_12, SLOT, |it| {
            let (one, other) = (it.get(SLOTS), it.get(SLOTS + 8));
            it.set(SLOTS, other);
            it.set(SLOTS + 8, one);
        });
        // One that the loader leaves as it is: the chain ends before the last.
        breaks(MACOS_12, SLOT, |it| it.set(SLOTS + 0x14, 1 << 31));
        // Each of the two that wait for the first call, in the place of the other. The code asks for the right ones.
        breaks(MACOS_11, SLOT, |it| {
            let list = it.get(it.command(macho::LC_DYLD_INFO_ONLY) + 32) as usize;
            it.0.swap(list + 1, list + 23);
            let (pointers, _) = lazy(it);
            it.0.swap(pointers, pointers + 8);
        });
    }

    /// The import of a pointer is in its lowest 24 bits, and in the next 8 is how far from there it wants to go.
    const DISTANCE: u32 = 8 << 24;

    #[test]
    fn a_pointer_for_what_is_after_its_symbol_is_noticed() {
        breaks(MACOS_12, SLOT, |it| it.set(SLOTS, it.get(SLOTS) | DISTANCE));
    }

    #[test]
    fn a_pointer_for_what_is_after_another_symbol_is_not_checked() {
        let mut sample = Sample::new(MACOS_12);
        let (one, other) = (sample.get(SLOTS), sample.get(SLOTS + 8));
        sample.set(SLOTS, other | DISTANCE);
        assert_eq!(sample.broken(), [""; 0]);
        let not_checked = sample.not_checked();
        assert!(not_checked.contains(&SLOT), "{not_checked:?}");
        // What is wrong with the next one still is.
        sample.set(SLOTS + 8, one);
        assert_eq!(sample.broken(), [SLOT]);
    }

    #[test]
    fn a_table_of_chains_that_ends_in_the_middle_of_a_number_is_noticed() {
        breaks(MACOS_12, TABLE, |it| {
            let (command, chains) = (it.command(macho::LC_DYLD_CHAINED_FIXUPS), chains(it));
            // The one of the last segment with pointers, which now is also the end of the table.
            let last = chains + VARIABLES;
            let size = it.get(last);
            it.set(last, size + 1);
            let end = last as u32 + size - chains as u32;
            it.set(command + 12, end);
            // No imports, which came later, and no pointers in the other segment, which are for them.
            for (place, value) in [(8, end), (12, end), (16, 0)] {
                it.set(chains + place, value);
            }
            it.set(chains + SEGMENTS + 2 * 4, 0);
        });
    }

    #[test]
    fn two_distances_can_add_up_to_too_much() {
        let mut sample = Sample::new(MACOS_12);
        let chains = chains(&sample);
        // One import, with the longest distance there is. And a pointer to it, with one more.
        sample.set(chains + 16, 1);
        sample.set(chains + 20, macho::DYLD_CHAINED_IMPORT_ADDEND64.0);
        sample.0[chains + IMPORTS..chains + IMPORTS + 8].copy_from_slice(&[1, 0, 0, 0, 1, 0, 0, 0]);
        sample.0[chains + IMPORTS + 8..chains + IMPORTS + 16].copy_from_slice(&i64::MAX.to_le_bytes());
        sample.set(CONTENT, 1 << 24);
        assert_eq!(sample.broken(), [IMPORT], "the rest of the pointers have no import now");
    }

    #[test]
    fn a_pointer_between_two_things_is_noticed() {
        // The last one says that there is another, among the zeros that fill the page.
        breaks(MACOS_12, PLACE, |it| it.set(SLOTS + 0x1c, it.get(SLOTS + 0x1c) | 1 << 30));
    }

    /// Where the pointers that wait are, and the code that asks for them. What all of them share takes 24 bytes, and
    /// then each one has two instructions and a number.
    fn lazy(sample: &Sample) -> (usize, usize) {
        (sample.section_content("__DATA", "__la_symbol_ptr"), sample.section_content("__TEXT", "__stub_helper"))
    }

    #[test]
    fn a_pointer_that_asks_for_another_symbol_is_noticed() {
        // The first one asks for what the second one needs, and the other way round.
        breaks(MACOS_11, LAZY, |it| {
            let (pointers, _) = lazy(it);
            it.set(pointers, it.get(pointers + 8));
        });
        // The first number is for the second symbol, for the middle of the first, and for nothing.
        for number in [0x16, 1, 0x7fff_ffff] {
            breaks(MACOS_11, LAZY, |it| {
                let (_, code) = lazy(it);
                it.set(code + 24 + 8, number);
            });
        }
        // What they share goes to something else instead of the loader.
        breaks(MACOS_11, LAZY, |it| {
            let (_, code) = lazy(it);
            it.set(code + 16, it.get(code + 16) - (1 << 10));
        });
        // It loads 64 bits, half of them of something else, or does not leave them where the loader looks.
        for (place, word) in [(24, 0x5800_0050), (8, 0xa9bf_47f1)] {
            let mut sample = Sample::new(MACOS_11);
            let (_, code) = lazy(&sample);
            sample.set(code + place, word);
            assert_eq!((sample.broken(), sample.not_checked()), (vec![], vec![LAZY]));
        }
        // The word of the program where the loader takes notes is now in the code: `adrp x17` for the next page.
        breaks(MACOS_11, LAZY, |it| {
            let (_, code) = lazy(it);
            it.set(code, 0x9000_0011);
        });
        // Only the first one moves with the program.
        breaks(MACOS_11, LAZY, |it| {
            let list = rebases(it);
            it.0[list + 8] = 0x51;
        });
    }

    #[test]
    fn a_pointer_that_asks_in_another_way_is_not_checked() {
        let mut sample = Sample::new(MACOS_11);
        let (_, code) = lazy(&sample);
        sample.set(code + 24, 0xd503_201f);
        assert_eq!((sample.broken(), sample.not_checked()), (vec![], vec![LAZY]));
    }

    #[test]
    fn a_pointer_without_a_name_is_noticed() {
        // The names start with an empty one, and now the first import has it.
        let mut sample = Sample::new(MACOS_12);
        let import = chains(&sample) + IMPORTS;
        sample.set(import, 1);
        assert_eq!(sample.broken()[0], IMPORT);
    }

    #[test]
    fn relocations_are_a_format_that_we_do_not_read() {
        // Those for its own things, and those for others. One takes the place of the only number among the code.
        for count in [76, 68] {
            let mut sample = Sample::new(MACOS_12);
            let (numbers, relocations) = (sample.command(macho::LC_DATA_IN_CODE), sample.command(macho::LC_DYSYMTAB));
            sample.set(relocations + count - 4, sample.get(numbers + 8));
            sample.set(relocations + count, 1);
            sample.set(numbers + 12, 0);
            assert_eq!(sample.broken(), [FORMAT], "there are chains too");
            // Something that nobody has here, instead of the chains.
            let chains = sample.command(macho::LC_DYLD_CHAINED_FIXUPS);
            sample.set(chains, macho::LC_SEGMENT_SPLIT_INFO.0);
            assert_eq!((sample.broken(), sample.not_checked().contains(&FORMAT)), (vec![], true));
        }
    }

    #[test]
    fn chains_can_be_for_smaller_pages() {
        let mut sample = Sample::new(MACOS_12);
        smaller_pages(&mut sample);
        assert_eq!(sample.broken(), [""; 0]);
    }

    #[test]
    fn one_long_name_is_not_compared_for_ever() {
        let (name, copy) = (vec![b'x'; 640], vec![b'x'; 640]);
        let symbol = Symbol { name: &name, flags: macho::N_EXT, section: 0, description: Default::default(), value: 0 };
        let symbols = Symbols { all: vec![symbol], indirect: &[] };
        let import = Import { name: &copy, library: macho::BindDylib(1), addend: 0, is_optional: false };
        let pointer = Fixup { address: 0, target: Target::Import(import) };
        // As if the file had 40 bytes, so that there is enough for two pointers.
        let mut budget = Budget::new(40);
        let mut problem = || slot_problem(&symbols, IndirectSymbol(0), Some(&pointer), &mut budget);
        assert!(problem().is_none() && problem().is_none());
        assert!(matches!(problem(), Some(SlotProblem::Unknown(_))));
    }

    #[test]
    fn a_pointer_past_the_end_of_all_addresses_is_noticed() {
        // The last four bytes there are, counting from the segment of constants.
        breaks(MACOS_11, PLACE, |it| {
            let (list, start) = (rebases(it), it.segment("__DATA_CONST") + 24);
            let start = u64::from(it.get(start)) | u64::from(it.get(start + 4)) << 32;
            let mut distance = u64::MAX - 3 - start;
            it.0[list + 1] = 0x22;
            for place in 2..12 {
                it.0[list + place] = (distance & 0x7f) as u8 | if place == 11 { 0 } else { 0x80 };
                distance >>= 7;
            }
            it.0[list + 12..list + 16].copy_from_slice(&[0x51, 0, 0, 0]);
        });
    }
}
