//! The table that says how to leave each function when there is a panic or an exception.

use crate::Rule;
use crate::arm64::{is_call, words};
use crate::fixups::Fixups;
use crate::functions::Functions;
use crate::image::Image;
use crate::report::Report;
use crate::unwind::{Dwarf, Entry, Unwind, difference};

/// The table and its pages can be read.
///
/// Source:
/// [`CompactUnwind::valid`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/CompactUnwind.cpp#L45).
pub const TABLE: Rule = "unwind/table";

/// Its entries go by address: the unwinder looks for the middle one, again and again.
///
/// Source:
/// [`getInfoFromCompactEncodingSection`](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/libunwind/src/UnwindCursor.hpp#L1877).
pub const ORDER: Rule = "unwind/order";

/// Every function is between the first entry and the end of the page that is for its address.
///
/// Source: [the same
/// search](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/libunwind/src/UnwindCursor.hpp#L1998),
/// which gives up outside of them, and looks in no other page. One entry can be for several functions in a row.
pub const COMPLETE: Rule = "unwind/complete";

/// Each entry starts where a function does, unless it says that it does not.
///
/// Source:
/// [`UNWIND_IS_NOT_FUNCTION_START`](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/libunwind/include/mach-o/compact_unwind_encoding.h#L45).
pub const FUNCTION: Rule = "unwind/function";

/// What the table says that a function saves is what its code saves, or a piece of code that it shares with others:
/// with an entry that belongs to another one, the unwinder would put the wrong things in the registers.
///
/// Source: LLVM's compiler, which [writes
/// both](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/llvm/lib/Target/AArch64/MCTargetDesc/AArch64AsmBackend.cpp#L553).
pub const FRAME: Rule = "unwind/frame";

/// A function that has something to clean up has a list of what.
///
/// Source: [the
/// unwinder](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/libunwind/src/UnwindCursor.hpp#L2101),
/// which looks for it by the start of the function.
pub const CLEANUP: Rule = "unwind/cleanup";

/// And something that knows how to read it: a pointer that the loader adjusts.
///
/// Source: [the
/// unwinder](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/libunwind/src/UnwindCursor.hpp#L2132).
pub const PERSONALITY: Rule = "unwind/personality";

/// When the table says that the details of a function are in DWARF, they are, and for all of its calls.
///
/// Source:
/// [`getInfoFromDwarfSection`](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/libunwind/src/UnwindCursor.hpp#L1818).
/// It looks where the table says, and if they are for another function, in the whole section. It needs those that [are
/// for the
/// place](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/libunwind/src/DwarfParser.hpp#L289)
/// where a call left the function.
pub const DWARF: Rule = "unwind/dwarf";

pub(super) fn check(image: &Image, functions: &Functions, fixups: &Fixups, report: &mut Report) -> Option<Unwind> {
    let unwind = Unwind::read(image).map_err(|problem| report.extend(problem)).ok()?;
    for function in functions.iter() {
        let start = function.start;
        // Outside of the table the unwinder finds nothing, which is also what an entry of zeros says.
        let says_nothing = || unwind.entries.last().is_some_and(|it| it.start == start && it.encoding.0 == 0);
        let Some(entry) = unwind.at(start) else {
            if says_nothing() {
                continue;
            }
            report.broken(COMPLETE, format_args!("the function at {start:#x} is outside of the unwind table"));
            continue;
        };
        let code = |from: u64| {
            let end = functions.at(from).map_or(from, |it| it.end);
            image.content_of(&(from..end)).unwrap_or_default()
        };
        if let Some(problem) = difference(entry.encoding, start, code) {
            report.broken(FRAME, format_args!("the unwind table says that the function at {start:#x} {problem}"));
        }
    }
    let dwarf = Dwarf::new(image);
    // Of several for the same place the unwinder finds the last one. The others are for nobody.
    for Entry { start, encoding, cleanup, .. } in unwind.entries.iter().filter(|it| it.start < it.end) {
        if encoding.is_start() && !functions.starts_at(*start) {
            report.broken(FUNCTION, format_args!("the unwind table has an entry at {start:#x}, inside a function"));
        }
        let is_there = cleanup.is_some_and(|it| image.section_at(it).is_some());
        if encoding.has_cleanup() && !is_there {
            report.broken(CLEANUP, format_args!("the function at {start:#x} has to clean up, and nothing says what"));
        }
        let personality = encoding.personality();
        if personality > 0 && !unwind.personalities.get(personality - 1).is_some_and(|it| fixups.at(*it).is_some()) {
            let message = format_args!("the function at {start:#x} has to clean up, and nothing says who knows how");
            report.broken(PERSONALITY, message);
        }
        if let Some(problem) = encoding.details().and_then(|it| problem(image, functions, fixups, &dwarf, *start, it)) {
            report.broken(DWARF, format_args!("the details of the function at {start:#x} are wrong: {problem}"));
        }
    }
    Some(unwind)
}

/// What is wrong with the details of a function.
fn problem(
    image: &Image,
    functions: &Functions,
    fixups: &Fixups,
    dwarf: &Dwarf,
    function: u64,
    place: usize,
) -> Option<String> {
    let details = match dwarf.details(function, place) {
        Ok(details) => details?,
        Err(problem) => return Some(problem),
    };
    let size = functions.at(function).filter(|it| it.start == function).map_or(details.length, |it| it.end - it.start);
    let code = image.content(function, size).unwrap_or_default();
    if details.length > size || code.get(details.length as usize..).is_some_and(|it| words(it).any(is_call)) {
        return Some(format!("they are for {} bytes, and it has {size}", details.length));
    }
    if details.cleanup.is_some_and(|it| image.section_at(it).is_none()) {
        Some("the list of what to clean up is outside of the program".into())
    } else if details.personality.is_some_and(|it| fixups.at(it).is_none()) {
        Some("nothing says who knows how to clean up".into())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{MACOS_11, MACOS_12, Sample, breaks};

    /// Where some things are in the table, which is the same in both samples but for the addresses.
    const COMMON_COUNT: usize = 8;
    const PAGES: usize = 0x18;
    const PERSONALITY_OF_1: usize = 0x24;
    const FIRST_PAGE: usize = 0x28;
    const END: usize = 0x34;
    const CLEANUP_OF_GUARDED: usize = 0x4c;
    const PAGE: usize = 0x54;
    const ENTRY_COUNT: usize = PAGE + 6;
    const ENTRIES: usize = PAGE + 12;
    const ENCODINGS: usize = ENTRIES + 7 * 4;
    const ENCODING_OF_ODD: usize = ENCODINGS;
    const ENCODING_OF_GUARDED: usize = ENCODINGS + 8;

    /// Where the content of a section is.
    fn content(sample: &Sample, name: &str) -> usize {
        sample.section_content("__TEXT", name)
    }

    /// Changes four bytes of the table, for both samples.
    #[track_caller]
    fn breaks_both(rule: Rule, place: usize, damage: impl Fn(u32) -> u32) {
        for sample in [MACOS_11, MACOS_12] {
            breaks(sample, rule, |it| {
                let place = content(it, "__unwind_info") + place;
                it.set(place, damage(it.get(place)));
            });
        }
    }

    #[test]
    fn a_damaged_table_is_noticed() {
        // Its version, how many encodings it has, and how many pages.
        breaks_both(TABLE, 0, |it| it + 1);
        breaks_both(TABLE, COMMON_COUNT, |_| u32::MAX);
        breaks_both(TABLE, PAGES, |_| u32::MAX);
        breaks_both(TABLE, PAGES, |_| 0);
        // The place of a page, its kind, its entries, and an encoding that nobody has.
        breaks_both(TABLE, FIRST_PAGE + 4, |_| 0x1000);
        breaks_both(TABLE, PAGE, |_| 9);
        breaks_both(TABLE, ENTRY_COUNT, |it| it | 0xffff);
        breaks_both(TABLE, ENTRIES + 4, |it| it | 0xff << 24);
        // The list of what to clean up, longer than the table.
        breaks_both(TABLE, END + 8, |_| 0x1000);
        // And one that is the whole table, on top of the page.
        for sample in [MACOS_11, MACOS_12] {
            breaks(sample, TABLE, |it| {
                let (table, header) = (content(it, "__unwind_info"), it.section("__TEXT", "__unwind_info"));
                it.set(table + FIRST_PAGE + 8, 0);
                it.set(table + END + 8, it.get(header + 40));
            });
        }
    }

    #[test]
    fn entries_out_of_order_are_noticed() {
        for sample in [MACOS_11, MACOS_12] {
            breaks(sample, ORDER, |it| {
                let one = content(it, "__unwind_info") + ENTRIES + 4;
                let (first, second) = (it.get(one), it.get(one + 4));
                it.set(one, second);
                it.set(one + 4, first);
            });
        }
        // The page starts after its first function, or ends before the last one.
        breaks_both(ORDER, END, |it| it - 0x100);
        // There is another page after it, for nothing, that ends before it starts.
        for sample in [MACOS_11, MACOS_12] {
            breaks(sample, ORDER, |it| {
                let end = it.get(content(it, "__unwind_info") + END);
                add_page_without_entries(it, end + 4);
            });
        }
    }

    /// Ends the page earlier or later, and says that there is another one from there to where the table ended.
    fn add_page_without_entries(sample: &mut Sample, start: u32) {
        let table = content(sample, "__unwind_info");
        let [end, cleanups] = [END, END + 8].map(|it| sample.get(table + it));
        // The header has a 2 there and then a small number, which is what such a page looks like. After the index
        // there is room for one more.
        for (place, value) in [(PAGES, 3), (END, start), (END + 4, 8), (END + 12, end), (END + 20, cleanups)] {
            sample.set(table + place, value);
        }
    }

    #[test]
    fn a_function_without_entry_is_noticed() {
        // The table ends before `main`: without its entry, and with the end where it starts.
        for sample in [MACOS_11, MACOS_12] {
            breaks(sample, COMPLETE, |it| {
                let table = content(it, "__unwind_info");
                let main = it.symbol("_main") + 8;
                it.set(table + END, it.get(main));
                it.set(table + PAGE + 4, it.get(table + PAGE + 4) - (1 << 16));
            });
        }
    }

    #[test]
    fn a_function_after_the_end_of_a_page_is_noticed() {
        // The page before ends where `main` starts, and in its own page there is nothing. `main` has the entry of the
        // function before it, if somebody looks for it in both pages.
        for sample in [MACOS_11, MACOS_12] {
            breaks(sample, COMPLETE, |it| {
                let (table, main) = (content(it, "__unwind_info"), it.get(it.symbol("_main") + 8));
                add_page_without_entries(it, main);
                it.set(table + PAGE + 4, it.get(table + PAGE + 4) - (1 << 16));
            });
        }
    }

    #[test]
    fn the_last_function_can_have_nothing_to_say() {
        // LLVM's linker ends the table where that function starts. The unwinder finds nothing there, and nothing is
        // what the entry says too.
        for program in [MACOS_11, MACOS_12] {
            let mut sample = Sample::new(program);
            let table = content(&sample, "__unwind_info");
            sample.set(table + END, sample.get(sample.symbol("_main") + 8));
            assert_eq!(sample.broken(), [COMPLETE]);
            let main = table + ENTRIES + 6 * 4;
            sample.set(main, sample.get(main) & 0x00ff_ffff);
            assert_eq!(sample.broken(), [""; 0], "{:?}", crate::samples::check(&sample.0));
        }
    }

    #[test]
    fn an_entry_inside_a_function_is_noticed() {
        breaks_both(FUNCTION, ENTRIES + 3 * 4, |it| it + 4);
    }

    #[test]
    fn an_entry_for_another_function_is_noticed() {
        // `hello` has a frame, and gets the entry of one without it.
        breaks_both(FRAME, ENTRIES + 4 * 4, |it| it & 0x00ff_ffff | 3 << 24);
        // `guarded` saves two pairs of registers. This says one, and then three.
        for pairs in [1, 7] {
            breaks(MACOS_12, FRAME, |it| {
                let encoding = content(it, "__unwind_info") + ENCODING_OF_GUARDED;
                it.set(encoding, it.get(encoding) & !0xff | pairs);
            });
        }
    }

    #[test]
    fn a_function_without_its_list_to_clean_up_is_noticed() {
        // It is for another function, and it is outside of the program.
        breaks(MACOS_12, CLEANUP, |it| {
            let entry = content(it, "__unwind_info") + CLEANUP_OF_GUARDED;
            it.set(entry, it.get(entry) - 4);
        });
        breaks_both(CLEANUP, CLEANUP_OF_GUARDED + 4, |_| 0x10_0000);
    }

    #[test]
    fn a_wrong_personality_is_noticed() {
        // It is not a pointer that the loader adjusts, and there is none with that number.
        breaks_both(PERSONALITY, PERSONALITY_OF_1, |it| it - 2);
        breaks(MACOS_12, PERSONALITY, |it| {
            let encoding = content(it, "__unwind_info") + ENCODING_OF_GUARDED;
            it.set(encoding, it.get(encoding) | 2 << 28);
        });
    }

    #[test]
    fn details_in_dwarf_that_are_not_there_are_noticed() {
        breaks_both(DWARF, ENCODING_OF_ODD, |it| it + 4);
        // For another function.
        for sample in [MACOS_11, MACOS_12] {
            breaks(sample, DWARF, |it| {
                let start = content(it, "__eh_frame") + 0x14 + 8;
                it.set(start, it.get(start) + 4);
            });
        }
        // `guarded` has all of it in DWARF: the list to clean up too.
        breaks(MACOS_11, DWARF, |it| {
            let list = content(it, "__eh_frame") + 0x54 + 25;
            it.set(list, 0x100_0000);
        });
    }

    #[test]
    fn details_can_be_in_another_place() {
        // Apple's linker writes the wrong one now and then, and the unwinder finds them all the same.
        let mut sample = Sample::new(MACOS_11);
        let encoding = content(&sample, "__unwind_info") + ENCODING_OF_ODD;
        sample.set(encoding, 0x0300_0054);
        assert_eq!(sample.broken(), [""; 0], "{:?}", crate::samples::check(&sample.0));
    }

    #[test]
    fn without_a_table_it_says_so() {
        let mut sample = Sample::new(MACOS_12);
        let name = sample.section("__TEXT", "__unwind_info");
        sample.flip(name + 2);
        assert_eq!(sample.broken(), [""; 0]);
        assert_eq!(sample.not_checked(), [TABLE]);
    }

    #[test]
    fn details_for_another_length_are_noticed() {
        // `odd` has 24 bytes, and calls somebody in the third instruction.
        for sample in [MACOS_11, MACOS_12] {
            for length in [8, 28] {
                breaks(sample, DWARF, |it| it.set(content(it, "__eh_frame") + 0x14 + 16, length));
            }
        }
    }

    #[test]
    fn a_function_with_two_names_can_have_its_entry_twice() {
        // Apple's linker does that. Here it is the one of `far_add`, which says the same as the one of `table`.
        for program in [MACOS_11, MACOS_12] {
            let mut sample = Sample::new(program);
            let second = content(&sample, "__unwind_info") + ENTRIES + 4;
            sample.set(second + 4, sample.get(second));
            assert_eq!(sample.broken(), [""; 0], "{:?}", crate::samples::check(&sample.0));
            // Nobody finds the first one. Here it has the encoding of `guarded`, with something to clean up.
            sample.set(second, sample.get(second) & 0x00ff_ffff | 4 << 24);
            assert_eq!(sample.broken(), [""; 0], "{:?}", crate::samples::check(&sample.0));
        }
    }

    #[test]
    fn a_function_can_have_help_to_save_its_registers() {
        const NOP: u32 = 0xd503_201f;
        // To make a program smaller, compilers share pieces of code. `guarded` saves two pairs of registers and where
        // to go back, and then its frame is ready. Now it calls `table` instead of saving the first pair.
        let mut sample = Sample::new(MACOS_12);
        let [helper, guarded] = ["_table", "_guarded"].map(|it| sample.get(sample.symbol(it) + 8) as usize);
        let [one, other, back, ready] = [0, 4, 8, 12].map(|it| sample.get(guarded + it));
        let call = |from: usize| 0x9400_0000 | ((helper as i32 - from as i32) >> 2) as u32 & 0x03ff_ffff;
        sample.set(guarded, call(guarded));
        assert_eq!(sample.broken(), [FRAME]);
        sample.set(helper, one);
        assert_eq!(sample.broken(), [""; 0]);
        // Or it saves where to go back first, and calls it for the rest.
        for (place, word) in [(0, back), (4, call(guarded + 4)), (8, NOP)] {
            sample.set(guarded + place, word);
        }
        assert_eq!(sample.broken(), [FRAME]);
        sample.set(helper + 4, other);
        assert_eq!(sample.broken(), [""; 0]);
        // Once its frame is ready, whatever it calls saves registers only for itself.
        for (place, word) in [(4, ready), (12, call(guarded + 12))] {
            sample.set(guarded + place, word);
        }
        assert_eq!(sample.broken(), [FRAME]);
    }
}
