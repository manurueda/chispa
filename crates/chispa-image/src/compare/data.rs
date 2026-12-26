//! Two things that are not code, byte by byte and pointer by pointer.

use std::iter;

use object::macho;

use super::pairs::{Pair, Pairs, User};
use super::program::Program;
use super::{Comparison, DATA, Difference, TARGETS};
use crate::fixups::Target;

/// The size of a pointer.
const SIZE: u64 = 8;

/// The size of what describes a variable that each thread has: who finds it, a key, and its place in the first
/// values of all of them.
const THREAD_VARIABLE: u64 = 24;

/// Says the first thing that is not the same. What they point to is for the pairs.
pub(super) fn compare(pairs: &mut Pairs, pair: &Pair, notes: &mut Comparison) -> Result<(), Difference> {
    let Pair { first, second, user, .. } = *pair;
    let (one, other) = (pairs.first, pairs.second);
    // A linker can choose that for a constant. For a variable it is the end of whoever changes it.
    if one.image.is_variable(first) != other.image.is_variable(second) {
        let place = one.describe(Target::Own(first));
        notes
            .give_up(DATA, format_args!("{place} can change in only one of the files, if somebody wants to change it"));
    }
    if let (Some(text), another) | (another, Some(text)) = (one.text(first), other.text(second)) {
        let is_same = another.is_some_and(|it| it == text);
        return if is_same { Ok(()) } else { Err(pairs.difference(user, Target::Own(first), Target::Own(second))) };
    }
    let (room, other_room) = (one.room(first), other.room(second));
    let common = room.min(other_room);
    if is_thread_variable(one, first) && is_thread_variable(other, second) {
        return thread_variables(pairs, first, second, common);
    }
    if let Err(difference) = content(pairs, first, second, common) {
        let pieces = piece(one, first, room).zip(piece(other, second, other_room));
        if !pieces.is_some_and(|(one, other)| are_only_rounded(one, other)) {
            return Err(difference);
        }
        let place = one.describe(Target::Own(first));
        notes.explain(DATA, format_args!("after {place} one of the files has more zeros, to round up the next place"));
        return Ok(());
    }
    // What only one of them has at the end is there to round up its place, or belongs to something else.
    let longer = one.image.content(first + common, room - common);
    let rest = longer.filter(|it| !it.is_empty()).or_else(|| other.image.content(second + common, other_room - common));
    if !is_zero(rest) {
        let place = one.describe(Target::Own(first));
        notes.give_up(
            DATA,
            format_args!("nothing says where {place} ends, and after {common} bytes it is not the same"),
        );
    }
    Ok(())
}

/// Compares some bytes, with the pointers that the loader adjusts among them.
pub(super) fn content(pairs: &mut Pairs, first: u64, second: u64, size: u64) -> Result<(), Difference> {
    let (one, other) = (pairs.first, pairs.second);
    let mut pointers = one.fixups.between(first..first + size).iter();
    let mut other_pointers = other.fixups.between(second..second + size).iter();
    let mut done = 0;
    loop {
        let (pointer, other_pointer) = (pointers.next(), other_pointers.next());
        let place = pointer.map_or(size, |it| it.address - first);
        let other_place = other_pointer.map_or(size, |it| it.address - second);
        bytes(pairs, first + done, second + done, place.min(other_place).saturating_sub(done))?;
        if place != other_place {
            let place = one.describe(Target::Own(first + place.min(other_place)));
            let message = format!("{place} has a pointer in one of the files, and not in the other");
            return Err(Difference { rule: TARGETS, message });
        }
        let (Some(pointer), Some(other_pointer)) = (pointer, other_pointer) else { return Ok(()) };
        pairs.add(User::Place(pointer.address), pointer.target, other_pointer.target)?;
        done = place + SIZE;
    }
}

fn bytes(pairs: &Pairs, first: u64, second: u64, size: u64) -> Result<(), Difference> {
    let (one, other) = (pairs.first.image.content(first, size), pairs.second.image.content(second, size));
    let place = match (one, other) {
        (Some(one), Some(other)) => one.iter().zip(other).position(|(one, other)| one != other),
        // Without content in the file, it is all zeros.
        (it, None) | (None, it) => it.unwrap_or_default().iter().position(|it| *it != 0),
    };
    let Some(place) = place else { return Ok(()) };
    let at = |it: Option<&[u8]>| it.map_or(0, |it| it[place]);
    let (one, other, place) = (at(one), at(other), pairs.first.describe(Target::Own(first + place as u64)));
    let message = format!("{place} has {one:02x} in the first file, and {other:02x} in the second");
    Err(Difference { rule: DATA, message })
}

/// Some bytes and where they are, unless there are pointers among them. The same number can be for something else in
/// each file.
fn piece<'p>(program: &Program<'p>, start: u64, size: u64) -> Option<(u64, &'p [u8])> {
    let has_pointers = !program.fixups.between(start..start + size).is_empty();
    program.image.content(start, size).filter(|_| !has_pointers).map(|it| (start, it))
}

/// Whether two pieces are the same but for the zeros that a linker leaves after something, so that what comes next is
/// at a round address. If nothing refers to that, nobody can know that something else starts there. The tables with
/// which code jumps are like that: LLVM puts all those of an object file together, and code only names some of them.
///
/// What comes next is then as round in one file as in the other. So a number that has changed in the middle of
/// something is still a difference: with a zero more before it, it would not be.
fn are_only_rounded((mut first, mut one): (u64, &[u8]), (mut second, mut other): (u64, &[u8])) -> bool {
    loop {
        let same = iter::zip(one, other).take_while(|(one, other)| one == other).count();
        (one, other) = (&one[same..], &other[same..]);
        if one.is_empty() || other.is_empty() {
            return is_zero(Some(one)) && is_zero(Some(other));
        }
        // The next bytes are not the same, so at most one of them is a zero.
        let [zeros, other_zeros] = [one, other].map(|it| it.iter().take_while(|it| **it == 0).count());
        (one, other) = (&one[zeros..], &other[other_zeros..]);
        (first, second) = (first + (same + zeros) as u64, second + (same + other_zeros) as u64);
        let more = zeros.max(other_zeros) as u64;
        // Whoever rounds up to a power of two never leaves as many as that.
        let are_as_round = first.abs_diff(second).is_multiple_of((more + 1).next_power_of_two());
        if same == 0 || more == 0 || !are_as_round {
            return false;
        }
    }
}

fn is_zero(bytes: Option<&[u8]>) -> bool {
    bytes.is_none_or(|it| it.iter().all(|it| *it == 0))
}

fn is_thread_variable(program: &Program, address: u64) -> bool {
    program.image.section_at(address).is_some_and(|it| it.kind() == macho::S_THREAD_LOCAL_VARIABLES)
}

fn thread_variables(pairs: &mut Pairs, first: u64, second: u64, size: u64) -> Result<(), Difference> {
    for place in (0..size / THREAD_VARIABLE).map(|it| it * THREAD_VARIABLE) {
        let (first, second) = (first + place, second + place);
        content(pairs, first, second, THREAD_VARIABLE - SIZE)?;
        let last = |program: &Program, address| program.first_value(address + THREAD_VARIABLE - SIZE);
        if let (Some(one), Some(other)) = (last(pairs.first, first), last(pairs.second, second)) {
            pairs.add(User::Thread(first), Target::Own(one), Target::Own(other))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::tests::{LLD, after, identify, says, with_name};
    use crate::compare::{Comparison, compare};
    use crate::samples::{MACOS_11, MACOS_12, Sample};

    #[test]
    fn another_text_is_a_difference() {
        for program in [MACOS_11, MACOS_12, LLD] {
            let different = after(program, |it| {
                // After `hello %s %d` and its end: `one` is now `onx`.
                let texts = it.section_content("__TEXT", "__cstring");
                it.0[texts + 15] = b'x';
            });
            let message = r#"_names is for "one" in the first file, and "onx" in the second"#;
            assert_eq!(different, [(TARGETS, message.into())]);
        }
    }

    #[test]
    fn another_value_is_a_difference() {
        for program in [MACOS_11, MACOS_12, LLD] {
            let different = after(program, |it| it.flip(it.section_content("__DATA", "__data")));
            assert_eq!(different, [(DATA, "_counter has 03 in the first file, and 02 in the second".into())]);
            // The first value of a variable that each thread has.
            let different = after(program, |it| it.flip(it.section_content("__DATA", "__thread_data")));
            let message = "_per_thread$tlv$init has 05 in the first file, and 04 in the second";
            assert_eq!(different, [(DATA, message.into())]);
        }
    }

    #[test]
    fn another_place_for_the_first_value_is_a_difference() {
        for program in [MACOS_12, LLD] {
            let different = after(program, |it| it.set(it.section_content("__DATA", "__thread_vars") + 16, 4));
            let message =
                "the first value of _per_thread is _per_thread$tlv$init in the first file, and _zeroed in the second";
            assert_eq!(different, [(DATA, message.into())]);
        }
    }

    #[test]
    fn a_pointer_that_only_one_adjusts_is_a_difference() {
        let different = after(MACOS_12, |it| {
            // The chain goes from the first name to the third: 16 bytes instead of 8.
            let names = it.section_content("__DATA_CONST", "__const") + 8;
            it.set(names + 4, 4 << 19);
        });
        let message = "_names+0x8 has a pointer in one of the files, and not in the other";
        assert_eq!(different, [(TARGETS, message.into())]);
    }

    #[test]
    fn a_variable_that_nobody_can_change_is_not_the_same() {
        // In a segment with another name, that is read-only once the loader has adjusted it.
        let mut other = Sample::library();
        for section in other.sections_of("__DATA") {
            other.flip(other.section("__DATA", &section) + 16 + 2);
        }
        let segment = other.segment("__DATA");
        other.flip(segment + 8 + 2);
        other.set(segment + 68, macho::SG_READ_ONLY.0);
        identify(&mut other);
        let comparison = compare(&Sample::library().0, &other.0);
        assert_eq!(comparison.different, []);
        let (rule, message) = says(&comparison.not_compared);
        assert!(rule == DATA && message.contains(" can change in only one of the files"), "{comparison:?}");
    }

    #[test]
    fn what_ends_nobody_knows_where_is_not_the_same() {
        // Only the second file has a name for the last pointer, so it could be another thing.
        let sample = with_name(MACOS_12, "__DATA_CONST", "__const", 0x18);
        let comparison = compare(MACOS_12, &sample.0);
        assert_eq!(comparison.different, []);
        let message = "nothing says where _names ends, and after 16 bytes it is not the same";
        assert_eq!(says(&comparison.not_compared), (DATA, message));
    }

    #[test]
    fn what_rounds_up_the_next_place_is_no_difference() {
        // A text without an end of its own, and two tables that start at round addresses.
        let after = |zeros: usize| [&b"text"[..], &[0; 8][..zeros], &[16, 0, 0, 0, 56, 0, 0, 0]].concat();
        for (first, one, second, other, expected) in [
            (0x1000, after(0), 0x1000, after(0), true),
            (0x1000, after(0), 0x1003, after(1), true),
            (0x1003, after(1), 0x1000, after(0), true),
            (0x1001, after(3), 0x1003, after(1), true),
            // Each one is the only one in its file, and there may be more zeros at the end.
            (0x1000, after(0), 0x1003, [after(1), vec![0; 3]].concat(), true),
            (0x1000, [after(0), after(0)].concat(), 0x1003, [after(1), after(0)].concat(), true),
            (
                0x1000,
                [after(0), b"a".into(), after(3)].concat(),
                0x1003,
                [after(1), b"a".into(), after(3)].concat(),
                true,
            ),
            // Nobody rounds up to these places: they are not as round as the others.
            (0x1000, after(0), 0x1000, after(1), false),
            (0x1000, after(0), 0x1002, after(3), false),
            (0x1000, after(0), 0x1006, after(4), false),
            // Something else is not the same.
            (0x1000, after(0), 0x1003, [&after(1)[..11], &[1, 0]].concat(), false),
            (0x1000, after(0), 0x1003, [after(1), vec![1]].concat(), false),
            // What they start with is their own.
            (0x1000, vec![1, 0, 0, 0], 0x1003, vec![0, 1, 0, 0, 0], false),
        ] {
            let result = are_only_rounded((first, &one), (second, &other));
            assert_eq!(result, expected, "{one:?} at {first:#x} and {other:?} at {second:#x}");
        }
    }

    /// A program with these bytes, some more after the odd address of a text. Nothing says where they end, and the last
    /// one of `_names` is for them.
    fn with_bytes(more: usize, bytes: &[u8]) -> Sample {
        let mut sample = Sample::new(MACOS_12);
        // So this is no section of texts any more.
        let section = sample.section("__TEXT", "__cstring");
        sample.0[section..section + 16].copy_from_slice(b"__const\0\0\0\0\0\0\0\0\0");
        sample.set(section + 64, 0);
        let text = sample.section_content("__TEXT", "__const") + b"hello %s %d\n\0one\0two\0".len();
        sample.0[text..text + 6].fill(0);
        sample.0[text + more..][..bytes.len()].copy_from_slice(bytes);
        let last = sample.section_content("__DATA_CONST", "__const") + 8 + 16;
        sample.set(last, sample.get(last) + more as u32);
        sample
    }

    #[test]
    fn a_program_with_other_zeros_between_two_things_is_the_same() {
        let (odd, mut even) = (with_bytes(0, b"ab\0\x10\0\x38"), with_bytes(1, b"ab\x10\0\x38"));
        let mut another = with_bytes(1, b"ab\x10\0\x39");
        for program in [&mut even, &mut another] {
            identify(program);
        }
        for (one, other) in [(&odd, &even), (&even, &odd)] {
            let Comparison { different, explained, not_compared } = compare(&one.0, &other.0);
            assert_eq!((different, not_compared), (vec![], vec![]));
            let (rule, message) = says(&explained);
            assert!(rule == DATA && message.ends_with("has more zeros, to round up the next place"), "{message}");
        }
        let comparison = compare(&odd.0, &another.0);
        let (rule, message) = says(&comparison.different);
        assert!(rule == TARGETS && message.ends_with("has 00 in the first file, and 10 in the second"), "{message}");
    }
}
