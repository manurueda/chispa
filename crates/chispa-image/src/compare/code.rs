//! Two functions, instruction by instruction.

use std::fmt;
use std::ops::Range;

use super::flow::{Flow, Instruction, NOP, Step, Value};
use super::pairs::{Pairs, User};
use super::program::Program;
use super::{ADDRESSES, CODE, Comparison, Difference, TARGETS};
use crate::arm64::{Operation, decode, without_address};
use crate::fixups::Target;
use crate::registers::uses;

/// How many registers a function gets things in, or leaves its result in.
const PASSED: u8 = 9;

/// Says the first thing that is not the same. What they refer to is for the pairs.
pub(super) fn compare(
    pairs: &mut Pairs,
    first: &Range<u64>,
    second: &Range<u64>,
    notes: &mut Comparison,
) -> Result<(), Difference> {
    let (one, other) = (pairs.first, pairs.second);
    let place = |program: &Program, it: &Range<u64>| it.start..it.start + program.code(it).len() as u64;
    let places = (place(one, first), place(other, second));
    one.with_flow(first, |first| {
        other.with_flow(second, |second| Function { pairs, notes, places, has_halves: false }.compare(first, second))
    })
}

struct Function<'c, 'p, 'a> {
    pairs: &'c mut Pairs<'p, 'a>,
    notes: &'c mut Comparison,
    /// Where the code of each one is.
    places: (Range<u64>, Range<u64>),
    /// Whether there is half of an address in some register, and we do not know which instruction has the other half.
    has_halves: bool,
}

impl<'a> Function<'_, '_, 'a> {
    fn compare(&mut self, first: &Flow, second: &Flow) -> Result<(), Difference> {
        let (one, other) = (self.pairs.first, self.pairs.second);
        for (which, program, half) in [("first", one, first.unfinished()), ("second", other, second.unfinished())] {
            let Some(address) = half else { continue };
            let place = program.describe(Target::Own(address));
            let message = "there is half of an address, and we do not know what for";
            self.notes.give_up(TARGETS, format_args!("at {place} in the {which} file {message}"));
            self.has_halves = true;
        }
        let mut rest = (first.instructions(), second.instructions());
        loop {
            match (rest.0.next(), rest.1.next()) {
                (Some(one), Some(other)) => self.instructions(&one, &other)?,
                (None, None) => return Ok(()),
                (Some(it), None) => return Err(longer(one, it.address, ["first", "second"])),
                (None, Some(it)) => return Err(longer(other, it.address, ["second", "first"])),
            }
        }
    }

    fn instructions(&mut self, one: &Instruction, other: &Instruction) -> Result<(), Difference> {
        let is_same_kind = without_address(one.word) == without_address(other.word);
        match (one.step, other.step) {
            (Step::Address(_), Step::Address(_)) => {
                let kind = |it: &Instruction| std::mem::discriminant(&decode(it.word, 0));
                if kind(one) != kind(other) {
                    // There are thousands of these, and only one is written down.
                    let place = fmt::from_fn(|it| it.write_str(&self.pairs.first.describe(Target::Own(one.address))));
                    let message = format_args!("at {place} each linker chose its own instructions to get an address");
                    self.notes.explain(ADDRESSES, message);
                }
                Ok(())
            }
            (Step::Access(first), Step::Access(second)) if is_same_kind => {
                self.add(one, Target::Own(first), Target::Own(second))?;
                self.registers(one, other, stored(one.word) | stored(other.word))
            }
            (Step::Jump(first), Step::Jump(second)) if is_same_kind => {
                self.registers(one, other, uses(one.word).read)?;
                self.jump(one, other, first, second)
            }
            (Step::Copy, Step::Copy) if one.word == other.word => Ok(()),
            (Step::Other, Step::Other) if one.word == other.word => {
                self.registers(one, other, uses(one.word).read)?;
                let is_way_out = one.word & 0xfe00_0000 == 0xd600_0000;
                if is_way_out { self.passed(one, other) } else { Ok(()) }
            }
            _ if self.has_halves && may_have_half(one.word) && may_have_half(other.word) => Ok(()),
            _ => Err(self.another_word(one, other)),
        }
    }

    fn another_word(&self, one: &Instruction, other: &Instruction) -> Difference {
        let place = self.pairs.first.describe(Target::Own(one.address));
        let (one, other) = (one.word, other.word);
        let message = format!("{place} is {one:08x} in the first file, and {other:08x} in the second");
        Difference { rule: CODE, message }
    }

    fn jump(&mut self, one: &Instruction, other: &Instruction, first: u64, second: u64) -> Result<(), Difference> {
        // Inside of the function it is the same place if it is as far. What was cut from its end is not inside.
        let is_inside = self.places.0.contains(&first) && self.places.1.contains(&second);
        if is_inside && first.wrapping_sub(one.address) == second.wrapping_sub(other.address) {
            return Ok(());
        }
        let is_nowhere = |program: &Program, to| program.image.section_at(to).is_none();
        if is_nowhere(self.pairs.first, first) && is_nowhere(self.pairs.second, second) {
            // It is a number that nobody told us about.
            return if one.word == other.word { Ok(()) } else { Err(self.another_word(one, other)) };
        }
        let is_optional = matches!(decode(one.word, 0), Operation::MayJump { .. });
        if !is_optional {
            self.passed(one, other)?;
        }
        self.add(one, Target::Own(first), Target::Own(second))
    }

    /// Some registers that an instruction reads: with an address in one program, they need the same in the other.
    fn registers(&mut self, one: &Instruction, other: &Instruction, read: u32) -> Result<(), Difference> {
        for register in (0..31).filter(|it| read >> it & 1 != 0) {
            match self.ends(register, one, other) {
                (End::Nothing, End::Nothing) => {}
                (End::Half, End::Half) => {
                    let place = self.pairs.first.describe(Target::Own(one.address));
                    let message = format_args!("at {place} there is half of an address, and we do not know what for");
                    self.notes.give_up(TARGETS, message);
                }
                (End::Whole(first), End::Whole(second)) => self.add(one, first, second)?,
                _ => return Err(self.only_in_one(register, one)),
            }
        }
        Ok(())
    }

    /// The registers that somebody else will read, after a call or at the end. We do not know which ones, so an
    /// address that is only in one program counts if nobody has used it yet.
    fn passed(&mut self, one: &Instruction, other: &Instruction) -> Result<(), Difference> {
        let is_new = |it: &Instruction, register| {
            matches!(it.registers.get(register), Value::Address { is_used: false, .. } | Value::Import(_))
        };
        for register in 0..PASSED {
            match self.ends(register, one, other) {
                (End::Whole(first), End::Whole(second)) => self.add(one, first, second)?,
                _ if is_new(one, register) || is_new(other, register) => return Err(self.only_in_one(register, one)),
                _ => {}
            }
        }
        Ok(())
    }

    fn only_in_one(&self, register: u8, place: &Instruction) -> Difference {
        let place = self.pairs.first.describe(Target::Own(place.address));
        let message =
            format!("at {place} register {register} has an address in one of the files, and not in the other");
        Difference { rule: TARGETS, message }
    }

    /// What a register has in each program.
    fn ends(&self, register: u8, one: &Instruction, other: &Instruction) -> (End<'a>, End<'a>) {
        let end = |program: &Program<'a>, value| match value {
            Value::Own => End::Nothing,
            Value::Page { .. } => End::Half,
            Value::Address { address, .. } => End::Whole(Target::Own(address)),
            // It comes from there, so there is one.
            Value::Import(pointer) => program.fixups.at(pointer).map_or(End::Nothing, |it| End::Whole(it.target)),
        };
        (end(self.pairs.first, one.registers.get(register)), end(self.pairs.second, other.registers.get(register)))
    }

    /// An instruction refers to something in each program.
    fn add(&mut self, user: &Instruction, first: Target<'a>, second: Target<'a>) -> Result<(), Difference> {
        self.pairs.add(User::Place(user.address), first, second)
    }
}

/// A function goes on in one of the files, where the other one has ended.
fn longer(program: &Program, end: u64, [which, not]: [&str; 2]) -> Difference {
    let start = program.functions.at(end).map_or(end, |it| it.start);
    let function = program.describe(Target::Own(start));
    let message = format!("{function} goes on at +{:#x} in the {which} file, and not in the {not}", end - start);
    Difference { rule: CODE, message }
}

/// What a register has, in one of the programs.
enum End<'a> {
    Nothing,
    Half,
    Whole(Target<'a>),
}

/// Whether an instruction can have half of an address, or replace one that has it.
fn may_have_half(word: u32) -> bool {
    let is_part = |it| matches!(it, Operation::Add { .. } | Operation::Load { .. } | Operation::Access { .. });
    let is_whole = |it| matches!(it, Operation::Page { .. } | Operation::Address { .. } | Operation::LoadNear { .. });
    let operation = decode(word, 0);
    word == NOP || is_part(operation) || is_whole(operation)
}

/// What a store reads, besides the register that says where.
fn stored(word: u32) -> u32 {
    uses(word).read & !(1 << (word >> 5 & 31))
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::compare::compare;
    use crate::compare::tests::{after, code};
    use crate::samples::{MACOS_11, MACOS_12, Sample};

    #[test]
    fn another_address_in_a_register_is_a_difference() {
        for program in [MACOS_11, MACOS_12] {
            // `add x0, x0, TEXT`, for the call to `printf`: one byte more.
            let different = after(program, |it| {
                let add = code(it, "_hello") + 0x34;
                it.set(add, it.get(add) + (1 << 10));
            });
            let message = r#"_hello+0x38 is for "hello %s %d\n" in the first file, and "ello %s %d\n" in the second"#;
            assert_eq!(different, [(TARGETS, message.into())]);
            // `add x8, x8, ZEROED`, for a load: four bytes more.
            let different = after(program, |it| {
                let add = code(it, "_hello") + 0x1c;
                it.set(add, it.get(add) + (4 << 10));
            });
            let message = "_hello+0x20 is for _zeroed in the first file, and _zeroed+0x4 in the second";
            assert_eq!(different, [(TARGETS, message.into())]);
        }
    }

    #[test]
    fn a_function_that_goes_on_is_a_difference() {
        // `add` without its `ret`.
        let different = after(MACOS_12, |it| it.set(code(it, "_add") + 4, NOP));
        let message = "_add goes on at +0x4 in the first file, and not in the second";
        assert_eq!(different, [(CODE, message.into())]);
    }

    #[test]
    fn half_of_an_address_is_never_the_same() {
        // `add x0, x0, TEXT` is not there, so nobody knows what the page before it is for.
        let mut sample = Sample::new(MACOS_12);
        sample.set(code(&sample, "_hello") + 0x34, NOP);
        let comparison = compare(MACOS_12, &sample.0);
        let message = "at _hello+0x30 in the second file there is half of an address, and we do not know what for";
        assert_eq!((comparison.not_compared[0].rule, &*comparison.not_compared[0].message), (TARGETS, message));
        let message = "at _hello+0x38 register 0 has an address in one of the files, and not in the other";
        assert_eq!((comparison.different[0].rule, &*comparison.different[0].message), (TARGETS, message));
    }
    /// A program where the list of functions does not say that `far_add` starts, as LLVM's linker does with its own
    /// jumps. It comes after `odd`, and only jumps to `add`.
    fn without_far_add() -> Sample {
        let mut sample = Sample::new(MACOS_12);
        let list = sample.get(sample.command(macho::LC_FUNCTION_STARTS) + 8) as usize;
        // The distances from the start to `odd`, in two bytes, and from each one to the next.
        assert_eq!(sample.0[list..list + 4], [0xd8, 0x0d, 0x18, 0x0c]);
        sample.0[list + 2] = 0x18 + 0x0c;
        let end = list + sample.0[list..].iter().position(|it| *it == 0).unwrap();
        sample.0.copy_within(list + 4..end + 1, list + 3);
        sample
    }

    #[test]
    fn a_jump_after_a_function_is_not_part_of_it() {
        let sample = without_far_add();
        for (one, other) in [(MACOS_12, &sample.0[..]), (&sample.0, MACOS_12), (&sample.0, &sample.0)] {
            assert_eq!(compare(one, other), Comparison::default());
        }
        // But whoever goes there goes somewhere else if the jump does: `add x16, x16, ADD` is now for `name_of`.
        let mut other = sample.clone();
        let add = code(&other, "_far_add") + 4;
        other.set(add, other.get(add) + (8 << 10));
        let message = "_far_add is _add in the first file, and _name_of in the second";
        assert_eq!(compare(&sample.0, &other.0).different[0].message, message);
        // If the function goes on into the jump, it is part of it: `odd` without its `ret`.
        let count = |sample: &Sample| {
            let program = Program::read(&sample.0).unwrap();
            let function = program.functions.at(program.image.base() + code(sample, "_odd") as u64);
            program.code(function.unwrap()).len() / 4
        };
        assert_eq!(count(&sample), 6);
        let mut sample = sample;
        sample.set(code(&sample, "_odd") + 5 * 4, NOP);
        assert_eq!(count(&sample), 6 + 3);
    }

    #[test]
    fn a_number_among_the_code_is_only_a_number() {
        // As an instruction, the first number of `table` is a call to nowhere, and this other one too.
        let number = |it: &Sample| code(it, "_table") + 3 * 4;
        let mut unlisted = Sample::new(MACOS_12);
        let list = unlisted.command(macho::LC_DATA_IN_CODE);
        unlisted.set(list + 12, 0);
        for program in [MACOS_12, &unlisted.0] {
            let different = after(program, |it| it.flip(number(it)));
            let message = "_table+0xc is 95555555 in the first file, and 95555554 in the second";
            assert_eq!(different, [(CODE, message.into())]);
        }
        // This one would be half of an address.
        let mut half = Sample::new(MACOS_12);
        half.set(number(&half), 0x9000_0010);
        assert_eq!(compare(&half.0, &half.0), Comparison::default());
    }

    #[test]
    fn a_number_that_is_no_address_is_a_difference() {
        // `odd` gives back 48 bytes of the stack instead of 64.
        let different = after(MACOS_12, |it| it.set(code(it, "_odd") + 4 * 4, 0x9100_c3ff));
        let message = "_odd+0x10 is 910103ff in the first file, and 9100c3ff in the second";
        assert_eq!(different, [(CODE, message.into())]);
        // Unless it is the other half of an address, and we lost the first.
        for word in [NOP, 0x9000_0010, 0x9100_c3ff, 0xf940_1441, 0xb940_2841] {
            assert!(may_have_half(word), "{word:08x}");
        }
        assert!(!may_have_half(0xd65f_03c0));
    }

    #[test]
    fn what_only_jumps_is_what_it_jumps_to() {
        // `far_add` is three instructions for what is far away. Now it is the only one that Apple's linker needs.
        let different = after(MACOS_12, |it| {
            let (from, to) = (code(it, "_far_add"), code(it, "_add"));
            it.set(from, 0x1400_0000 | ((to - from) as u32 / 4));
        });
        assert_eq!(different, []);
    }
}
