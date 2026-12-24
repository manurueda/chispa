//! Which thing of the second program takes the place of each one of the first.

use std::collections::{HashMap, HashSet};

use object::macho;

use super::program::Program;
use super::{DATA, Difference, TARGETS, UNWIND};
use crate::fixups::{Import, Target};
use crate::image::Image;

/// Who refers to two things, in the same place of each program.
#[derive(Debug, Clone, Copy)]
pub(super) enum User<'p> {
    /// An instruction or a pointer, by its address in the first program.
    Place(u64),
    /// Whoever looks for this name.
    Name(&'p [u8]),
    /// Nobody that we know. Both have this name, but other things have it too.
    Guess(&'p [u8]),
    /// The system, to start the program.
    System,
    /// The loader, before the program starts or when it ends.
    Loader,
    /// A panic that goes through a function.
    Panic(u64),
    /// A variable that each thread has. This is its first value.
    Thread(u64),
}

/// Two things that should be the same.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pair<'p> {
    pub first: u64,
    pub second: u64,
    /// The first one that we found.
    pub user: User<'p>,
    /// The name that led here, if several things have it and we only guessed which is which.
    pub guess: Option<&'p [u8]>,
}

/// Those that we know so far.
pub(super) struct Pairs<'p, 'a> {
    pub first: &'p Program<'a>,
    pub second: &'p Program<'a>,
    known: HashSet<(u64, u64)>,
    /// Those of each program that are in some pair.
    pub reached: [HashSet<u64>; 2],
    /// Those that have not been compared yet.
    waiting: Vec<Pair<'p>>,
    /// The guess that led to the one that is being compared. What it refers to is no more certain.
    guess: Option<&'p [u8]>,
    /// What can change has to be the same each time, in both ways. Constants do not: linkers share them.
    variables: [HashMap<u64, u64>; 2],
}

impl<'p, 'a> Pairs<'p, 'a> {
    pub fn new(first: &'p Program<'a>, second: &'p Program<'a>) -> Self {
        Self {
            first,
            second,
            known: HashSet::new(),
            reached: Default::default(),
            waiting: Vec::new(),
            guess: None,
            variables: Default::default(),
        }
    }

    /// The next one to compare.
    pub fn next(&mut self) -> Option<Pair<'p>> {
        let next = self.waiting.pop();
        self.guess = next.and_then(|it| it.guess);
        next
    }

    /// All of them, by address.
    pub fn known(&self) -> Vec<(u64, u64)> {
        let mut known: Vec<_> = self.known.iter().copied().collect();
        known.sort_unstable();
        known
    }

    /// Somebody refers to these two. They wait to be compared, unless it is already clear that they are not the
    /// same thing.
    pub fn add(&mut self, user: User<'p>, first: Target<'a>, second: Target<'a>) -> Result<(), Difference> {
        let (first, second) = (self.first.follow(first), self.second.follow(second));
        let is_right = match (first, second) {
            (Target::Import(one), Target::Import(other)) => self.is_same(&one, &other),
            (Target::Own(one), Target::Own(other)) => self.add_own(user, one, other),
            _ => false,
        };
        if is_right { Ok(()) } else { Err(self.difference(user, first, second)) }
    }

    /// Somebody needs two things to be the same, and they are not.
    pub fn difference(&self, user: User, first: Target, second: Target) -> Difference {
        let (one, other) = (self.first.describe(first), self.second.describe(second));
        let both = if one == other {
            format!("{one}, which is not the same thing in both files")
        } else {
            format!("{one} in the first file, and {other} in the second")
        };
        let place = |address| self.first.describe(Target::Own(address));
        let (rule, message) = match user {
            User::Place(address) => (TARGETS, format!("{} is for {both}", place(address))),
            User::Name(name) | User::Guess(name) => (TARGETS, format!("{} is {both}", String::from_utf8_lossy(name))),
            User::System => (TARGETS, format!("the program starts at {both}")),
            User::Loader => (TARGETS, format!("the loader runs {both}")),
            User::Panic(address) => (UNWIND, format!("a panic in {} uses {both}", place(address))),
            User::Thread(address) => (DATA, format!("the first value of {} is {both}", place(address))),
        };
        Difference { rule, message }
    }

    /// Whether some name is for both.
    pub fn share_a_name(&self, first: u64, second: u64) -> bool {
        let (one, other) = (self.first.names(first), self.second.names(second));
        let (few, many) = if one.len() < other.len() { (one, other) } else { (other, one) };
        few.iter().any(|it| many.binary_search(it).is_ok())
    }

    fn is_same(&self, one: &Import, other: &Import) -> bool {
        // The number of a library is its place in the list of each program.
        let is_same_library = match (self.first.library(one), self.second.library(other)) {
            (None, None) => one.library == other.library,
            (one, other) => one == other,
        };
        is_same_library && (one.name, one.addend, one.is_optional) == (other.name, other.addend, other.is_optional)
    }

    fn add_own(&mut self, user: User<'p>, first: u64, second: u64) -> bool {
        // The highest byte can be a mark.
        let (marks, first, second) = ((first >> 56, second >> 56), first << 8 >> 8, second << 8 >> 8);
        if marks.0 != marks.1 {
            return false;
        }
        let functions = (self.first.functions.at(first), self.second.functions.at(second));
        let (first, second) = match functions {
            // Somewhere inside of a function is right if it is so in the other too.
            (Some(one), Some(other)) if first - one.start != second - other.start => return false,
            (Some(one), Some(other)) => (one.start, other.start),
            (None, None) if self.first.image.section_at(first).and(self.second.image.section_at(second)).is_none() => {
                self.known.insert((first, second));
                return self.is_same_mark(first, second);
            }
            (None, None) => (first, second),
            _ => return false,
        };
        if self.is_variable(first) && !self.is_same_variable(first, second) {
            return false;
        }
        if self.known.insert((first, second)) {
            self.reached[0].insert(first);
            self.reached[1].insert(second);
            let guess = if let User::Guess(name) = user { Some(name) } else { self.guess };
            self.waiting.push(Pair { first, second, user, guess });
        }
        true
    }

    /// Whether two addresses where nothing starts are for the same: the header, or the end of a section.
    fn is_same_mark(&self, first: u64, second: u64) -> bool {
        let ends = |image: &Image, address| -> Vec<String> {
            let names = image
                .sections
                .iter()
                .filter(|it| it.address.end == address)
                .map(|it| format!("{},{}", it.owner, it.name));
            names.chain((address == image.base()).then(String::new)).collect()
        };
        let others = ends(&self.second.image, second);
        ends(&self.first.image, first).iter().any(|it| others.contains(it))
    }

    fn is_variable(&self, address: u64) -> bool {
        let segment = self.first.image.section_at(address).map(|it| &self.first.image.segments[it.segment]);
        segment
            .is_some_and(|it| it.protection.contains(macho::VM_PROT_WRITE) && !it.flags.contains(macho::SG_READ_ONLY))
    }

    fn is_same_variable(&mut self, first: u64, second: u64) -> bool {
        let [one, other] = &mut self.variables;
        *one.entry(first).or_insert(second) == second && *other.entry(second).or_insert(first) == first
    }
}

#[cfg(test)]
mod tests {
    use crate::compare::tests::{LLD, after, code};
    use crate::compare::{TARGETS, compare};
    use crate::samples::{MACOS_12, Sample};

    /// A program where the last of `names` is for another address.
    fn with_pointer(program: &[u8], address: u32) -> Sample {
        let mut sample = Sample::new(program);
        let last = code(&sample, "_names") + 2 * 8;
        sample.set(last, address);
        sample
    }

    /// Where the variables without a first value end. Nothing comes after them.
    fn end(program: &[u8]) -> u32 {
        let sample = Sample::new(program);
        let section = sample.section("__DATA", "__common");
        sample.get(section + 32) + sample.get(section + 40)
    }

    #[test]
    fn where_there_is_nothing_is_never_the_same_place() {
        // Two places among the zeros after the code, and what is not one of them.
        let is_for = |one: u32, other: u32| {
            let different = after(&with_pointer(MACOS_12, one).0, |it| *it = with_pointer(MACOS_12, other));
            let message = format!(
                "_names+0x10 is for {:#x} in the first file, and {:#x} in the second",
                1u64 << 32 | u64::from(one),
                1u64 << 32 | u64::from(other)
            );
            assert_eq!(different, [(TARGETS, message)]);
        };
        is_for(0x2000, 0x3000);
        is_for(0, 0x3000);
        is_for(0, end(MACOS_12));
        is_for(end(MACOS_12), 0x3000);
    }

    #[test]
    fn the_header_and_the_end_of_a_section_are_the_same_wherever_they_are() {
        for place in [|_: &[u8]| 0, end] {
            let programs = [MACOS_12, LLD].map(|it| with_pointer(it, place(it)).0);
            let comparison = compare(&programs[0], &programs[1]);
            assert_eq!((&comparison.different[..], &comparison.not_compared[..]), (&[][..], &[][..]));
        }
    }
}
