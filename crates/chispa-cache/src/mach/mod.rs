//! Linked programs of macOS: where they have paths, and how to change them.
//!
//! The debug information stays in the objects, and the program names each one, with its whole path, in an
//! `N_OSO` symbol. A debugger and the backtrace of a panic read those files. So a program that goes to
//! another worktree has to name the objects of that one.
//!
//! Adapted from mr boxington: see the README and the LICENSE next to this file.

mod bound;
mod signature;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs::File;
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::{io, iter};

use signature::Signature;

const MAGIC_64: u32 = 0xfeed_facf;
const HEADER_SIZE: usize = 32;
const LC_SYMTAB: u32 = 0x2;
const LC_DYSYMTAB: u32 = 0xb;
const LC_ID_DYLIB: u32 = 0xd;
const LC_SEGMENT_64: u32 = 0x19;
const LC_UUID: u32 = 0x1b;
const LC_CODE_SIGNATURE: u32 = 0x1d;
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
    /// The command with the path where a library was linked, which nobody reads when it is loaded by path.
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

/// The parts of any file that count when it runs. Two links of the same code are never the same file: the linker gives a
/// name to each one, and writes down for debuggers where the objects were and when they were made.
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

    fn own_name(&self) -> Option<String> {
        let command = &self.commands[self.layout.own_name.clone()?];
        text_at(command, u32_at(command, 8)? as usize)
    }

    /// The names of the objects that have the debug information: a file, or `archive(member)`.
    pub fn objects(&self) -> io::Result<Vec<String>> {
        Ok(self.named(&bytes(self.file, &self.layout.symbols)?, N_OSO)?.into_iter().map(|(_, name)| name).collect())
    }

    /// Gives other names to some objects. False if the program has something that we cannot write again,
    /// and then it is as it was.
    pub fn rename(mut self, name: impl Fn(&str) -> Option<String>) -> io::Result<bool> {
        let Layout { length, strings, symtab, linkedit, .. } = &self.layout;
        let mut symbols = bytes(self.file, &self.layout.symbols)?;
        let named = self.named(&symbols, N_OSO)?.into_iter();
        let renamed: Vec<_> = named.filter_map(|(at, old)| Some((at, name(&old)?))).collect();
        if renamed.is_empty() {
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

    /// The names of all the symbols of a kind, with the place of each one.
    fn named(&self, symbols: &[u8], kind: u8) -> io::Result<Vec<(usize, String)>> {
        let strings = bytes(self.file, &self.layout.strings)?;
        let name = |symbol: &[u8]| text_at(&strings, u32_at(symbol, 0)? as usize);
        let of_the_kind = symbols.as_chunks::<NLIST_SIZE>().0.iter().enumerate().filter(|(_, it)| it[4] == kind);
        Ok(of_the_kind.filter_map(|(at, symbol)| Some((at * NLIST_SIZE, name(symbol)?))).collect())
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
                LC_ID_DYLIB => own_name = Some(at..next),
                LC_SEGMENT_64 if size >= 72 && commands[at + 8..].starts_with(b"__LINKEDIT\0") => linkedit = Some(at),
                LC_CODE_SIGNATURE if size >= 16 => signature = Some((at, u32_at(commands, at + 8)? as usize)),
                LC_UUID => aside.push(at + 8..next),
                // It says which symbols are which, and the system goes by other tables.
                LC_DYSYMTAB if size >= 64 => {
                    let (start, count) = (u32_at(commands, at + 56)? as usize, u32_at(commands, at + 60)? as usize);
                    aside.extend([at + 8..next, start..start.checked_add(count.checked_mul(4)?)?]);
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
