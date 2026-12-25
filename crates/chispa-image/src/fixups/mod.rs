//! The pointers that the loader adjusts, in one shape for the two formats that say where they are.

mod chains;
mod lists;

pub(crate) use self::lists::waiting_at;

use std::ops::Range;

use object::macho::{self, BindDylib};
use object::read::macho::LoadCommandVariant;

use crate::image::{ENDIAN, Image, Segment};
use crate::report::{Report, broken, not_checked};
use crate::rules::fixups::{FORMAT, OVERLAP, PLACE};

/// The size of a pointer.
const SIZE: u64 = 8;

/// Every pointer that the loader adjusts.
#[derive(Default)]
pub(crate) struct Fixups<'a> {
    /// By address. No two share a byte.
    all: Vec<Fixup<'a>>,
    /// Those that can wait for the first call. Only the older format has them.
    pub waiting: Vec<Waiting<'a>>,
}

/// A pointer to a function of another library, until somebody calls it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Waiting<'a> {
    pub address: u64,
    /// What it is for meanwhile. `None` if the loader does not adjust it before.
    pub first: Option<Target<'a>>,
}

/// One pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fixup<'a> {
    /// Where it is.
    pub address: u64,
    pub target: Target<'a>,
}

/// What a pointer ends up pointing to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target<'a> {
    /// Something of the program itself. The highest byte can hold a mark that the processor ignores.
    Own(u64),
    /// Something of another library, or something of its own that another library can replace.
    Import(Import<'a>),
}

/// The mark of an address of the program itself.
pub(crate) fn mark(address: u64) -> u64 {
    address >> 56
}

/// The same address without its mark.
pub(crate) fn without_mark(address: u64) -> u64 {
    address << 8 >> 8
}

/// Something that the loader looks up by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Import<'a> {
    pub name: &'a [u8],
    pub library: BindDylib,
    /// How far from it the pointer is.
    pub addend: i64,
    /// Whether the program starts without it.
    pub is_optional: bool,
}

impl<'a> Fixups<'a> {
    /// Reads them, whichever the format. The report says why it could not.
    pub fn read(image: &Image<'a>) -> Result<Self, Report> {
        let mut fixups = None;
        for command in &image.commands {
            let own = match command.variant() {
                Ok(LoadCommandVariant::DyldInfo(it)) => lists::read(image, it),
                Ok(LoadCommandVariant::LinkeditData(it)) if command.cmd() == macho::LC_DYLD_CHAINED_FIXUPS => {
                    chains::read(image, it)
                }
                Ok(LoadCommandVariant::Dysymtab(it)) if it.nlocrel.get(ENDIAN) != 0 || it.nextrel.get(ENDIAN) != 0 => {
                    Err(not_checked(FORMAT, "it has relocations, an old format that we do not read"))
                }
                _ => continue,
            };
            if fixups.replace(own).is_some() {
                return Err(broken(FORMAT, "it says which pointers to adjust in more than one format"));
            }
        }
        fixups.unwrap_or_else(|| Ok(Self::default()))
    }

    /// Puts them in order, and finds those that share a byte.
    fn new(mut all: Vec<Fixup<'a>>) -> Result<Self, Report> {
        all.sort_by_key(|it| it.address);
        match all.windows(2).find(|it| it[1].address - it[0].address < SIZE) {
            Some(pair) => Err(on_top(pair[0].address, pair[1].address)),
            None => Ok(Self { all, waiting: Vec::new() }),
        }
    }

    /// The one that starts at an address.
    pub fn at(&self, address: u64) -> Option<&Fixup<'a>> {
        self.all.binary_search_by_key(&address, |it| it.address).ok().map(|place| &self.all[place])
    }

    pub fn iter(&self) -> impl Iterator<Item = &Fixup<'a>> {
        self.all.iter()
    }

    /// Those that start between two addresses.
    pub fn between(&self, addresses: Range<u64>) -> &[Fixup<'a>] {
        let place = |address| self.all.partition_point(|it| it.address < address);
        self.all.get(place(addresses.start)..place(addresses.end)).unwrap_or_default()
    }
}

fn on_top(one: u64, other: u64) -> Report {
    broken(OVERLAP, format_args!("the pointer at {other:#x} is on top of the one at {one:#x}"))
}

/// The segment where a table says that there are pointers. The loader has to be able to write there.
fn writable<'i>(image: &'i Image, place: u32) -> Result<&'i Segment<'i>, Report> {
    let Some(segment) = image.segments.get(place as usize) else {
        let count = image.segments.len();
        return Err(broken(PLACE, format_args!("there are pointers in segment {place}, and there are only {count}")));
    };
    let is_data =
        segment.protection.contains(macho::VM_PROT_WRITE) && !segment.protection.contains(macho::VM_PROT_EXECUTE);
    if !is_data {
        let message = format_args!("there are pointers to adjust in {}, where the loader cannot write", segment.name);
        return Err(broken(PLACE, message));
    }
    Ok(segment)
}
