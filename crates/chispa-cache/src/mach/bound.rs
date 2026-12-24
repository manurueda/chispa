//! What a program takes from the system.
//!
//! Its symbols say that too, but nobody needs them. Rust itself can take their names away, and then the functions that
//! only have an address in a table are not there. This is the list from which the system binds the program, which would
//! not start without it.

use std::collections::BTreeSet;
use std::{io, iter, str};

use super::{HEADER_SIZE, LC_SEGMENT_64, Program, bytes, u32_at, u64_at};

/// The commands that load a library, for each way of doing it.
const LOADS: [u32; 5] = [0xc, 0x20, 0x8000_0018, 0x8000_001f, 0x8000_0023];
/// The two ways of writing the list, of which a program has one: `LC_DYLD_INFO`, and since macOS 12
/// `LC_DYLD_CHAINED_FIXUPS`.
const LISTS: [u32; 3] = [0x22, 0x8000_0022, WITH_TABLE];
const WITH_TABLE: u32 = 0x8000_0034;

/// What a program takes: from which library, by its place among those that it loads, and its name.
type Taken<'a> = BTreeSet<(usize, &'a str)>;

impl Program<'_> {
    /// The names of the functions that it takes from the system, with the line that C puts before them.
    pub fn imports(&self) -> io::Result<BTreeSet<String>> {
        let unknown = || io::Error::from(io::ErrorKind::InvalidData);
        let mut lists = self.commands_of(&LISTS);
        let (Some(command), None) = (lists.next(), lists.next()) else { return Err(unknown()) };
        let taken = if u32_at(command, 0) == Some(WITH_TABLE) {
            in_table(&self.part(command, 8)?)
        } else {
            // What it needs to start, and what it only looks for when it calls it. There is a third one, for what several
            // libraries can have, but all of that is in the first one too.
            let (first, later) = (self.part(command, 16)?, self.part(command, 32)?);
            in_orders(&first).zip(in_orders(&later)).map(|both| [both.0, both.1].concat())
        };

        let libraries: Vec<_> = self.commands_of(&LOADS).map(is_of_the_system).collect();
        // If nobody says from which library something comes, it can be the system.
        let is_other = |library: usize| library.checked_sub(1).and_then(|it| libraries.get(it)) == Some(&false);
        Ok(taken.ok_or_else(unknown)?.into_iter().filter(|it| !is_other(it.0)).map(|it| it.1).collect())
    }

    /// Whether some of its code asks the kernel for something by itself. On these machines there is one instruction for
    /// that, and only the libraries of the system need it.
    pub fn calls_the_kernel(&self) -> io::Result<bool> {
        /// Where the descriptions of the sections start in the command of their segment.
        const SECTIONS: usize = 72;
        /// What a section says that has instructions, and only some or all of it.
        const HAS_CODE: u32 = 0x8000_0400;
        let segments = self.commands_of(&[LC_SEGMENT_64]);
        for section in segments.flat_map(|it| it.get(SECTIONS..).unwrap_or_default().as_chunks::<80>().0) {
            let (Some(size), Some(start), Some(kind)) = (u64_at(section, 40), u32_at(section, 48), u32_at(section, 64))
            else {
                continue;
            };
            let code = if kind & HAS_CODE == 0 { Vec::new() } else { self.piece(start as usize, size as usize)? };
            // It has a number inside that says nothing: `svc #0x80`.
            let calls = |it: &[u8; 4]| u32::from_le_bytes(*it) & 0xffe0_001f == 0xd400_0001;
            if code.as_chunks().0.iter().any(calls) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The commands of some kinds.
    fn commands_of(&self, kinds: &[u32]) -> impl Iterator<Item = &[u8]> {
        let mut rest = &self.commands[HEADER_SIZE..];
        let all = iter::from_fn(move || {
            let (kind, size) = (u32_at(rest, 0)?, u32_at(rest, 4)? as usize);
            let command = rest.get(..size).filter(|it| it.len() >= 8)?;
            rest = &rest[size..];
            Some((kind, command))
        });
        all.filter(|it| kinds.contains(&it.0)).map(|it| it.1)
    }

    /// The part of the file that a command names, first where it starts and then how long it is.
    fn part(&self, command: &[u8], at: usize) -> io::Result<Vec<u8>> {
        let [start, size] = [at, at + 4].map(|it| u32_at(command, it).unwrap_or(u32::MAX) as usize);
        self.piece(start, size)
    }

    /// Some of the file. If that is more than there is, nobody has to make room for it.
    fn piece(&self, start: usize, size: usize) -> io::Result<Vec<u8>> {
        let end = start.checked_add(size).filter(|it| *it <= self.layout.length);
        bytes(self.file, &(start..end.ok_or(io::ErrorKind::InvalidData)?))
    }
}

fn is_of_the_system(command: &[u8]) -> bool {
    let name = u32_at(command, 8).and_then(|it| command.get(it as usize..)).unwrap_or_default();
    name.starts_with(b"/usr/lib/") || name.starts_with(b"/System/")
}

/// The names that a list says, if all of them together are not longer than the list. No linker writes the same name twice,
/// and somebody who wants us to run out of memory can use one name, or parts of it, as often as there is room.
fn owned(taken: Taken, list: &[u8]) -> Option<Vec<(usize, String)>> {
    let length: usize = taken.iter().map(|(_, name)| name.len()).sum();
    (length <= list.len()).then(|| taken.into_iter().map(|(library, name)| (library, name.to_owned())).collect())
}

/// Follows the orders with which older systems bind a program (`BIND_OPCODE_…` in `mach-o/loader.h`). Nothing if there is
/// one that we do not know.
fn in_orders(orders: &[u8]) -> Option<Vec<(usize, String)>> {
    let (mut library, mut name, mut taken) = (0, "", Taken::new());
    let mut rest = orders;
    while let Some((order, more)) = rest.split_first() {
        rest = more;
        let small = usize::from(order & 0x0f);
        match order & 0xf0 {
            0x10 => library = small,
            0x20 => library = number(&mut rest)?,
            // It can come from anywhere.
            0x30 => library = 0,
            0x40 => name = text(&mut rest)?,
            // The end, and what it is.
            0x00 | 0x50 => {}
            // Where it goes.
            0x60 | 0x70 | 0x80 => _ = number(&mut rest)?,
            // Now it goes there, and maybe to more places.
            bind @ (0x90 | 0xa0 | 0xb0 | 0xc0) => {
                let numbers = [0, 1, 0, 2][usize::from(bind >> 4) - 9];
                (0..numbers).try_for_each(|_| number(&mut rest).map(|_| ()))?;
                taken.insert((library, name));
            }
            _ => return None,
        }
    }
    owned(taken, orders)
}

/// Takes a number from the beginning. The first bit of each byte says whether there are more.
fn number(rest: &mut &[u8]) -> Option<usize> {
    let end = rest.iter().position(|it| it & 0x80 == 0)? + 1;
    let (number, more) = rest.split_at(end);
    *rest = more;
    Some(number.iter().rev().fold(0, |sum, it| sum << 7 | usize::from(it & 0x7f)))
}

/// Takes a text from the beginning, which ends with a zero.
fn text<'a>(rest: &mut &'a [u8]) -> Option<&'a str> {
    let (text, more) = rest.split_at(memchr::memchr(0, rest)?);
    *rest = &more[1..];
    str::from_utf8(text).ok()
}

/// Reads the table that newer systems have for it (`dyld_chained_fixups_header` in `mach-o/fixup-chains.h`). Nothing if it
/// is written in a way that we do not know.
fn in_table(table: &[u8]) -> Option<Vec<(usize, String)>> {
    let [start, names, count, format, is_compressed] = [8, 12, 16, 20, 24].map(|at| u32_at(table, at));
    let size = match (format?, is_compressed?) {
        (1, 0) => 4,
        (2, 0) => 8,
        (3, 0) => 16,
        _ => return None,
    };
    let (start, names) = (start? as usize, names? as usize);
    let entries = table.get(start..start + count? as usize * size)?;
    let read = |entry: &[u8]| {
        let (library, name) = match u32_at(entry, 0)? {
            _ if size == 16 => (u64_at(entry, 0)? & 0xffff, u64_at(entry, 0)? >> 32),
            it => (u64::from(it & 0xff), u64::from(it >> 9)),
        };
        Some((library as usize, text(&mut table.get(names + name as usize..)?)?))
    };
    owned(entries.chunks_exact(size).map(read).collect::<Option<_>>()?, table)
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    /// It takes two functions from the first library, and one from the second.
    const ORDERS: &[u8] = b"\x11\x40_malloc\0\x51\x72\x08\x90\x40_free\0\xa0\x10\x20\x02\x40_open\0\xc0\x02\x08\xb1\0";

    /// The same in the new way. Each entry is a library and the place of a name.
    const ENTRIES: [u32; 3] = [1, 1 | 8 << 9, 2 | 14 << 9];
    const NAMES: &[u8] = b"_malloc\0_free\0_open\0";

    fn table(entries: &[u32], names: &[u8]) -> Vec<u8> {
        let count = entries.len() as u32;
        let header = [0, 0, 28, 28 + 4 * count, count, 1, 0];
        header.iter().chain(entries).flat_map(|it| it.to_le_bytes()).chain(names.iter().copied()).collect()
    }

    #[test]
    fn both_ways_of_writing_a_list_say_the_same() {
        let expected = [(1, "_free"), (1, "_malloc"), (2, "_open")].map(|(library, name)| (library, name.to_owned()));
        for mut taken in [in_orders(ORDERS).unwrap(), in_table(&table(&ENTRIES, NAMES)).unwrap()] {
            taken.sort();
            assert_eq!(taken, expected);
        }
    }

    #[test]
    fn a_damaged_list_breaks_nothing() {
        read_damaged(&[ORDERS], |bytes| _ = in_orders(bytes));
        read_damaged(&[table(&ENTRIES, NAMES)], |bytes| _ = in_table(bytes));
    }

    #[test]
    fn a_name_that_is_there_many_times_is_only_there_once() {
        let name = [vec![b'a'; 1000], vec![0]].concat();
        let orders = [b"\x40", &name[..], &[0x90; 3000]].concat();
        assert_eq!(in_orders(&orders).unwrap().len(), 1);
        assert_eq!(in_table(&table(&[1; 3000], &name)).unwrap().len(), 1);
        // Each of these starts one letter after the last one.
        let parts: Vec<_> = (0..1000).map(|it| it << 9).collect();
        assert_eq!(in_table(&table(&parts, &name)), None);
    }
}
