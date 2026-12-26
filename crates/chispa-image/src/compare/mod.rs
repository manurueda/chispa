//! Whether two programs do the same, wherever each linker put things.
//!
//! We start with what has the same name in both, or the same job, and follow every reference from there. Two
//! functions are the same if their instructions are, once addresses are taken out, and if each address is for the
//! same thing. Linkers can choose a few other things, which we explain instead of calling them differences.

mod cleanup;
mod code;
mod data;
mod flow;
mod names;
mod outside;
mod pairs;
mod program;
mod sections;

use std::collections::BTreeSet;
use std::fmt::Display;

use serde::Serialize;

use self::pairs::{Pair, Pairs};
use self::program::Program;
use crate::budget::Budget;
use crate::fixups::Target;
use crate::report::add;
use crate::{Finding, Rule};

/// Both have the same functions, by name.
pub const FUNCTIONS: Rule = "compare/functions";

/// Each function has the same instructions in both, once addresses are taken out.
pub const CODE: Rule = "compare/code";

/// Each instruction, and each pointer, is for the same thing in both.
pub const TARGETS: Rule = "compare/targets";

/// Each thing has the same content in both.
pub const DATA: Rule = "compare/data";

/// A panic leaves each function in the same way, and cleans up the same.
pub const UNWIND: Rule = "compare/unwind";

/// Both offer the same names to other libraries, and load the same ones.
pub const LIBRARIES: Rule = "compare/libraries";

/// Both ask the same of the system: its version, the size of the stack, and what the header says.
pub const SYSTEM: Rule = "compare/system";

/// Two programs that are not the same have different identifiers. Debuggers and crash reports would take the symbols
/// of one for those of the other.
pub const IDENTIFIER: Rule = "compare/identifier";

/// Each linker chooses how to put an address in a register: with one instruction if it is near, and `nop` instead
/// of the other. Always explained.
pub const ADDRESSES: Rule = "compare/addresses";

/// Something is only in one of them, and nothing uses it. Always explained.
pub const UNUSED: Rule = "compare/unused";

/// The same thing has another name, as when a linker keeps only one of two functions that are the same. Always
/// explained.
pub const NAMES: Rule = "compare/names";

/// What is not the same in two programs.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Comparison {
    /// What one of them does and the other does not. One for each function, or whatever it is in.
    pub different: Vec<Finding>,
    /// What each linker did in its own way, without any effect.
    pub explained: Vec<Finding>,
    /// What we could not compare, and why. It may be different.
    pub not_compared: Vec<Finding>,
}

/// The conclusion of a [`Comparison`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Conclusion {
    /// Both do the same.
    Equivalent,
    /// There is something that only one of them does.
    Different,
    /// We found nothing different, but could not compare everything.
    NotCompared,
}

impl Comparison {
    /// Different if anything is. Equivalent only if there is nothing that we could not compare.
    pub fn conclusion(&self) -> Conclusion {
        match (self.different.is_empty(), self.not_compared.is_empty()) {
            (false, _) => Conclusion::Different,
            (true, false) => Conclusion::NotCompared,
            (true, true) => Conclusion::Equivalent,
        }
    }

    /// More of these than a thousand say nothing new.
    fn differ(&mut self, Difference { rule, message }: Difference) {
        const MOST: usize = 1000;
        match self.different.get_mut(MOST - 1) {
            Some(last) => last.more += 1,
            None => self.different.push(Finding { rule, message, more: 0 }),
        }
    }

    /// Says what is only in one of the files, from all that there is to say of each one.
    fn differ_in(&mut self, rule: Rule, first: &BTreeSet<String>, second: &BTreeSet<String>) {
        for (one, other, [which, not]) in [(first, second, ["first", "second"]), (second, first, ["second", "first"])] {
            for fact in one.difference(other) {
                let message = format!("the {which} file {fact}, and the {not} does not");
                self.differ(Difference { rule, message });
            }
        }
    }

    fn explain(&mut self, rule: Rule, message: impl Display) {
        add(&mut self.explained, rule, message);
    }

    fn give_up(&mut self, rule: Rule, message: impl Display) {
        add(&mut self.not_compared, rule, message);
    }
}

/// The first thing that is not the same in two others.
#[derive(Debug)]
struct Difference {
    rule: Rule,
    message: String,
}

/// Compares the arm64 parts of two programs or libraries.
pub fn compare(first: &[u8], second: &[u8]) -> Comparison {
    let mut notes = Comparison::default();
    let programs = [("first", Program::read(first)), ("second", Program::read(second))];
    for (which, report) in programs.iter().filter_map(|(which, it)| Some((which, it.as_ref().err()?))) {
        for Finding { rule, message, .. } in report.broken.iter().chain(&report.not_checked) {
            notes.give_up(rule, format_args!("the {which} file: {message}"));
        }
    }
    let [(_, Ok(one)), (_, Ok(other))] = &programs else { return notes };

    let mut budget = Budget::new(first.len() + second.len());
    let mut pairs = Pairs::new(one, other);
    outside::compare(&mut pairs, &mut notes);
    sections::compare(&mut pairs, &mut notes);
    names::pair(&mut pairs, &mut notes);
    follow(&mut pairs, &mut notes, &mut budget);
    for name in names::repeated(&pairs) {
        name.pair(&mut pairs, &mut notes);
        follow(&mut pairs, &mut notes, &mut budget);
    }
    names::only_in_one(&pairs, &mut notes);
    outside::identifiers(&pairs, &mut notes);
    notes
}

/// Compares the pairs that wait, and those that come up on the way.
fn follow(pairs: &mut Pairs, notes: &mut Comparison, budget: &mut Budget) {
    while let Some(pair) = pairs.next() {
        if !budget.take(pairs.first.room(pair.first) as usize) {
            return notes
                .give_up(TARGETS, "they refer to the same things in so many ways that we did not follow them all");
        }
        if let Err(difference) = same_content(pairs, &pair, notes) {
            blame(pairs, &pair, difference, notes);
        }
    }
}

fn same_content(pairs: &mut Pairs, pair: &Pair, notes: &mut Comparison) -> Result<(), Difference> {
    let functions = (pairs.first.functions.at(pair.first), pairs.second.functions.at(pair.second));
    match functions {
        (Some(one), Some(other)) => {
            code::compare(pairs, one, other, notes)?;
            cleanup::compare(pairs, one, other, notes)
        }
        _ => data::compare(pairs, pair, notes),
    }
}

/// Says whose the difference between two things is: of themselves if some name is for both, and if not, of whoever
/// refers to them.
fn blame(pairs: &Pairs, pair: &Pair, difference: Difference, notes: &mut Comparison) {
    if let Some(name) = pair.guess {
        return names::unsure(name, notes);
    }
    if pairs.share_a_name(pair.first, pair.second) {
        return notes.differ(difference);
    }
    let mut blamed = pairs.difference(pair.user, Target::Own(pair.first), Target::Own(pair.second));
    let is_named = !pairs.first.names(pair.first).is_empty() && !pairs.second.names(pair.second).is_empty();
    // The names of two things say it all, and so does the text of a string.
    if !is_named && difference.message != blamed.message {
        blamed.message += &format!(": {}", difference.message);
    }
    notes.differ(blamed);
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::samples::{MACOS_11, MACOS_12, Sample};

    /// The same object file as the other one, linked by LLVM's linker.
    pub const LLD: &[u8] = include_bytes!("../../tests/files/macos-12-lld");

    fn rules(findings: &[Finding]) -> Vec<Rule> {
        findings.iter().map(|it| it.rule).collect()
    }

    /// What the first of them says.
    #[track_caller]
    pub fn says(findings: &[Finding]) -> (Rule, &str) {
        (findings[0].rule, &findings[0].message)
    }

    /// What is different after some damage, when everything can be compared.
    #[track_caller]
    pub fn after(program: &[u8], damage: impl FnOnce(&mut Sample)) -> Vec<(Rule, String)> {
        let mut sample = Sample::new(program);
        damage(&mut sample);
        assert_ne!(sample.0, program, "nothing changed");
        identify(&mut sample);
        let comparison = compare(program, &sample.0);
        assert_eq!(comparison.not_compared, []);
        comparison.different.into_iter().map(|it| (it.rule, it.message)).collect()
    }

    /// Gives a program another identifier, as whoever changes it has to do.
    pub fn identify(sample: &mut Sample) {
        let identifier = sample.command(macho::LC_UUID) + 8;
        sample.flip(identifier);
    }

    /// A program with a name of its own for something of a section, some bytes after its start.
    pub fn with_name(program: &[u8], segment: &str, section: &str, place: usize) -> Sample {
        let mut sample = Sample::new(program);
        let entry = sample.symbol("GCC_except_table5");
        let address = sample.get(sample.section(segment, section) + 32) as usize + place;
        let image = crate::image::Image::read(program).unwrap();
        let is_it = |it: &crate::image::Section| it.name == section && image.segments[it.segment].name == segment;
        sample.0[entry + 5] = image.sections.iter().position(is_it).unwrap() as u8 + 1;
        sample.set(entry + 8, address as u32);
        sample
    }

    /// Changes who one of the instructions of a function calls.
    pub fn call(sample: &mut Sample, function: &str, instruction: usize, other: &str) {
        let place = code(sample, function) + instruction * 4;
        let distance = (code(sample, other) as u32).wrapping_sub(place as u32) / 4;
        sample.set(place, 0x9400_0000 | distance & 0x03ff_ffff);
    }

    /// Where the code of a function is in the file. The first segment starts with it.
    pub fn code(sample: &Sample, function: &str) -> usize {
        sample.get(sample.symbol(function) + 8) as usize
    }

    #[test]
    fn a_program_is_the_same_as_itself() {
        for program in [MACOS_11, MACOS_12, LLD] {
            assert_eq!(compare(program, program), Comparison::default());
        }
    }

    #[test]
    fn two_linkers_make_the_same_program() {
        for (one, other) in [(MACOS_12, LLD), (LLD, MACOS_12)] {
            let comparison = compare(one, other);
            assert_eq!(comparison.conclusion(), Conclusion::Equivalent, "{comparison:?}");
            assert_eq!(rules(&comparison.explained), [ADDRESSES]);
        }
    }

    #[test]
    fn another_instruction_is_a_difference() {
        for program in [MACOS_11, MACOS_12, LLD] {
            // `sub` instead of `add`.
            let different = after(program, |it| it.set(code(it, "_add"), 0x4b00_0020));
            assert_eq!(different, [(CODE, "_add is 0b000020 in the first file, and 4b000020 in the second".into())]);
        }
    }

    #[test]
    fn a_call_to_another_function_is_a_difference() {
        for program in [MACOS_11, MACOS_12, LLD] {
            // The one for `odd`.
            let different = after(program, |it| call(it, "_main", 7, "_add"));
            assert_eq!(
                different,
                [(TARGETS, "_main+0x1c is for _odd in the first file, and _add in the second".into())]
            );
        }
    }

    #[test]
    fn it_does_not_follow_for_ever() {
        let program = Program::read(MACOS_12).unwrap();
        let (mut pairs, mut notes) = (Pairs::new(&program, &program), Comparison::default());
        names::pair(&mut pairs, &mut notes);
        follow(&mut pairs, &mut notes, &mut Budget::new(0));
        assert_eq!((rules(&notes.not_compared), notes.different), (vec![TARGETS], vec![]));
    }

    #[test]
    fn differences_that_say_nothing_new_are_only_counted() {
        let mut notes = Comparison::default();
        for place in 0..1010 {
            notes.differ(Difference { rule: CODE, message: place.to_string() });
        }
        assert_eq!(
            (notes.different.len(), &*notes.different[999].message, notes.different[999].more),
            (1000, "999", 10)
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_the_same() {
        for (one, other, which) in [(MACOS_12, &b"nothing"[..], "second"), (b"nothing", MACOS_12, "first")] {
            let comparison = compare(one, other);
            assert_eq!(comparison.conclusion(), Conclusion::NotCompared);
            assert!(comparison.not_compared[0].message.starts_with(&format!("the {which} file: ")));
        }
    }

    #[test]
    fn what_was_not_compared_is_never_equivalent() {
        let mut comparison = Comparison::default();
        comparison.explain(ADDRESSES, "it is near");
        assert_eq!(comparison.conclusion(), Conclusion::Equivalent);
        comparison.give_up(DATA, "nobody knows this format");
        assert_eq!(comparison.conclusion(), Conclusion::NotCompared);
        comparison.differ(Difference { rule: CODE, message: "it is another one".into() });
        assert_eq!(comparison.conclusion(), Conclusion::Different);
    }
}
