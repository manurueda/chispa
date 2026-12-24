//! One of the two programs, and what the comparison asks of it.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;

use object::macho;

use super::cleanup::{Leaving, Registers};
use super::flow::{Flow, NOP, Step, Value, goes_on};
use crate::arm64::{Operation, decode};
use crate::exports::{self, Export};
use crate::fixups::{Fixups, Import, Target};
use crate::functions::Functions;
use crate::image::{Image, Section};
use crate::jumps::{Jump, is_stub};
use crate::numbers::Numbers;
use crate::report::Report;
use crate::rules::{layout, names, pointers};
use crate::symbols::{Symbol, Symbols};
use crate::unwind::{Dwarf, Unwind};

/// The size of a jump to what is too far away: `adrp`, `add` and `br`.
const FAR_JUMP: usize = 12;

/// How many jumps in a row we follow. Linkers write one, or two in huge programs.
const JUMPS: usize = 8;

/// What only a linker names: the header, and a word for the loader.
const WRITTEN: [&[u8]; 4] = [b"__mh_execute_header", b"__mh_dylib_header", b"__mh_bundle_header", b"__dyld_private"];

/// The lists of what to clean up. Each one belongs to a function, and is compared with it.
pub(super) const CLEANUPS: &str = "__gcc_except_tab";

/// A program whose tables make sense.
pub(super) struct Program<'a> {
    pub image: Image<'a>,
    pub functions: Functions,
    pub fixups: Fixups<'a>,
    /// What it offers to others, by name.
    pub exports: BTreeMap<Vec<u8>, Export>,
    /// Without it a panic cannot leave any function, and that is fine if it is so in both.
    unwind: Option<Unwind>,
    dwarf: Dwarf<'a>,
    libraries: Vec<&'a [u8]>,
    numbers: Numbers,
    /// In order for each address.
    names: BTreeMap<u64, Vec<&'a [u8]>>,
    /// Where something starts, by address, as far as its names, its pointers and its code say.
    starts: Vec<u64>,
}

impl<'a> Program<'a> {
    /// Reads one. The report says why it could not.
    pub fn read(file: &'a [u8]) -> Result<Self, Report> {
        let image = Image::read(file)?;
        let mut report = Report::default();
        let Some((symbols, functions, fixups)) = tables(&image, &mut report) else { return Err(report) };
        let unwind = match Unwind::read(&image) {
            Err(report) if !report.broken.is_empty() => return Err(report),
            it => it.ok(),
        };
        let mut program = Self {
            exports: exports::read(&image)?.into_iter().map(|it| (it.name.clone(), it)).collect(),
            unwind,
            dwarf: Dwarf::new(&image),
            libraries: image.libraries(),
            numbers: Numbers::read(&image),
            names: by_address(&image, &symbols),
            starts: Vec::new(),
            image,
            functions,
            fixups,
        };
        program.starts = program.starts();
        Ok(program)
    }

    /// The path of the library of an import. `None` if its number is not for one.
    pub fn library(&self, import: &Import) -> Option<&'a [u8]> {
        self.library_at(import.library.0.try_into().ok()?)
    }

    /// The path of one of the libraries that it loads, by its place from 1.
    pub fn library_at(&self, place: u64) -> Option<&'a [u8]> {
        self.libraries.get(usize::try_from(place).ok()?.checked_sub(1)?).copied()
    }

    /// The names of what is at an address, in order. None if somebody took them away.
    pub fn names(&self, address: u64) -> &[&'a [u8]] {
        self.names.get(&address).map_or(&[], |it| &it[..])
    }

    /// The functions without a name, by address.
    pub fn unnamed(&self) -> impl Iterator<Item = u64> {
        self.functions.iter().map(|it| it.start).filter(|it| !self.names.contains_key(it))
    }

    /// Everything that has a name, by address.
    pub fn all_names(&self) -> &BTreeMap<u64, Vec<&'a [u8]>> {
        &self.names
    }

    /// The code of a function, without what a linker leaves after it: something to round it up, and jumps to what is
    /// too far away, if the function does not go on into them. LLVM's linker does not list these as functions.
    pub fn code(&self, function: &Range<u64>) -> &'a [u8] {
        let mut code = self.image.content(function.start, function.end - function.start).unwrap_or_default();
        while let Some((rest, last)) = code.split_last_chunk() {
            let last = u32::from_le_bytes(*last);
            if last == 0 || last == NOP {
                code = rest;
                continue;
            }
            let before = code.len().checked_sub(FAR_JUMP).and_then(|it| code[..it].split_last_chunk().zip(Some(it)));
            let Some(((_, before), end)) = before.filter(|_| last & 0xffff_fc1f == 0xd61f_0000) else { break };
            let is_jump = matches!(Jump::read(&self.image, function.start + end as u64), Some(Jump::Far(_)));
            if !is_jump || goes_on(u32::from_le_bytes(*before)) {
                break;
            }
            code = &code[..end];
        }
        code
    }

    /// Follows the code between two addresses.
    pub fn with_flow<T>(&self, addresses: &Range<u64>, look: impl FnOnce(&Flow) -> T) -> T {
        look(&Flow::new(self.code(addresses), addresses.start, &|address| self.pointer(address), &self.numbers))
    }

    /// What a register has after reading one of the pointers that linkers add to reach something.
    fn pointer(&self, address: u64) -> Option<Value> {
        let kind = self.image.section_at(address)?.kind();
        if !matches!(kind, macho::S_NON_LAZY_SYMBOL_POINTERS | macho::S_THREAD_LOCAL_VARIABLE_POINTERS) {
            return None;
        }
        Some(match self.fixups.at(address)?.target {
            Target::Own(address) => Value::Address { address, is_used: false },
            Target::Import(_) => Value::Import(address),
        })
    }

    /// Where something ends up, once through the short jumps that linkers write, and any function that only jumps.
    pub fn follow(&self, target: Target<'a>) -> Target<'a> {
        let mut target = target;
        for _ in 0..JUMPS {
            let Target::Own(address) = target else { break };
            target = match Jump::read(&self.image, address) {
                Some(Jump::Through(slot)) if is_stub(&self.image, address) => match self.fixups.at(slot) {
                    Some(fixup) => fixup.target,
                    None => break,
                },
                Some(Jump::Far(to)) => Target::Own(to),
                _ => match self.only_jumps(address) {
                    Some(to) => Target::Own(to),
                    None => break,
                },
            };
        }
        target
    }

    /// Where a function goes with its first instruction, if it always goes to another one.
    fn only_jumps(&self, address: u64) -> Option<u64> {
        let function = self.functions.at(address).filter(|it| it.start == address)?;
        let word = self.image.content(address, 4)?.try_into().ok()?;
        match decode(u32::from_le_bytes(word), address) {
            Operation::Jump { to } if !function.contains(&to) => Some(to),
            _ => None,
        }
    }

    /// How a panic leaves a function. Fails if what says it is damaged.
    pub fn leaving(&self, function: u64) -> Result<Leaving, String> {
        let nothing = Leaving { registers: Registers::Unknown, personality: None, list: None };
        let Some(unwind) = &self.unwind else { return Ok(nothing) };
        let Some(entry) = unwind.at(function).filter(|it| it.encoding.0 != 0) else { return Ok(nothing) };
        let Some(place) = entry.encoding.details() else {
            let personality = entry.encoding.personality().checked_sub(1);
            return Ok(Leaving {
                registers: Registers::Compact(entry.encoding.registers()),
                personality: personality.and_then(|it| unwind.personalities.get(it).copied()),
                list: entry.cleanup,
            });
        };
        let Some(details) = self.dwarf.details(function, place)? else { return Ok(nothing) };
        let registers = Registers::Dwarf(self.dwarf.kept(&details)?);
        Ok(Leaving { registers, personality: details.personality, list: details.cleanup })
    }

    /// A list of what to clean up, and maybe something more after it.
    pub fn list(&self, address: u64) -> &'a [u8] {
        self.image.content(address, self.room(address)).unwrap_or_default()
    }

    /// The text at an address, without the zero at its end.
    pub fn text(&self, address: u64) -> Option<&'a [u8]> {
        let section = self.image.section_at(address).filter(|it| it.kind() == macho::S_CSTRING_LITERALS)?;
        let rest = self.image.content(address, section.address.end - address)?;
        rest.split(|it| *it == 0).next()
    }

    /// Where the first value of a variable that each thread has is, from the number that says it: how far it is from
    /// the first one of all.
    pub fn first_value(&self, address: u64) -> Option<u64> {
        let distance = u64::from_le_bytes(self.image.content(address, 8)?.try_into().ok()?);
        let is_value =
            |it: &&Section| matches!(it.kind(), macho::S_THREAD_LOCAL_REGULAR | macho::S_THREAD_LOCAL_ZEROFILL);
        Some(self.image.sections.iter().find(is_value)?.address.start.wrapping_add(distance))
    }

    /// How much there is from an address to where the next thing starts, or its section ends.
    pub fn room(&self, address: u64) -> u64 {
        let next = self.starts.get(self.starts.partition_point(|it| *it <= address)).copied().unwrap_or(u64::MAX);
        let end = self.image.section_at(address).map_or(address, |it| it.address.end);
        next.min(end).saturating_sub(address)
    }

    /// How to call something in a message.
    pub fn describe(&self, target: Target) -> String {
        match target {
            Target::Own(address) => {
                let (mark, place) = (address >> 56, self.describe_own(address << 8 >> 8));
                if mark == 0 { place } else { format!("{place} with the mark {mark:#x}") }
            }
            Target::Import(it) => {
                let name = String::from_utf8_lossy(it.name);
                let library = self.library(&it).map_or("another library".into(), String::from_utf8_lossy);
                let addend = if it.addend == 0 { String::new() } else { format!("{:+}", it.addend) };
                format!("{name}{addend} of {library}{}", if it.is_optional { " if it is there" } else { "" })
            }
        }
    }

    fn describe_own(&self, address: u64) -> String {
        if let Some(name) = self.names(address).first() {
            return String::from_utf8_lossy(name).into_owned();
        }
        if let Some(function) = self.functions.at(address).filter(|it| it.start != address) {
            return format!("{}+{:#x}", self.describe(Target::Own(function.start)), address - function.start);
        }
        if let Some((name, distance)) = self.part(address) {
            return format!("{}+{distance:#x}", String::from_utf8_lossy(name));
        }
        match (self.text(address), self.image.section_at(address)) {
            (Some(text), _) => format!("{:?}", shorten(text)),
            (None, Some(section)) if section.is_code() => format!("the function at {address:#x}"),
            (None, Some(section)) => format!("what {} has at {address:#x}", section.name),
            (None, None) => format!("{address:#x}"),
        }
    }

    /// The name of the data that has an address inside, and how far inside. Only if nothing else starts between them.
    fn part(&self, address: u64) -> Option<(&'a [u8], u64)> {
        let start = *self.starts[..self.starts.partition_point(|it| *it < address)].last()?;
        let section = self.image.section_at(address).filter(|it| !it.is_code() && it.address.contains(&start))?;
        let is_text = section.kind() == macho::S_CSTRING_LITERALS;
        self.names(start).first().filter(|_| !is_text).map(|name| (*name, address - start))
    }

    /// Everything that something refers to.
    fn starts(&self) -> Vec<u64> {
        let mut starts: Vec<_> = self.names.keys().copied().collect();
        starts.extend(self.fixups.iter().filter_map(|it| match it.target {
            Target::Own(address) => Some(address << 8 >> 8),
            Target::Import(_) => None,
        }));
        for function in self.functions.iter() {
            starts.extend(self.leaving(function.start).ok().and_then(|it| it.list));
            self.with_flow(function, |flow| {
                starts.extend(flow.instructions().filter_map(|it| match it.step {
                    Step::Access(address) | Step::Address(Some(address)) => Some(address),
                    _ => None,
                }));
            });
        }
        starts.sort_unstable();
        starts.dedup();
        starts
    }
}

fn tables<'a>(image: &Image<'a>, report: &mut Report) -> Option<(Symbols<'a>, Functions, Fixups<'a>)> {
    layout(image, report)?;
    let (symbols, functions) = names(image, report)?;
    let fixups = pointers(image, &symbols, report)?;
    Some((symbols, functions?, fixups?))
}

fn by_address<'a>(image: &Image, symbols: &Symbols<'a>) -> BTreeMap<u64, Vec<&'a [u8]>> {
    let mut names = BTreeMap::<_, Vec<_>>::new();
    let is_cleanup = |it: &Section| it.name == CLEANUPS;
    let is_ours = |it: &&Symbol| {
        let is_here = !it.flags.is_stab() && it.flags.typ() == macho::N_SECT && !it.name.is_empty();
        is_here && !WRITTEN.contains(&it.name) && !image.section_at(it.value).is_some_and(is_cleanup)
    };
    for symbol in symbols.all.iter().filter(is_ours) {
        names.entry(symbol.value).or_default().push(symbol.name);
    }
    names.values_mut().for_each(|it| it.sort_unstable());
    names
}

/// The start of a text, for a message.
fn shorten(text: &[u8]) -> Cow<'_, str> {
    const MOST: usize = 40;
    match text.get(..MOST) {
        Some(start) => Cow::Owned(format!("{}...", String::from_utf8_lossy(start))),
        None => String::from_utf8_lossy(text),
    }
}
