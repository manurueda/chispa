//! Linked programs of macOS: where they have paths, and how to change them.
//!
//! The debug information stays in the objects, and the program names each one, with its whole path, in an
//! `N_OSO` symbol. A debugger and the backtrace of a panic read those files. So a program that goes to
//! another worktree has to name the objects of that one. A dynamic library also says where it is itself, and whoever is
//! linked with it looks for it there.
//!
//! Adapted from mr boxington: see the README and the LICENSE next to this file.

mod bound;
mod signature;
#[cfg(test)]
pub(crate) mod small;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs::File;
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::{io, iter};

use memchr::memmem;
use signature::Signature;

const MAGIC_64: u32 = 0xfeed_facf;
const HEADER_SIZE: usize = 32;
const LC_SYMTAB: u32 = 0x2;
const LC_DYSYMTAB: u32 = 0xb;
const LC_ID_DYLIB: u32 = 0xd;
const LC_SEGMENT_64: u32 = 0x19;
const LC_UUID: u32 = 0x1b;
const LC_CODE_SIGNATURE: u32 = 0x1d;
/// Where the name is in the command that says what a library is called.
const OWN_NAME: usize = 24;
const NLIST_SIZE: usize = 16;
const N_OSO: u8 = 0x66;
/// `N_SECT | N_EXT`: something of the program that others can use.
const GIVEN: u8 = 0xf;
/// Part of the name of the table that a crate of procedural macros gives to the compiler. It can give nothing else.
pub(crate) const MACROS: &str = "rustc_proc_macro_decls_";
/// The pages of Apple silicon, which are larger than those of Intel.
const PAGE_SIZE: u64 = 0x4000;

/// A program that is open, and where its parts are.
pub(crate) struct Program<'a> {
    file: &'a File,
    /// The header and the load commands.
    commands: Vec<u8>,
    layout: Layout,
}

struct Layout {
    length: usize,
    symbols: Range<usize>,
    strings: Range<usize>,
    /// Where the `LC_SYMTAB` command is.
    symtab: usize,
    /// Where the command of the `__LINKEDIT` segment is.
    linkedit: usize,
    /// Where the `LC_CODE_SIGNATURE` command is, and where the signature starts.
    signature: Option<(usize, usize)>,
    /// The command with the path where a library was linked. Whoever is linked with it looks for it there later, and
    /// nobody reads it when it is loaded by path.
    own_name: Option<Range<usize>>,
    /// What says nothing about what the program does: its symbols, its signature and what it is called, and the
    /// numbers that say how long those are.
    aside: Vec<Range<usize>>,
}

/// The parts of any file where a path would be one that it uses.
pub(crate) fn parts(file: &File) -> io::Result<Vec<Range<u64>>> {
    let whole = 0..file.metadata()?.len();
    Ok(Program::read(file)?.map_or_else(|| iter::once(whole).collect(), |program| program.parts()))
}

/// The parts of any file that count when it runs. Two links of the same code are never the same file: the linker gives
/// a name to each one, and writes down for debuggers where the objects were and when they were made.
pub(crate) fn parts_that_run(file: &File) -> io::Result<Vec<Range<u64>>> {
    let length = file.metadata()?.len();
    let mut aside = Program::read(file)?.map(|it| it.layout.aside).unwrap_or_default();
    aside.sort_by_key(|it| it.start);
    let ends = iter::once(0).chain(aside.iter().map(|it| it.end as u64));
    let starts = aside.iter().map(|it| it.start as u64).chain(iter::once(length));
    Ok(ends.zip(starts).map(|(end, start)| end..start).filter(|it| !it.is_empty()).collect())
}

/// The path where a library was linked, if it says it.
pub(crate) fn own_name(library: &Path) -> io::Result<Option<String>> {
    let file = File::open(library)?;
    Ok(Program::read(&file)?.and_then(|it| it.own_name()))
}

/// Whether a library is a crate of macros, which nothing is ever linked with.
pub(crate) fn has_macros(library: &Path) -> io::Result<bool> {
    let file = File::open(library)?;
    let Some(program) = Program::read(&file)? else { return Ok(false) };
    let given = program.named(&bytes(&file, &program.layout.symbols)?, GIVEN)?;
    Ok(given.iter().any(|(_, name)| name.trim_start_matches('_').starts_with(MACROS)))
}

/// Whether a library has the metadata of a crate, without which the compiler cannot use it. One that is only for
/// programs in other languages has none.
pub(crate) fn has_metadata(library: &Path) -> io::Result<bool> {
    let file = File::open(library)?;
    let program = Program::read(&file)?.ok_or(io::ErrorKind::InvalidData)?;
    Ok(program.sections().any(|it| memmem::find(&it[..16], b"rustc").is_some()))
}

/// The libraries that a program loads, by the paths that it says. Nothing if it is no program of macOS. One for several
/// kinds of processors has one after another, and this has what any of them loads.
pub(crate) fn loads(file: &File) -> io::Result<Option<BTreeSet<String>>> {
    let length = file.metadata()?.len() as usize;
    let piece = |start: usize, size: usize| {
        let end = start.checked_add(size).filter(|it| *it <= length).ok_or(io::ErrorKind::InvalidData)?;
        bytes(file, &(start..end))
    };
    let mut loaded = BTreeSet::new();
    for start in slices(&piece(0, length.min(SLICES))?) {
        if length < HEADER_SIZE {
            return Ok(None);
        }
        let header = piece(start, HEADER_SIZE)?;
        if u32_at(&header, 0) != Some(MAGIC_64) {
            return Ok(None);
        }
        let all = piece(start + HEADER_SIZE, u32_at(&header, 20).unwrap_or(u32::MAX) as usize)?;
        for (_, command) in commands(&all).filter(|it| bound::LOADS.contains(&it.0)) {
            let name = u32_at(command, 8).and_then(|it| text_at(command, it as usize));
            loaded.insert(name.ok_or(io::ErrorKind::InvalidData)?);
        }
    }
    Ok(Some(loaded))
}

/// How much of a file can say where the program is for each kind of processor. Nobody has more than a few.
const SLICES: usize = 4096;

/// Where the programs for each kind of processor start, given the beginning of a file. These numbers are the other way
/// round.
fn slices(beginning: &[u8]) -> Vec<usize> {
    const MAGIC_FOR_SEVERAL: [u8; 4] = [0xca, 0xfe, 0xba, 0xbe];
    let number = |at: usize| Some(u32::from_be_bytes(*beginning.get(at..)?.first_chunk()?) as usize);
    if !beginning.starts_with(&MAGIC_FOR_SEVERAL) {
        return vec![0];
    }
    // One that we cannot read is where there is nothing.
    (0..number(4).unwrap_or(1).clamp(1, SLICES / 20))
        .map(|it| number(8 + 20 * it + 8).unwrap_or(usize::MAX / 2))
        .collect()
}

/// The load commands, each one with its kind.
fn commands(mut rest: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    iter::from_fn(move || {
        let (kind, size) = (u32_at(rest, 0)?, u32_at(rest, 4)? as usize);
        let command = rest.get(..size).filter(|it| it.len() >= 8)?;
        rest = &rest[size..];
        Some((kind, command))
    })
}

impl<'a> Program<'a> {
    /// Nothing if it is not a program of macOS for one kind of processor.
    pub fn read(file: &'a File) -> io::Result<Option<Self>> {
        let length = file.metadata()?.len() as usize;
        let mut header = [0; HEADER_SIZE];
        if length < HEADER_SIZE {
            return Ok(None);
        }
        file.read_exact_at(&mut header, 0)?;
        let size = u32_at(&header, 20).map_or(usize::MAX, |it| HEADER_SIZE + it as usize);
        if u32_at(&header, 0) != Some(MAGIC_64) || size > length {
            return Ok(None);
        }
        let commands = bytes(file, &(0..size))?;
        Ok(Layout::read(&commands, length).map(|layout| Self { file, commands, layout }))
    }

    /// All of it but the names of symbols, and where a library was linked.
    fn parts(&self) -> Vec<Range<u64>> {
        let own_name = self.layout.own_name.clone().unwrap_or(0..0);
        let strings = &self.layout.strings;
        [0..own_name.start, own_name.end..strings.start, strings.end..self.layout.length]
            .map(|it| it.start as u64..it.end as u64)
            .into()
    }

    pub fn own_name(&self) -> Option<String> {
        let command = &self.commands[self.layout.own_name.clone()?];
        text_at(command, u32_at(command, 8)? as usize)
    }

    /// The names of the objects that have the debug information: a file, or `archive(member)`.
    pub fn objects(&self) -> io::Result<Vec<String>> {
        Ok(self.named(&bytes(self.file, &self.layout.symbols)?, N_OSO)?.into_iter().map(|(_, name)| name).collect())
    }

    /// Gives other names to some objects, and to the library itself. False if the program has something that we cannot
    /// write again, and then it is as it was.
    pub fn rename(
        mut self,
        name: impl Fn(&str) -> Option<String>,
        own: impl Fn(&str) -> Option<String>,
    ) -> io::Result<bool> {
        let own = self.own_name().and_then(|it| own(&it));
        if own.as_ref().is_some_and(|it| !self.call_it(it)) {
            return Ok(false);
        }
        let Layout { length, strings, symtab, linkedit, .. } = &self.layout;
        let mut symbols = bytes(self.file, &self.layout.symbols)?;
        let named = self.named(&symbols, N_OSO)?.into_iter();
        let renamed: Vec<_> = named.filter_map(|(at, old)| Some((at, name(&old)?))).collect();
        if renamed.is_empty() && own.is_none() {
            return Ok(true);
        }
        // The new names go after the others, so nothing can follow them except the signature.
        let end = self.layout.signature.map_or(*length, |(_, start)| start);
        if end < strings.end || end - strings.end >= 16 {
            return Ok(false);
        }
        let signature = match self.layout.signature {
            None => None,
            Some((command, start)) => match Signature::read(&bytes(self.file, &(start..*length))?, start) {
                Some(signature) => Some((command, signature)),
                None => return Ok(false),
            },
        };

        let mut names = Vec::new();
        for (at, name) in &renamed {
            put(&mut symbols, *at, (strings.len() + names.len()) as u32);
            names.extend_from_slice(name.as_bytes());
            names.push(0);
        }
        let limit = (strings.end + names.len()).next_multiple_of(16);
        names.resize(limit - strings.end, 0);
        let size = signature.as_ref().map_or(0, |(_, it)| it.size(limit));
        // All the numbers in the file have 32 bits.
        if u32::try_from(limit + size).is_err() {
            return Ok(false);
        }
        let before = u64_at(&self.commands, linkedit + 40);
        let Some(in_file) = before.and_then(|it| ((limit + size) as u64).checked_sub(it)) else { return Ok(false) };
        put(&mut self.commands, symtab + 20, (limit - strings.start) as u32);
        put_long(&mut self.commands, linkedit + 48, in_file);
        put_long(&mut self.commands, linkedit + 32, in_file.next_multiple_of(PAGE_SIZE));
        if let Some((command, _)) = signature {
            put(&mut self.commands, command + 8, limit as u32);
            put(&mut self.commands, command + 12, size as u32);
        }

        self.file.set_len(limit as u64)?;
        self.file.write_all_at(&self.commands, 0)?;
        self.file.write_all_at(&symbols, self.layout.symbols.start as u64)?;
        self.file.write_all_at(&names, strings.end as u64)?;
        if let Some((_, signature)) = signature {
            // The linker's hashes are good for every page that is as it was.
            let symbols = renamed.iter().map(|(at, _)| self.layout.symbols.start + at);
            let page = |at: usize| at / signature.page_size;
            let mut changed: BTreeSet<usize> = symbols.flat_map(|at| [page(at), page(at + 3)]).collect();
            changed.extend(0..=page(self.commands.len() - 1));
            changed.extend(page(strings.end)..=page(limit - 1));
            let sealed = signature.seal(limit, &changed, |page| bytes(self.file, &page))?;
            self.file.write_all_at(&sealed, limit as u64)?;
        }
        Ok(true)
    }

    /// Gives the library another name of its own, not in the file yet. A longer one takes some of the room that the
    /// linker leaves after the commands. False if there is not enough.
    fn call_it(&mut self, name: &str) -> bool {
        let Some(command) = self.layout.own_name.clone() else { return false };
        // The name comes after its place and three other numbers.
        let old = command.start + OWN_NAME..command.end;
        let mut new = name.as_bytes().to_vec();
        new.resize((name.len() + 1).next_multiple_of(8).max(old.len()), 0);
        let size = (OWN_NAME + new.len()) as u32;
        if u32_at(&self.commands, command.start + 8) != Some(OWN_NAME as u32) || !self.has_room(new.len() - old.len()) {
            return false;
        }
        self.commands.splice(old, new);
        put(&mut self.commands, command.start + 4, size);
        let all = self.commands.len() - HEADER_SIZE;
        put(&mut self.commands, 20, all as u32);
        // What comes after it is somewhere else now.
        let layout = Layout::read(&self.commands, self.layout.length);
        layout.map(|it| self.layout = it).is_some()
    }

    /// Whether there are so many bytes with nothing in them between the commands and the first section.
    fn has_room(&self, more: usize) -> bool {
        let after = self.commands.len()..self.commands.len() + more;
        // What only has zeros is nowhere in the file.
        let mut starts = self.sections().filter_map(|it| u32_at(it, 48)).filter(|it| *it != 0);
        starts.all(|it| after.end <= it as usize)
            && bytes(self.file, &after).is_ok_and(|it| it.iter().all(|it| *it == 0))
    }

    /// The commands of some kinds.
    fn commands_of(&self, kinds: &[u32]) -> impl Iterator<Item = &[u8]> {
        let all = commands(&self.commands[HEADER_SIZE..]);
        all.filter(|it| kinds.contains(&it.0)).map(|it| it.1)
    }

    /// The descriptions of the sections. Each one starts with its name.
    fn sections(&self) -> impl Iterator<Item = &[u8; 80]> {
        /// Where they start in the command of their segment.
        const SECTIONS: usize = 72;
        self.commands_of(&[LC_SEGMENT_64]).flat_map(|it| it.get(SECTIONS..).unwrap_or_default().as_chunks().0)
    }

    /// The names of all the symbols of a kind, with the place of each one. It is an error if all of them together are
    /// longer than the file. A long name takes no room for each symbol that has it, so somebody who wants us to run out
    /// of memory can have thousands of them.
    fn named(&self, symbols: &[u8], kind: u8) -> io::Result<Vec<(usize, String)>> {
        let strings = bytes(self.file, &self.layout.strings)?;
        let (mut named, mut left) = (Vec::new(), self.layout.length);
        let all = symbols.as_chunks::<NLIST_SIZE>().0.iter().enumerate();
        for (at, symbol) in all.filter(|(_, it)| it[4] == kind) {
            let name = u32_at(symbol, 0).and_then(|it| text_at(&strings, it as usize));
            left = left.checked_sub(name.as_ref().map_or(0, String::len)).ok_or(io::ErrorKind::InvalidData)?;
            named.extend(name.map(|it| (at * NLIST_SIZE, it)));
        }
        Ok(named)
    }
}

impl Layout {
    /// Finds everything from the load commands, or nothing if some of it is not where it should be.
    fn read(commands: &[u8], length: usize) -> Option<Self> {
        let (mut symtab, mut linkedit, mut signature, mut own_name) = (None, None, None, None);
        let mut aside = Vec::new();
        let mut at = HEADER_SIZE;
        for _ in 0..u32_at(commands, 16)? {
            let size = u32_at(commands, at + 4)? as usize;
            let next = at.checked_add(size).filter(|next| size >= 8 && *next <= commands.len())?;
            match u32_at(commands, at)? {
                LC_SYMTAB if size >= 24 => symtab = Some(at),
                LC_ID_DYLIB if size >= OWN_NAME => own_name = Some(at..next),
                LC_SEGMENT_64 if size >= 72 && commands[at + 8..].starts_with(b"__LINKEDIT\0") => linkedit = Some(at),
                LC_CODE_SIGNATURE if size >= 16 => signature = Some((at, u32_at(commands, at + 8)? as usize)),
                LC_UUID => aside.push(at + 8..next),
                // It says which symbols are which, and the system goes by other tables.
                LC_DYSYMTAB if size >= 64 => {
                    let (start, count) = (u32_at(commands, at + 56)? as usize, u32_at(commands, at + 60)? as usize);
                    let end = start.checked_add(count.checked_mul(4)?).filter(|it| *it <= length)?;
                    aside.extend([at + 8..next, start..end]);
                }
                _ => {}
            }
            at = next;
        }
        let symtab = symtab?;
        let range = |at: usize, size: usize| {
            let (start, count) = (u32_at(commands, symtab + at)? as usize, u32_at(commands, symtab + at + 4)? as usize);
            let end = start.checked_add(count.checked_mul(size)?)?;
            (start >= commands.len() && end <= length).then_some(start..end)
        };
        let (symbols, strings) = (range(8, NLIST_SIZE)?, range(16, 1)?);
        // The strings come last, or we would not know what we write over.
        let is_sound = symbols.end <= strings.start && signature.is_none_or(|(_, start)| start <= length);
        let linkedit = linkedit?;
        // The signature starts at a multiple of 16, with nothing before it.
        let end = signature.map_or(length, |(_, start)| start);
        let end = if (strings.end..strings.end + 16).contains(&end) { end } else { strings.end };
        aside.extend([symtab + 8..symtab + 24, linkedit + 24..linkedit + 56, symbols.clone(), strings.start..end]);
        aside.extend(signature.into_iter().flat_map(|(at, start)| [at + 8..at + 16, start..length]));
        aside.extend(own_name.clone());
        is_sound.then_some(Self { length, symbols, strings, symtab, linkedit, signature, own_name, aside })
    }
}

fn bytes(file: &File, range: &Range<usize>) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; range.len()];
    file.read_exact_at(&mut bytes, range.start as u64)?;
    Ok(bytes)
}

/// A text that ends with a zero.
fn text_at(bytes: &[u8], at: usize) -> Option<String> {
    let text = bytes.get(at..)?;
    std::str::from_utf8(&text[..memchr::memchr(0, text)?]).ok().map(str::to_owned)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn put(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_long(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
