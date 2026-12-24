//! What has the same name in two programs, and what is only in one of them.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};

use super::flow::Step;
use super::pairs::{Pairs, User};
use super::program::Program;
use super::{Comparison, Difference, FUNCTIONS, NAMES, UNUSED};
use crate::arm64::without_address;
use crate::fixups::Target;

/// Pairs what has the same name in both, if only one thing has it.
pub(super) fn pair(pairs: &mut Pairs, notes: &mut Comparison) {
    for (name, first, second) in in_both(pairs) {
        if let ([one], [other]) = (&first[..], &second[..])
            && let Err(difference) = pairs.add(User::Name(name), Target::Own(*one), Target::Own(*other))
        {
            notes.differ(difference);
        }
    }
}

/// Several things with the same name, as two functions that are private to two files, or without any. What refers to
/// them says which is which. These are the ones that nobody refers to.
pub(super) struct Repeated<'p> {
    name: &'p [u8],
    first: Vec<u64>,
    second: Vec<u64>,
}

/// All of them, once everything else is paired.
pub(super) fn repeated<'p>(pairs: &Pairs<'p, '_>) -> Vec<Repeated<'p>> {
    let [known, other_known] = &pairs.reached;
    let mut all = Vec::new();
    for (name, mut first, mut second) in in_both(pairs) {
        first.retain(|it| !known.contains(it));
        second.retain(|it| !other_known.contains(it));
        if !first.is_empty() && !second.is_empty() {
            all.push(Repeated { name, first, second });
        }
    }
    // Those without any name are like those with the same one.
    let first = pairs.first.unnamed().filter(|it| !known.contains(it)).collect();
    let second = pairs.second.unnamed().filter(|it| !other_known.contains(it)).collect();
    all.push(Repeated { name: b"", first, second });
    // The instructions of a function tell it apart from others, and then it says which variable is which.
    all.sort_by_key(|it| it.first.first().is_none_or(|it| pairs.first.functions.at(*it).is_none()));
    all
}

/// To take one thing for another with the same name proves nothing.
pub(super) fn unsure(name: &[u8], notes: &mut Comparison) {
    let several = match name {
        [] => "functions have no name".into(),
        name => format!("things are called {}", String::from_utf8_lossy(name)),
    };
    notes.give_up(NAMES, format_args!("several {several}, and we do not know which is which"));
}

impl<'p> Repeated<'p> {
    /// Pairs those that look the same, in order.
    pub fn pair(self, pairs: &mut Pairs<'p, '_>, notes: &mut Comparison) {
        let mut by_shape = HashMap::<_, VecDeque<_>>::new();
        // The names before this one can have led to some of them.
        for address in self.second.into_iter().filter(|it| !pairs.reached[1].contains(it)) {
            by_shape.entry(shape(pairs.second, address)).or_default().push_back(address);
        }
        for one in self.first {
            let is_known = pairs.reached[0].contains(&one);
            let same_shape = by_shape.get_mut(&shape(pairs.first, one)).filter(|_| !is_known);
            if let Some(other) = same_shape.and_then(VecDeque::pop_front)
                && pairs.add(User::Guess(self.name), Target::Own(one), Target::Own(other)).is_err()
            {
                unsure(self.name, notes);
            }
        }
    }
}

/// Something that is the same for two functions with the same instructions, wherever they are. For anything else, it
/// says only what kind of thing it is.
fn shape(program: &Program, address: u64) -> u64 {
    let mut shape = DefaultHasher::new();
    match program.functions.at(address) {
        Some(function) => program.with_flow(function, |flow| {
            for it in flow.instructions() {
                let is_address = matches!(it.step, Step::Address(_));
                (is_address, if is_address { 0 } else { without_address(it.word) }).hash(&mut shape);
            }
        }),
        None => program.image.section_at(address).map(|it| &it.name).hash(&mut shape),
    }
    shape.finish()
}

/// Says what is only in one of them, and what changed its name.
pub(super) fn only_in_one(pairs: &Pairs, notes: &mut Comparison) {
    let known = pairs.known();
    for (first, second) in &known {
        let is_named = !pairs.first.names(*first).is_empty() && !pairs.second.names(*second).is_empty();
        if is_named && !pairs.share_a_name(*first, *second) {
            let (one, other) = (pairs.first.describe(Target::Own(*first)), pairs.second.describe(Target::Own(*second)));
            notes.explain(NAMES, format_args!("what is {one} in the first file is {other} in the second"));
        }
    }
    let (known, other_known): (HashSet<_>, HashSet<_>) = known.into_iter().unzip();
    let (is_different, is_incomplete) = (!notes.different.is_empty(), !notes.not_compared.is_empty());
    for (which, program, known) in [("first", pairs.first, known), ("second", pairs.second, other_known)] {
        // What only jumps to something else is that thing.
        let is_jump = |it: u64| program.follow(Target::Own(it)) != Target::Own(it);
        let is_left = |it: &u64| !known.contains(it) && !is_jump(*it);
        let all = program.all_names().keys().copied().chain(program.unnamed());
        let mut left: Vec<_> = all.filter(is_left).collect();
        left.sort_unstable();
        for address in left {
            let message = format!("only the {which} file has {}", program.describe(Target::Own(address)));
            if is_different {
                notes.differ(Difference { rule: FUNCTIONS, message });
            } else if is_incomplete {
                notes.give_up(FUNCTIONS, message + ", and we do not know whether something uses it");
            } else {
                notes.explain(UNUSED, message + ", and nothing uses it");
            }
        }
    }
}

/// The names that both have, and where each one has them.
fn in_both<'p>(pairs: &Pairs<'p, '_>) -> Vec<(&'p [u8], Vec<u64>, Vec<u64>)> {
    let mut second = by_name(pairs.second);
    by_name(pairs.first).into_iter().filter_map(|(name, one)| Some((name, one, second.remove(name)?))).collect()
}

fn by_name<'p>(program: &'p Program) -> BTreeMap<&'p [u8], Vec<u64>> {
    let mut names = BTreeMap::<_, Vec<_>>::new();
    for (address, all) in program.all_names() {
        for name in all {
            names.entry(*name).or_default().push(*address);
        }
    }
    for addresses in names.values_mut() {
        addresses.sort_unstable();
        addresses.dedup();
    }
    names
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::compare::tests::{LLD, call, code, identify, with_name};
    use crate::compare::{TARGETS, compare};
    use crate::samples::{MACOS_12, Sample};

    /// Gives something the name of something else.
    fn rename(sample: &mut Sample, name: &str, other: &str) {
        let (entry, other) = (sample.symbol(name), sample.symbol(other));
        sample.set(entry, sample.get(other));
    }

    /// Takes the names away, as `strip` does: all of them are now for others.
    fn strip(program: &[u8]) -> Vec<u8> {
        let mut sample = Sample::new(program);
        for name in ["_hidden", "_name_of", "_names", "_per_thread$tlv$init"] {
            let entry = sample.symbol(name);
            sample.set(entry, 0);
        }
        sample.0
    }

    #[test]
    fn something_with_another_name_is_the_same_thing() {
        let mut sample = Sample::new(MACOS_12);
        // `_hiddeo` instead of `_hidden`.
        let entry = sample.symbol("_hidden");
        let name = (sample.get(sample.command(macho::LC_SYMTAB) + 16) + sample.get(entry)) as usize;
        sample.0[name + 6] += 1;
        let comparison = compare(MACOS_12, &sample.0);
        assert_eq!((&comparison.different[..], &comparison.not_compared[..]), (&[][..], &[][..]));
        assert_eq!(comparison.explained.len(), 1);
        assert_eq!(comparison.explained[0].rule, NAMES);
        assert_eq!(comparison.explained[0].message, "what is _hidden in the first file is _hiddeo in the second");
    }

    #[test]
    fn without_names_everything_that_is_used_is_compared() {
        for (one, other) in [(MACOS_12, LLD), (LLD, MACOS_12)] {
            let comparison = compare(&strip(one), &strip(other));
            assert_eq!((&comparison.different[..], &comparison.not_compared[..]), (&[][..], &[][..]));
        }
        // `name_of`, which has no name now.
        let stripped = strip(MACOS_12);
        let mut sample = Sample::new(&stripped);
        identify(&mut sample);
        sample.set(0x764, 0xd65f_03c1);
        let different = compare(&stripped, &sample.0).different;
        assert_eq!(different.len(), 1);
        let message = "_hello+0x14 is for the function at 0x100000738, which is not the same thing in both files: \
            the function at 0x100000738+0x2c is d65f03c0 in the first file, and d65f03c1 in the second";
        assert_eq!(different[0].message, message);
    }

    #[test]
    fn two_things_with_the_same_name_are_told_apart() {
        // Two functions of two files can be `static` and have the same name. Here nobody uses one of them: the only
        // call to it is now for `add`.
        let twice = |program: &[u8]| {
            let mut sample = Sample::new(program);
            call(&mut sample, "_odd", 2, "_add");
            let place = code(&sample, "_hidden");
            rename(&mut sample, "_hidden", "_name_of");
            (sample, place)
        };
        let ((one, _), (mut other, place)) = (twice(MACOS_12), twice(LLD));
        let comparison = compare(&one.0, &other.0);
        assert_eq!((&comparison.different[..], &comparison.not_compared[..]), (&[][..], &[][..]));
        assert!(comparison.explained.iter().all(|it| it.rule != UNUSED), "{comparison:?}");
        // The same instructions, for something else: `ldr w8, [x8, COUNTER]` or its short form.
        other.set(place + 4, other.get(place + 4) ^ if other.get(place) == 0xd503_201f { 1 << 5 } else { 1 << 10 });
        let comparison = compare(&one.0, &other.0);
        let message = "several things are called _name_of, and we do not know which is which";
        assert_eq!((comparison.not_compared[0].rule, &*comparison.not_compared[0].message), (NAMES, message));
        // Other instructions: it is another function.
        other.set(place + 8, 0xd503_201f);
        let comparison = compare(&one.0, &other.0);
        assert_eq!((&comparison.different[..], &comparison.not_compared[..]), (&[][..], &[][..]));
        let unused = comparison.explained.iter().find(|it| it.rule == UNUSED).unwrap();
        assert_eq!((&*unused.message, unused.more), ("only the first file has _name_of, and nothing uses it", 1));
    }

    #[test]
    fn what_is_only_in_one_is_a_difference_unless_nobody_uses_it() {
        // A name for the middle of a string.
        let mut sample = with_name(MACOS_12, "__TEXT", "__cstring", 1);
        let comparison = compare(MACOS_12, &sample.0);
        assert_eq!((&comparison.different[..], &comparison.not_compared[..]), (&[][..], &[][..]));
        assert_eq!(comparison.explained.len(), 1);
        let message = "only the second file has GCC_except_table5, and nothing uses it";
        assert_eq!((comparison.explained[0].rule, &comparison.explained[0].message[..]), (UNUSED, message));
        // With another difference, nobody knows what uses it.
        let place = sample.get(sample.symbol("_add") + 8) as usize;
        sample.set(place, 0x4b00_0020);
        identify(&mut sample);
        let different = compare(MACOS_12, &sample.0).different;
        assert_eq!(different.len(), 2);
        assert_eq!(different[1].rule, FUNCTIONS);
        assert_eq!(different[1].message, "only the second file has GCC_except_table5");
    }

    #[test]
    fn a_function_without_a_name_that_nobody_uses_is_mentioned() {
        // The only call to `hidden`, which has no name now, is for `add`.
        let unused = |program: &[u8]| {
            let mut sample = Sample::new(program);
            let place = code(&sample, "_hidden");
            call(&mut sample, "_odd", 2, "_add");
            (Sample::new(&strip(&sample.0)), place)
        };
        let ((mut one, place), (other, _)) = (unused(MACOS_12), unused(LLD));
        let comparison = compare(&one.0, &other.0);
        assert_eq!((&comparison.different[..], &comparison.not_compared[..]), (&[][..], &[][..]));
        assert!(comparison.explained.iter().all(|it| it.rule != UNUSED), "{comparison:?}");
        // The same instructions, for something else.
        one.set(place + 4, one.get(place + 4) ^ 1 << 10);
        let comparison = compare(&one.0, &other.0);
        let message = "several functions have no name, and we do not know which is which";
        assert_eq!((comparison.not_compared[0].rule, &*comparison.not_compared[0].message), (NAMES, message));
        // Other instructions.
        one.set(place + 8, 0xd503_201f);
        let comparison = compare(&one.0, &other.0);
        assert_eq!((&comparison.different[..], &comparison.not_compared[..]), (&[][..], &[][..]));
        let unused = comparison.explained.iter().find(|it| it.rule == UNUSED).unwrap();
        let message = "only the first file has the function at 0x100000720, and nothing uses it";
        assert_eq!((&*unused.message, unused.more), (message, 1));
    }

    #[test]
    fn a_name_for_another_kind_of_thing_is_a_difference() {
        // Each of these two has the name of the other: a function, and a table.
        let mut sample = Sample::new(MACOS_12);
        let (function, table) = (sample.symbol("_hidden"), sample.symbol("_names"));
        let names = (sample.get(function), sample.get(table));
        sample.set(function, names.1);
        sample.set(table, names.0);
        let comparison = compare(MACOS_12, &sample.0);
        let message = "_hidden is _hidden, which is not the same thing in both files";
        assert!(comparison.different.iter().any(|it| (it.rule, &*it.message) == (TARGETS, message)), "{comparison:?}");
    }
}
