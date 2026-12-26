//! Apple's table: how to leave each function in 32 bits, in pages that go by address.
//!
//! Source: LLVM's
//! [`compact_unwind_encoding.h`](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/libunwind/include/mach-o/compact_unwind_encoding.h).

use std::fmt::Display;
use std::ops::Range;

use crate::image::{ENDIAN, Image};
use crate::report::{Report, broken, not_checked};
use crate::rules::unwind::{ORDER, TABLE};

type U16 = object::U16<object::LittleEndian>;
type U32 = object::U32<object::LittleEndian>;

/// The table, with its pages one after another.
pub(crate) struct Unwind {
    /// By address.
    pub entries: Vec<Entry>,
    /// Where the pointer to each function that knows how to clean up is.
    pub personalities: Vec<u64>,
}

/// How to leave a stretch of code.
pub(crate) struct Entry {
    pub start: u64,
    /// Where the next one starts. That of the last one in a page is where the page ends, whatever comes after it.
    pub end: u64,
    pub encoding: Encoding,
    /// The list of what to clean up.
    pub cleanup: Option<u64>,
}

/// How to leave some code, in Apple's 32 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Encoding(pub u32);

/// Which of the ways to leave a function an encoding is for.
pub(crate) enum Way {
    WithFrame,
    WithoutFrame,
    /// The details are in the section of DWARF.
    Dwarf,
    /// Nothing is said, or in a way that no compiler writes for arm64.
    Other,
}

impl Encoding {
    pub fn way(self) -> Way {
        match self.0 & 0x0f00_0000 {
            0x0200_0000 => Way::WithoutFrame,
            0x0300_0000 => Way::Dwarf,
            0x0400_0000 => Way::WithFrame,
            _ => Way::Other,
        }
    }

    /// Whether it is for the start of a function, and not for a part of the one before.
    pub fn is_start(self) -> bool {
        self.0 & 0x8000_0000 == 0
    }

    /// Whether there is something to clean up.
    pub fn has_cleanup(self) -> bool {
        self.0 & 0x4000_0000 != 0
    }

    /// Which of the functions that know how to clean up, from 1. Zero is none.
    pub fn personality(self) -> usize {
        (self.0 >> 28 & 3) as usize
    }

    /// Whether the function keeps to the two usual ways, with a frame and without: a compiler made it.
    pub fn is_usual(self) -> bool {
        matches!(self.way(), Way::WithFrame | Way::WithoutFrame)
    }

    /// The part that says where the registers are. The rest is for something else.
    pub fn registers(self) -> u32 {
        self.0 & 0x0fff_ffff
    }

    /// Where the details are in the section of DWARF, if they are there.
    pub fn details(self) -> Option<usize> {
        matches!(self.way(), Way::Dwarf).then_some((self.0 & 0x00ff_ffff) as usize)
    }
}

/// The contents of the section, with ranges checked in each access.
#[derive(Clone, Copy)]
struct Table<'a>(&'a [u8]);

/// One page of entries, as the index describes it.
struct Page {
    /// Its functions, from the start of the program.
    functions: Range<u32>,
    place: usize,
    /// Where its part of the list of cleanups is.
    cleanups: Range<usize>,
}

impl Unwind {
    /// Reads the whole table. The report says why it could not.
    pub fn read(image: &Image) -> Result<Self, Report> {
        let Some(section) = image.section("__TEXT", "__unwind_info") else {
            return Err(not_checked(TABLE, "there is no unwind table, so a panic could not leave any function"));
        };
        let table = Table(image.content_of(&section.address).unwrap_or_default());
        let version = table.u32(0)?;
        if version != 1 {
            return Err(broken(TABLE, format_args!("the unwind table has version {version}, and there is only 1")));
        }
        let common: Vec<_> = table.u32s(table.u32(4)?, table.u32(8)?)?.iter().map(|it| it.get(ENDIAN)).collect();
        let personalities = table.u32s(table.u32(12)?, table.u32(16)?)?;
        let index = table.u32s(table.u32(20)?, table.u32(24)?.saturating_mul(3))?;
        let index: Vec<_> = index.as_chunks::<3>().0.iter().map(|it| it.map(|it| it.get(ENDIAN))).collect();
        if index.is_empty() {
            return Err(wrong("it has no pages, and not even an end"));
        }

        let mut entries = Vec::new();
        let mut used = 0;
        for pair in index.windows(2) {
            let page = Page {
                functions: pair[0][0]..pair[1][0],
                place: pair[0][1] as usize,
                cleanups: pair[0][2] as usize..pair[1][2] as usize,
            };
            let own = table.entries(&page, &common)?;
            // Each entry takes one number at least, so there are more only if something is there twice.
            used += own.len() + page.cleanups.len() / 4;
            if used > table.0.len() / 4 {
                return Err(wrong("its pages, or their lists of cleanups, are on top of each other"));
            }
            entries.extend(table.with_cleanups(image, &page, &own)?);
        }
        Ok(Self { entries, personalities: personalities.iter().map(|it| image.address(it.get(ENDIAN))).collect() })
    }
}

impl Unwind {
    /// The entry for an address. The unwinder looks for it in one page, so there is none before the first of a page.
    pub fn at(&self, address: u64) -> Option<&Entry> {
        let after = self.entries.partition_point(|it| it.start <= address);
        self.entries[..after].last().filter(|it| address < it.end)
    }
}

fn wrong(problem: impl Display) -> Report {
    broken(TABLE, format_args!("the unwind table makes no sense: {problem}"))
}

impl<'a> Table<'a> {
    fn u32(self, at: usize) -> Result<u32, Report> {
        self.u32s(at as u32, 1).map(|it| it[0].get(ENDIAN))
    }

    fn u32s(self, at: u32, count: u32) -> Result<&'a [U32], Report> {
        let own = self.0.get(at as usize..).and_then(|it| object::slice_from_bytes(it, count as usize).ok());
        own.map(|(own, _)| own).ok_or_else(|| wrong(format_args!("it has {count} numbers at {at:#x}, past its end")))
    }

    fn u16(self, at: usize) -> Result<usize, Report> {
        let own = self.0.get(at..).and_then(|it| object::from_bytes::<U16>(it).ok());
        own.map(|(own, _)| own.get(ENDIAN).into()).ok_or_else(|| wrong(format_args!("it ends before {at:#x}")))
    }

    /// The entries of a page: where each one starts, from the start of the program, and its encoding.
    fn entries(self, page: &Page, common: &[u32]) -> Result<Vec<(u32, Encoding)>, Report> {
        let (kind, first) = (self.u32(page.place)?, page.place + self.u16(page.place + 4)?);
        let count = self.u16(page.place + 6)? as u32;
        let entries: Vec<_> = match kind {
            // Two numbers for each one.
            2 => {
                let (pairs, _) = self.u32s(first as u32, count * 2)?.as_chunks();
                pairs.iter().map(|[start, encoding]| (start.get(ENDIAN), Encoding(encoding.get(ENDIAN)))).collect()
            }
            // One number for each one: how far it is from the first, and the place of its encoding.
            3 => {
                let own =
                    self.u32s((page.place + self.u16(page.place + 8)?) as u32, self.u16(page.place + 10)? as u32)?;
                let encoding = |place: usize| match place.checked_sub(common.len()) {
                    None => Some(common[place]),
                    Some(place) => own.get(place).map(|it| it.get(ENDIAN)),
                };
                let mut entries = Vec::with_capacity(count as usize);
                for number in self.u32s(first as u32, count)? {
                    let number = number.get(ENDIAN);
                    let place = (number >> 24) as usize;
                    let Some(encoding) = encoding(place) else {
                        return Err(wrong(format_args!("an entry has encoding {place}, and there are fewer")));
                    };
                    entries.push((page.functions.start.saturating_add(number & 0x00ff_ffff), Encoding(encoding)));
                }
                entries
            }
            _ => return Err(wrong(format_args!("there is no kind {kind} of page"))),
        };
        let Range { start: from, end: to } = page.functions;
        let mut previous = from;
        for start in entries.iter().map(|it| it.0).chain([to]) {
            // Apple's linker repeats the entry of a function that has several names. LLVM's ends the table where the
            // last function starts if there is nothing to say of it.
            if start < previous {
                let message = format_args!(
                    "offset {start:#x} comes after {previous:#x} in the page of the unwind table for {from:#x} to {to:#x}"
                );
                return Err(broken(ORDER, message));
            }
            previous = start;
        }
        Ok(entries)
    }

    /// Finds what each entry has to clean up, as the unwinder does: in the part of the list for its page, by the
    /// start of its function.
    fn with_cleanups(self, image: &Image, page: &Page, entries: &[(u32, Encoding)]) -> Result<Vec<Entry>, Report> {
        let numbers = page.cleanups.end.saturating_sub(page.cleanups.start) / 4;
        let (list, _) = self.u32s(page.cleanups.start as u32, numbers as u32)?.as_chunks();
        let list: Vec<_> = list.iter().map(|[function, place]| (function.get(ENDIAN), place.get(ENDIAN))).collect();
        if !list.is_sorted() {
            return Err(broken(ORDER, "the list of what each function has to clean up is out of order"));
        }
        let ends = entries.iter().skip(1).map(|it| it.0).chain([page.functions.end]);
        let mut function = page.functions.start;
        let with_cleanup = |((start, encoding), end): (&(u32, Encoding), u32)| {
            if encoding.is_start() {
                function = *start;
            }
            let found = list.binary_search_by_key(&function, |it| it.0).ok().filter(|_| encoding.has_cleanup());
            Entry {
                start: image.address(*start),
                end: image.address(end),
                encoding: *encoding,
                cleanup: found.map(|place| image.address(list[place].1)),
            }
        };
        Ok(entries.iter().zip(ends).map(with_cleanup).collect())
    }
}
