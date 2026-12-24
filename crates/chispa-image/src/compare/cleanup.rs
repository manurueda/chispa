//! How a panic leaves two functions.

use std::ops::Range;

use gimli::{EndianSlice, LittleEndian, Reader};

use super::pairs::{Pairs, User};
use super::program::Program;
use super::{Comparison, Difference, UNWIND};
use crate::arm64::{is_call, words};
use crate::fixups::Target;
use crate::unwind::Kept;

/// How to leave a function.
pub(super) struct Leaving {
    pub registers: Registers,
    /// Where the pointer to whoever knows how to clean up is.
    pub personality: Option<u64>,
    /// The list of what to clean up.
    pub list: Option<u64>,
}

/// Where a function keeps the registers that it has to give back.
#[derive(PartialEq, Eq)]
pub(super) enum Registers {
    /// Nothing says it, as usual in code written by hand.
    Unknown,
    /// In Apple's format.
    Compact(u32),
    /// In the format of debuggers.
    Dwarf(Kept),
}

/// Says the first thing that is not the same.
pub(super) fn compare(
    pairs: &mut Pairs,
    first: &Range<u64>,
    second: &Range<u64>,
    notes: &mut Comparison,
) -> Result<(), Difference> {
    let (first, second) = (first.start, second.start);
    let program = pairs.first;
    let wrong = |problem: &str| {
        let place = program.describe(Target::Own(first));
        Difference { rule: UNWIND, message: format!("a panic does not leave {place} in the same way: {problem}") }
    };
    let one = program.leaving(first).map_err(|it| wrong(&it))?;
    let other = pairs.second.leaving(second).map_err(|it| wrong(&it))?;
    match (&one.registers, &other.registers) {
        (one, other) if one == other => {}
        (Registers::Unknown, _) | (_, Registers::Unknown) if calls_nobody(pairs.first, first) => {
            let place = pairs.first.describe(Target::Own(first));
            let message = "says how a panic leaves it in one of the files only, but it calls nobody that can have one";
            notes.explain(UNWIND, format_args!("{place} {message}"));
        }
        (Registers::Compact(_), Registers::Dwarf(_)) | (Registers::Dwarf(_), Registers::Compact(_)) => {
            let place = pairs.first.describe(Target::Own(first));
            let message = "says how a panic leaves it in another format in each file, and we do not translate them";
            notes.give_up(UNWIND, format_args!("{place} {message}"));
        }
        _ => return Err(wrong("the registers are not in the same places")),
    }
    match (one.personality, other.personality) {
        (None, None) => {}
        (Some(one), Some(other)) => match (program.fixups.at(one), pairs.second.fixups.at(other)) {
            (Some(one), Some(other)) => pairs.add(User::Panic(first), one.target, other.target)?,
            _ => return Err(wrong("nobody adjusts the pointer to who knows how to clean up")),
        },
        _ => return Err(wrong("somebody knows how to clean up in one of the files, and not in the other")),
    }
    match (one.list, other.list) {
        (None, None) => Ok(()),
        (Some(one), Some(other)) => {
            for (one, other) in
                list(pairs, one, other).ok_or_else(|| wrong("what there is to clean up is not the same"))?
            {
                pairs.add(User::Panic(first), one, other)?;
            }
            Ok(())
        }
        _ => Err(wrong("there is something to clean up in one of the files, and not in the other")),
    }
}

fn calls_nobody(program: &Program, function: u64) -> bool {
    let code = program.functions.at(function).map(|it| program.code(it)).unwrap_or_default();
    !words(code).any(is_call)
}

/// Compares two lists of what to clean up. They have distances inside of the function, and at the end, maybe, the
/// types that it catches: how far the pointer to each one is. These are still to compare. `None` if the rest is not
/// the same.
fn list<'a>(pairs: &Pairs<'_, 'a>, first: u64, second: u64) -> Option<Vec<(Target<'a>, Target<'a>)>> {
    let (one, other) = (pairs.first.list(first), pairs.second.list(second));
    let end = types(one).filter(|it| types(other) == Some(*it)).unwrap_or(0);
    let mut caught = Vec::new();
    let mut start = end;
    while let Some(place) = start.checked_sub(4) {
        let pointer = |program: &Program<'a>, list: &[u8], address: u64| {
            let distance = i32::from_le_bytes(list.get(place..start)?.try_into().ok()?);
            Some(program.fixups.at((address + place as u64).wrapping_add_signed(distance.into()))?.target)
        };
        match (pointer(pairs.first, one, first), pointer(pairs.second, other, second)) {
            (Some(one), Some(other)) => caught.push((one, other)),
            // Zero is for any type.
            _ if one[place..start] == [0; 4] && other[place..start] == [0; 4] => {}
            _ => break,
        }
        start = place;
    }
    // One of them can have some more at the end, to round up its size.
    let rest = (&one[end..], &other[end..]);
    let common = rest.0.len().min(rest.1.len());
    let is_same_rest = rest.0[..common] == rest.1[..common];
    let is_round = rest.0[common..].iter().chain(&rest.1[common..]).all(|it| *it == 0);
    (one[..start] == other[..start] && is_same_rest && is_round).then_some(caught)
}

/// Where the types that a function catches end, in its list. They go backwards from there.
///
/// Source: LLVM's [`scan_eh_tab`](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/libcxxabi/src/cxa_personality.cpp).
fn types(list: &[u8]) -> Option<usize> {
    const NONE: u8 = 0xff;
    let mut rest = EndianSlice::new(list, LittleEndian);
    let has_types = rest.read_u8().ok()? == NONE && rest.read_u8().ok()? != NONE;
    let size = usize::try_from(rest.read_uleb128().ok().filter(|_| has_types)?).ok()?;
    (list.len() - rest.len()).checked_add(size).filter(|it| *it <= list.len())
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::compare::compare;
    use crate::compare::tests::after;
    use crate::samples::{MACOS_11, MACOS_12, Sample};

    /// Where the pointer to the first of those that know how to clean up is in the table, and how to leave
    /// `guarded`.
    const PERSONALITY: usize = 0x24;
    const GUARDED: usize = 0x84;

    /// What is different with something else in the table.
    fn with(place: usize, value: u32) -> Vec<(crate::Rule, String)> {
        after(MACOS_12, |it| it.set(it.section_content("__TEXT", "__unwind_info") + place, value))
    }

    fn not_the_same(function: &str, problem: &str) -> [(crate::Rule, String); 1] {
        [(UNWIND, format!("a panic does not leave {function} in the same way: {problem}"))]
    }

    #[test]
    fn registers_in_other_places_are_a_difference() {
        let problem = "the registers are not in the same places";
        assert_eq!(with(GUARDED, 0x5400_0001), not_the_same("_guarded", problem));
        // The details of `odd` are in the format of debuggers: where register 30 is, in multiples of 8.
        for program in [MACOS_11, MACOS_12] {
            let different = after(program, |it| {
                let details = it.section_content("__TEXT", "__eh_frame");
                let place = it.0[details..].windows(2).position(|it| it == [0x80 | 30, 6]).unwrap();
                it.0[details + place + 1] = 5;
            });
            assert_eq!(different, not_the_same("_odd", problem));
        }
    }

    #[test]
    fn another_way_to_clean_up_is_a_difference() {
        let problem = "somebody knows how to clean up in one of the files, and not in the other";
        assert_eq!(with(GUARDED, 0x0400_0003), not_the_same("_guarded", problem));
        let problem = "there is something to clean up in one of the files, and not in the other";
        assert_eq!(with(GUARDED, 0x1400_0003), not_the_same("_guarded", problem));
        let different = after(MACOS_12, |it| {
            // Where the code that cleans up is.
            it.flip(it.section_content("__TEXT", "__gcc_except_tab") + 6);
        });
        assert_eq!(different, not_the_same("_guarded", "what there is to clean up is not the same"));
        // The pointer before that one.
        let library = "/usr/lib/libSystem.B.dylib";
        let (one, other) = (format!("___gcc_personality_v0 of {library}"), format!("__Unwind_Resume of {library}"));
        let message = format!("a panic in _guarded uses {one} in the first file, and {other} in the second");
        assert_eq!(with(PERSONALITY, 0x4020), [(UNWIND, message)]);
    }

    #[test]
    fn two_formats_are_not_compared() {
        // For the same version of the system, or that would be a difference too.
        let mut older = Sample::new(MACOS_11);
        older.set(older.command(macho::LC_BUILD_VERSION) + 12, 12 << 16);
        let comparison = compare(&older.0, MACOS_12);
        assert_eq!(comparison.different, []);
        let message =
            "_guarded says how a panic leaves it in another format in each file, and we do not translate them";
        assert_eq!((comparison.not_compared[0].rule, &*comparison.not_compared[0].message), (UNWIND, message));
        assert_eq!(comparison.not_compared.len(), 1);
    }

    #[test]
    fn only_a_function_that_calls_nobody_can_say_nothing() {
        // `replaceable` has the entry of `hello`, and then the one that says nothing. Then `hello` has it.
        let entries = |place: usize| 0x54 + 12 + place * 4;
        let table = Sample::new(MACOS_12).section_content("__TEXT", "__unwind_info");
        let without = |place| {
            let mut sample = Sample::new(MACOS_12);
            let entry = table + entries(place);
            sample.set(entry, sample.get(entry) & 0x00ff_ffff);
            compare(MACOS_12, &sample.0)
        };
        let comparison = without(3);
        assert_eq!((&comparison.different[..], &comparison.not_compared[..]), (&[][..], &[][..]));
        let message = "says how a panic leaves it in one of the files only, but it calls nobody that can have one";
        assert_eq!(comparison.explained[0].rule, UNWIND);
        assert!(comparison.explained[0].message.ends_with(message), "{comparison:?}");
        let message = "a panic does not leave _hello in the same way: the registers are not in the same places";
        assert_eq!(without(4).different[0].message, message);
    }

    #[test]
    fn details_for_another_length_are_a_difference() {
        for program in [MACOS_11, MACOS_12] {
            // How many bytes of code the details of `odd` are for.
            let different = after(program, |it| it.set(it.section_content("__TEXT", "__eh_frame") + 0x14 + 16, 20));
            assert_eq!(different, not_the_same("_odd", "the registers are not in the same places"));
            // Which register says where to go back.
            let different = after(program, |it| {
                let register = it.section_content("__TEXT", "__eh_frame") + 0x0e;
                assert_eq!(it.0[register], 30);
                it.0[register] = 29;
            });
            assert_eq!(different, not_the_same("_odd", "the registers are not in the same places"));
        }
    }

    #[test]
    fn what_a_function_catches_is_the_same_wherever_the_pointer_to_it_is() {
        // A list that ends with one type: how far the pointer to it is.
        let catching = |pointer: u64| {
            let mut sample = Sample::new(MACOS_12);
            let list = sample.section_content("__TEXT", "__gcc_except_tab");
            sample.0[list..list + 8].copy_from_slice(&[0xff, 0x9b, 9, 1, 3, 0, 0, 0]);
            sample.set(list + 8, pointer as u32 - (list as u32 + 8));
            sample.0
        };
        let program = Program::read(MACOS_12).unwrap();
        let pointers = |name: &[u8]| -> Vec<u64> {
            let is_it = |it: &Target| matches!(it, Target::Import(it) if it.name == name);
            program.fixups.iter().filter(|it| is_it(&it.target)).map(|it| it.address).collect()
        };
        let [one, other] = pointers(b"_printf")[..] else { panic!("there are two pointers for `printf`") };
        assert_eq!(compare(&catching(one), &catching(other)).different, []);
        let different = after(&catching(one), |it| it.0 = catching(pointers(b"__Unwind_Resume")[0]));
        let library = "/usr/lib/libSystem.B.dylib";
        let message = format!(
            "a panic in _guarded uses _printf of {library} in the first file, and __Unwind_Resume of {library} in the second"
        );
        assert_eq!(different, [(UNWIND, message)]);
        // One of them catches anything, which is a pointer of zeros.
        let anything = after(&catching(one), |it| {
            let list = it.section_content("__TEXT", "__gcc_except_tab");
            it.set(list + 8, 0);
        });
        assert_eq!(anything, not_the_same("_guarded", "what there is to clean up is not the same"));
    }

    #[test]
    fn the_types_that_a_function_catches_end_where_its_list_says() {
        // Nothing about where the code that cleans up starts, one format for the types, and how far their end is.
        assert_eq!(types(&[0xff, 0x9b, 4, 1, 2, 3, 4, 5]), Some(7));
        assert_eq!(types(&[0xff, 0x9b, 5, 1, 2, 3, 4, 5]), Some(8));
        // Past the end of the list, without types, and too short to know.
        assert_eq!(types(&[0xff, 0x9b, 6, 1, 2, 3, 4, 5]), None);
        assert_eq!(types(&[0xff, 0xff, 4, 1, 2, 3, 4, 5]), None);
        assert_eq!(types(&[0xff]), None);
    }
}
