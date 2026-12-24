//! What somebody reads whole, and finds by the name of its section: the runtime of Objective-C, or a program that
//! collects something from all of its parts. Nothing refers to what is there.

use std::collections::{BTreeMap, BTreeSet};

use object::macho;

use super::pairs::Pairs;
use super::program::Program;
use super::{Comparison, DATA, data};
use crate::image::{Image, Section};

/// The sections that nobody looks for. What is there matters only to those who refer to it.
const PLAIN: [&str; 13] = [
    "__cfstring",
    "__const",
    "__data",
    "__gcc_except_tab",
    "__literals",
    "__objc_classrefs",
    "__objc_const",
    "__objc_data",
    "__objc_ivar",
    "__objc_protorefs",
    "__objc_superrefs",
    "__unwind_info",
    "__ustring",
];

/// How the names of those that have distances to other things start.
const DISTANCES: [&str; 3] = ["__constg_swiftt", "__objc_methlist", "__swift"];

pub(super) fn compare(pairs: &mut Pairs, notes: &mut Comparison) {
    let (one, other) = (pairs.first, pairs.second);
    let (first, second) = (whole(one), whole(other));
    let facts = |all: &BTreeMap<String, &Section>| {
        let fact = |(name, it): (&String, &&Section)| format!("has {} bytes in {name}", size(it));
        all.iter().map(fact).collect::<BTreeSet<_>>()
    };
    let has_distances = |name: &str| DISTANCES.iter().any(|it| name.contains(it));
    let (mut readable, mut other_readable) = (first.clone(), second.clone());
    readable.retain(|name, _| !has_distances(name));
    other_readable.retain(|name, _| !has_distances(name));
    notes.differ_in(DATA, &facts(&readable), &facts(&other_readable));
    for name in first.keys().chain(second.keys()).filter(|it| has_distances(it)) {
        notes.give_up(DATA, format_args!("{name} has distances to other things, and we do not read them"));
    }
    for (name, section) in &readable {
        let Some(second) = other_readable.get(name).filter(|it| size(it) == size(section)) else { continue };
        if let Err(difference) = data::content(pairs, section.address.start, second.address.start, size(section)) {
            notes.differ(difference);
        }
    }
}

/// The sections that somebody reads whole, by name.
fn whole<'p>(program: &'p Program) -> BTreeMap<String, &'p Section<'p>> {
    let image = &program.image;
    image.sections.iter().filter(|it| is_whole(it)).map(|it| (name(image, it), it)).collect()
}

fn is_whole(section: &Section) -> bool {
    let is_for_debuggers = section.flags.0 & macho::S_ATTR_DEBUG.0 != 0;
    let is_data = matches!(section.kind(), macho::S_REGULAR | macho::S_INTERPOSING) && !section.is_code();
    is_data && !is_for_debuggers && !PLAIN.contains(&&*section.name)
}

fn name(image: &Image, section: &Section) -> String {
    format!("{},{}", image.segments[section.segment].name, section.name)
}

fn size(section: &Section) -> u64 {
    section.address.end - section.address.start
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::TARGETS;
    use crate::compare::tests::after;
    use crate::samples::{MACOS_12, Sample};

    /// Calls the section of `names` something else, that somebody could look for.
    fn with_section(name: &[u8]) -> Sample {
        let mut sample = Sample::new(MACOS_12);
        let section = sample.section("__DATA_CONST", "__const");
        sample.0[section..section + 16].fill(0);
        sample.0[section..section + name.len()].copy_from_slice(name);
        sample
    }

    #[test]
    fn what_is_read_whole_is_compared_whole() {
        let program = with_section(b"__my_plugins").0;
        assert_eq!(after(&program, |it| it.0.push(0)), []);
        let different = after(&program, |it| {
            // Its last three pointers are for three strings. Now the last two are for the same one.
            let last = it.section_content("__DATA_CONST", "__my_plugins") + 3 * 8;
            it.set(last, it.get(last - 8));
        });
        let message = r#"_names+0x10 is for "three" in the first file, and "two" in the second"#;
        assert_eq!(different, [(TARGETS, message.into())]);
    }

    #[test]
    fn a_section_that_only_one_has_is_a_difference() {
        let program = with_section(b"__my_plugins").0;
        let different = after(&program, |it| {
            let section = it.section("__DATA_CONST", "__my_plugins");
            it.0[section + 11] = b'x';
        });
        let only = |which, name, not| {
            (DATA, format!("the {which} file has 32 bytes in __DATA_CONST,{name}, and the {not} does not"))
        };
        assert_eq!(different, [only("first", "__my_plugins", "second"), only("second", "__my_pluginx", "first")]);
    }

    #[test]
    fn distances_that_nobody_reads_are_never_the_same() {
        let program = with_section(b"__swift5_types").0;
        let comparison = crate::compare::compare(&program, &program);
        assert_eq!(comparison.different, []);
        let message = "__DATA_CONST,__swift5_types has distances to other things, and we do not read them";
        assert_eq!((comparison.not_compared[0].rule, &*comparison.not_compared[0].message), (DATA, message));
    }
}
