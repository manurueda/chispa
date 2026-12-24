//! Two things that are not code, byte by byte and pointer by pointer.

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
    if let (Some(text), another) | (another, Some(text)) = (one.text(first), other.text(second)) {
        let is_same = another.is_some_and(|it| it == text);
        return if is_same { Ok(()) } else { Err(pairs.difference(user, Target::Own(first), Target::Own(second))) };
    }
    let (room, other_room) = (one.room(first), other.room(second));
    let common = room.min(other_room);
    if is_thread_variable(one, first) && is_thread_variable(other, second) {
        return thread_variables(pairs, first, second, common);
    }
    content(pairs, first, second, common)?;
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
    use crate::compare::compare;
    use crate::compare::tests::{LLD, after, with_name};
    use crate::samples::{MACOS_11, MACOS_12};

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
    fn what_ends_nobody_knows_where_is_not_the_same() {
        // Only the second file has a name for the last pointer, so it could be another thing.
        let sample = with_name(MACOS_12, "__DATA_CONST", "__const", 0x18);
        let comparison = compare(MACOS_12, &sample.0);
        assert_eq!(comparison.different, []);
        let message = "nothing says where _names ends, and after 16 bytes it is not the same";
        assert_eq!((comparison.not_compared[0].rule, &*comparison.not_compared[0].message), (DATA, message));
    }
}
