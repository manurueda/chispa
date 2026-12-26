//! One object file, as the pieces that a linker takes or leaves out.
//!
//! For Linux rustc puts each function and each piece of data in a section of its own, but for the texts that end in a
//! zero and some small numbers, which linkers cut themselves. Where others are together, as in what C compilers write,
//! they are one piece. For macOS the names say where each piece starts.
//!
//! What is not known here is an error, and then nobody says anything about the program.

use std::ops::Range;

use object::read::{self, File, Object as _, ObjectSection, ObjectSymbol, RelocationTarget, SymbolSection};
use object::{Architecture, BinaryFormat, FileFlags, ObjectKind, RelocationFlags, SectionFlags, SectionIndex};
use object::{SymbolFlags, SymbolIndex, SymbolKind, elf, macho};

use crate::{Reason, unwind};

/// What there is in an object file.
#[derive(Debug, Default)]
pub(crate) struct Object<'a> {
    pub pieces: Vec<Piece<'a>>,
    pub links: Vec<Link>,
    /// The names that other files can use, in order, with what they are here.
    pub names: Vec<(&'a str, Place)>,
    /// The names that somebody else may define.
    pub wanted: Vec<&'a str>,
    /// The pieces that count without anybody naming them: the system runs them, or somebody can look for all those that
    /// are in a section.
    pub found: Vec<u32>,
    /// Whether its code is for x86-64.
    pub is_x86: bool,
}

/// A function, a piece of data, or what the unwinder reads about a function.
#[derive(Debug)]
pub(crate) struct Piece<'a> {
    pub kind: Kind,
    /// How other files or people call it. Empty if only the compiler has a name for it, because that is another one
    /// each time.
    pub name: &'a str,
    /// The name of data that can change and that only this file has. Two files can use the same one, each for its own,
    /// and LLVM numbers some, so it does not say which piece it is.
    pub label: &'a str,
    /// Its section, for those that have no name.
    pub section: &'a str,
    /// What is in it. If it is memory that starts with zeros, nothing.
    pub bytes: &'a [u8],
    pub size: u64,
    /// For data, every how many bytes it can start, as far as the file says that.
    pub align: u64,
    /// Whether the linker keeps it although nobody names it.
    pub stays: bool,
    /// The segment and the section where somebody can find it without naming it. Empty if nobody can.
    pub found_in: String,
    /// Which of the links are in it.
    pub links: Range<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Code,
    /// Data that nobody can change.
    Constant,
    /// Data that the program can change.
    State,
    /// The same, but each thread has its own.
    OfThread,
}

/// A place in a piece of the same file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    pub piece: u32,
    pub plus: u64,
}

/// A piece that names another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Link {
    /// Where in the piece.
    pub at: u64,
    /// In which way, by the number that it has in the format.
    pub how: u32,
    /// How many of the bytes there say nothing, because they are about where things are in this file.
    pub hole: u8,
    pub to: To,
    /// How far from there.
    pub plus: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum To {
    /// A piece of the same file.
    Piece(u32),
    /// The one of `wanted` with this number.
    Name(u32),
    /// A number.
    Nowhere,
}

/// A link that nobody wrote, from a function to what the unwinder reads about it. It comes after all that is in the
/// function.
const UNWINDS: Link = Link { at: u64::MAX, how: 1 << 16, hole: 0, to: To::Nowhere, plus: 0 };
/// Marks what is subtracted from another place.
const SUBTRACTS: u32 = 1 << 17;

/// The machines that we know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    ElfX86,
    ElfArm,
    MachO,
}

/// How a section is cut.
struct Cut {
    /// Its first piece. The others come after it.
    first: u32,
    starts: Starts,
    address: u64,
    size: u64,
    /// If the linker cuts it by what is in it, a piece that stands for all of them.
    all: Option<u32>,
}

enum Starts {
    /// It is one piece.
    One,
    /// One of these every so many bytes.
    Every(u64),
    /// At these places, the first of which is 0.
    At(Vec<u64>),
}

pub(crate) fn unreadable(error: read::Error) -> Reason {
    format!("it makes no sense: {error}")
}

/// Whether there are pieces in an object file that count without anybody naming them.
pub(crate) fn has_found(bytes: &[u8]) -> Result<bool, Reason> {
    let (file, format) = open(bytes)?;
    for section in file.sections() {
        if let Some((_, true)) = kind(format, &section)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn read(bytes: &[u8]) -> Result<Object<'_>, Reason> {
    let (file, format) = open(bytes)?;
    let mut reader = Reader { file: &file, format, cuts: Vec::new(), symbols: Vec::new(), object: Object::default() };
    let starts = reader.starts()?;
    reader.cut(starts)?;
    reader.name()?;
    let links = reader.link()?;
    let mut object = Object { is_x86: format == Format::ElfX86, ..reader.object };
    put(&mut object, links)?;
    Ok(object)
}

fn open(bytes: &[u8]) -> Result<(File<'_>, Format), Reason> {
    let file = File::parse(bytes).map_err(unreadable)?;
    let format = match (file.format(), file.architecture()) {
        (BinaryFormat::Elf, Architecture::X86_64) => Format::ElfX86,
        (BinaryFormat::Elf, Architecture::Aarch64) => Format::ElfArm,
        (BinaryFormat::MachO, Architecture::Aarch64) => Format::MachO,
        (_, machine) => return Err(format!("it is for {machine:?}, which we do not know")),
    };
    // What rustc says of a library goes in a file that the linker does not have to read.
    if file.kind() != ObjectKind::Relocatable || !file.is_64() || !file.is_little_endian() {
        return Err("it is not an object file".into());
    }
    Ok((file, format))
}

/// Whether some code calls the system by itself, without any function of the C library. On x86 the instructions have
/// any length, so this can also be a part of another one.
pub(crate) fn has_system_call(code: &[u8], is_x86: bool) -> bool {
    if is_x86 {
        return code.windows(2).any(|it| matches!(it, [0x0f, 0x05] | [0xcd, 0x80]));
    }
    let is_call = |it: &[u8; 4]| matches!(it, [first, _, third, 0xd4] if first & 0x1f == 1 && third & 0xe0 == 0);
    code.as_chunks().0.iter().any(is_call)
}

/// Puts the links in the order of the pieces that they are in.
fn put(object: &mut Object, mut links: Vec<(u32, Link)>) -> Result<(), Reason> {
    links.sort_by_key(|(piece, link)| (*piece, link.at));
    let count = u32::try_from(links.len()).map_err(|_| "it has too many links")?;
    let mut next = 0;
    for (number, piece) in object.pieces.iter_mut().enumerate() {
        let first = next;
        while next < count && links[next as usize].0 as usize == number {
            next += 1;
        }
        piece.links = first..next;
    }
    object.links = links.into_iter().map(|it| it.1).collect();
    Ok(())
}

struct Reader<'a, 'f> {
    file: &'f File<'a>,
    format: Format,
    /// By the number of the section.
    cuts: Vec<Option<Cut>>,
    /// By the number of the symbol. Nothing for those that are in a section that we leave out.
    symbols: Vec<Option<Symbol>>,
    object: Object<'a>,
}

/// What a name of the file is.
#[derive(Debug, Clone, Copy)]
struct Symbol {
    /// Where a link to it leads, and how far from there.
    to: To,
    plus: u64,
    /// The one that is in this file. The linker may take another one with the same name.
    here: Option<Place>,
}

impl Symbol {
    fn new(to: To, plus: u64) -> Self {
        Self { to, plus, here: None }
    }

    fn at(place: Place) -> Self {
        Self { to: To::Piece(place.piece), plus: place.plus, here: Some(place) }
    }
}

type Section<'a, 'f> = read::Section<'a, 'f>;

impl<'a> Reader<'a, '_> {
    /// Where the names of a file for macOS say that each piece starts, by section.
    fn starts(&self) -> Result<Vec<Vec<u64>>, Reason> {
        let mut starts = Vec::new();
        // Without this mark the linker takes a section whole.
        let is_cut = matches!(self.file.flags(), FileFlags::MachO { flags } if
            flags.contains(macho::MH_SUBSECTIONS_VIA_SYMBOLS));
        if !is_cut {
            return Ok(starts);
        }
        for symbol in self.file.symbols() {
            let Some(SectionIndex(section)) = symbol.section_index() else { continue };
            let is_inside = matches!(symbol.flags(), SymbolFlags::MachO { n_desc, .. } if
                n_desc.contains(macho::N_ALT_ENTRY));
            if is_inside {
                continue;
            }
            // The number comes from the file, and a file has 255 sections at most.
            if section > usize::from(u8::MAX) {
                return Err("it has too many sections".into());
            }
            if starts.len() <= section {
                starts.resize_with(section + 1, Vec::new);
            }
            starts[section].push(symbol.address());
        }
        Ok(starts)
    }

    fn cut(&mut self, mut starts: Vec<Vec<u64>>) -> Result<(), Reason> {
        for section in self.file.sections() {
            let SectionIndex(index) = section.index();
            let Some((kind, is_found)) = kind(self.format, &section)? else { continue };
            let name = section.name().map_err(unreadable)?;
            let named = starts.get_mut(index).map(std::mem::take).unwrap_or_default();
            let how = if is_about_frames(name) { records(&section)? } else { self.how(&section, name, named) };
            let cut = self.pieces(&section, name, kind, how)?;
            if is_found {
                self.find(&section, cut.first)?;
            }
            if self.cuts.len() <= index {
                self.cuts.resize_with(index + 1, || None);
            }
            self.cuts[index] = Some(cut);
        }
        Ok(())
    }

    /// Notes that somebody can look through the section that has the pieces from this one on.
    fn find(&mut self, section: &Section<'a, '_>, first: u32) -> Result<(), Reason> {
        let segment = section.segment_name().map_err(unreadable)?.unwrap_or_default();
        for piece in &mut self.object.pieces[first as usize..] {
            piece.found_in = format!("{segment},{}", piece.section);
        }
        self.object.found.extend(first..self.object.pieces.len() as u32);
        Ok(())
    }

    fn how(&self, section: &Section<'a, '_>, name: &str, mut named: Vec<u64>) -> Starts {
        if self.format != Format::MachO {
            let every = name.strip_prefix(".rodata.cst").and_then(|it| it.parse().ok());
            let every = every.filter(|it| [4, 8, 16, 32].contains(it)).map(Starts::Every);
            return every.or_else(|| texts(section)).unwrap_or(Starts::One);
        }
        let (start, size) = (section.address(), section.size());
        named.iter_mut().for_each(|it| *it = it.wrapping_sub(start));
        named.retain(|it| *it < size);
        named.push(0);
        named.sort_unstable();
        named.dedup();
        if named.len() == 1 { Starts::One } else { Starts::At(named) }
    }

    /// Makes the pieces of a section.
    fn pieces(&mut self, section: &Section<'a, '_>, name: &'a str, kind: Kind, how: Starts) -> Result<Cut, Reason> {
        let first = u32::try_from(self.object.pieces.len()).map_err(|_| "it has too many pieces")?;
        let (bytes, size) = (section.data().map_err(unreadable)?, section.size());
        let mut cut = Cut { first, starts: how, address: section.address(), size, all: None };
        let is_mach = self.format == Format::MachO;
        // Nobody counts on how a function is aligned.
        let align = if kind == Kind::Code { 0 } else { align(is_mach, section.align()) };
        let stays = stays(section.flags());
        let mut add = |start: u64, end: u64| {
            let part = bytes.get(start as usize..(end as usize).min(bytes.len())).unwrap_or_default();
            // Between two pieces of data there can be zeros, and how many depends on the second one.
            let part = if is_mach && kind != Kind::Code { without_zeros(part) } else { part };
            self.object.pieces.push(Piece {
                kind,
                name: "",
                label: "",
                section: name,
                bytes: part,
                size: end - start,
                align,
                stays,
                found_in: String::new(),
                links: 0..0,
            });
        };
        match &cut.starts {
            Starts::One => add(0, size),
            Starts::Every(every) => {
                // What is in the file is there, so there cannot be more pieces than bytes.
                (0..bytes.len() as u64 / every).for_each(|it| add(it * every, (it + 1) * every));
                add(0, 0);
                cut.all = u32::try_from(self.object.pieces.len() - 1).ok();
            }
            Starts::At(starts) => {
                let ends = starts.iter().skip(1).copied().chain([size]);
                starts.iter().zip(ends).for_each(|(start, end)| add(*start, end));
                if !is_mach && !is_about_frames(name) {
                    add(0, 0);
                    cut.all = u32::try_from(self.object.pieces.len() - 1).ok();
                }
            }
        }
        Ok(cut)
    }

    /// The piece that has that byte of a section, or that ends there.
    fn place(&self, SectionIndex(section): SectionIndex, offset: u64) -> Option<Place> {
        let cut = self.cuts.get(section)?.as_ref()?;
        if offset > cut.size {
            return None;
        }
        Some(match &cut.starts {
            Starts::One => Place { piece: cut.first, plus: offset },
            Starts::Every(every) => {
                let last = u64::from(cut.all? - cut.first).checked_sub(1)?;
                let number = (offset / every).min(last);
                Place { piece: cut.first + number as u32, plus: offset - number * every }
            }
            Starts::At(starts) => {
                let number = starts.partition_point(|it| *it <= offset).checked_sub(1)?;
                Place { piece: cut.first + number as u32, plus: offset - starts[number] }
            }
        })
    }

    /// Finds what each symbol is, and gives the pieces their names.
    fn name(&mut self) -> Result<(), Reason> {
        for symbol in self.file.symbols() {
            let SymbolIndex(index) = symbol.index();
            let is = self.what(&symbol)?;
            if self.symbols.len() <= index {
                self.symbols.resize_with(index + 1, || None);
            }
            self.symbols[index] = is;
        }
        self.object.names.sort_unstable_by_key(|it| it.0);
        Ok(())
    }

    fn what(&mut self, symbol: &read::Symbol<'a, '_>) -> Result<Option<Symbol>, Reason> {
        let written = symbol.name().map_err(unreadable)?;
        let name = if self.format == Format::MachO { written.strip_prefix('_').unwrap_or(written) } else { written };
        let place = match symbol.section() {
            SymbolSection::Section(section) => {
                let address = self.cuts.get(section.0).and_then(Option::as_ref).map_or(0, |it| it.address);
                // Nobody links to what is in the sections that we left out, such as those for debuggers.
                let Some(place) = self.place(section, symbol.address().wrapping_sub(address)) else { return Ok(None) };
                place
            }
            SymbolSection::Common => self.common(name, symbol.size())?,
            SymbolSection::Undefined if written.is_empty() => return Ok(Some(Symbol::new(To::Nowhere, 0))),
            SymbolSection::Undefined => return Ok(Some(Symbol::new(self.want(name)?, 0))),
            // Whoever uses it in another file would not find out which number it is.
            SymbolSection::Absolute if symbol.is_global() => return Err(format!("its name {name} is a number")),
            SymbolSection::Absolute => return Ok(Some(Symbol::new(To::Nowhere, symbol.address()))),
            _ => return Ok(None),
        };
        if !self.is_made_up(written, symbol.kind()) {
            self.call(place, name, self.is_private(place, name, symbol));
        }
        self.object.pieces[place.piece as usize].stays |= matches!(symbol.flags(), SymbolFlags::MachO { n_desc, .. } if
            n_desc.contains(macho::N_NO_DEAD_STRIP));
        if !symbol.is_global() {
            return Ok(Some(Symbol::at(place)));
        }
        self.object.names.push((name, place));
        // Another file can have one with the same name, and the linker may take that one.
        let is_one_of_many = symbol.is_weak() || symbol.is_common();
        let to = if is_one_of_many { Symbol::new(self.want(name)?, 0) } else { Symbol::at(place) };
        Ok(Some(Symbol { here: Some(place), ..to }))
    }

    /// Whether a name is another one each time, because the compiler numbers them.
    fn is_made_up(&self, name: &str, kind: SymbolKind) -> bool {
        let has_no_name = matches!(kind, SymbolKind::Section | SymbolKind::File) || name.is_empty();
        let is_private =
            if self.format == Format::MachO { !name.starts_with('_') } else { name.starts_with(['.', '$']) };
        // What a function does if something panics in it. The number is that of the function in its file.
        let is_of_function = name.starts_with("GCC_except_table");
        has_no_name || is_private || is_of_function || name.trim_start_matches('_').starts_with("anon.")
    }

    /// Whether a name is that of data that can change, and only this file has it. In C two files can use the same one,
    /// each for its own. Those of rustc say in which crate and where they are.
    fn is_private(&self, place: Place, name: &str, symbol: &read::Symbol) -> bool {
        let has_hash = |it: &str| it.rsplit_once("17h").is_some_and(|(_, it)| it.len() == 17 && it.ends_with('E'));
        let is_of_rust = name.starts_with("_R") || (name.starts_with("_ZN") && has_hash(name));
        let is_state = self.object.pieces[place.piece as usize].kind == Kind::State;
        is_state && !symbol.is_global() && !is_of_rust
    }

    /// Gives a piece a name. It can have several, and we need the same one each time.
    fn call(&mut self, place: Place, name: &'a str, is_private: bool) {
        let piece = &mut self.object.pieces[place.piece as usize];
        let of_piece = if is_private { &mut piece.label } else { &mut piece.name };
        if of_piece.is_empty() || (place.plus == 0 && name < *of_piece) {
            *of_piece = name;
        }
    }

    /// Memory that several files can ask for.
    fn common(&mut self, name: &'a str, size: u64) -> Result<Place, Reason> {
        let piece = u32::try_from(self.object.pieces.len()).map_err(|_| "it has too many pieces")?;
        self.object.pieces.push(Piece {
            kind: Kind::State,
            name,
            label: "",
            section: "common",
            bytes: &[],
            size,
            align: 0,
            stays: false,
            found_in: String::new(),
            links: 0..0,
        });
        Ok(Place { piece, plus: 0 })
    }

    fn want(&mut self, name: &'a str) -> Result<To, Reason> {
        self.object.wanted.push(name);
        let number = u32::try_from(self.object.wanted.len() - 1);
        Ok(To::Name(number.map_err(|_| "it wants too many names")?))
    }

    /// Everything that one piece says of another.
    fn link(&mut self) -> Result<Vec<(u32, Link)>, Reason> {
        let mut links = Vec::new();
        for section in self.file.sections() {
            let Some(cut) = self.cuts.get(section.index().0).and_then(Option::as_ref) else { continue };
            if let Some(all) = cut.all {
                let one = |piece| Link { at: 0, how: 0, hole: 0, to: To::Piece(piece), plus: 0 };
                links.extend((cut.first..all).map(|it| (all, one(it))));
            }
            if is_about_frames(section.name().map_err(unreadable)?) {
                self.frames(&section, &mut links)?;
                continue;
            }
            for (at, relocation) in section.relocations() {
                let Some(place) = self.place(section.index(), at) else { return Err("it links outside".into()) };
                let link = self.one(&section, at, &relocation)?;
                links.push((place.piece, Link { at: place.plus, ..link }));
                if let Some(other) = relocation.subtractor() {
                    let Symbol { to, plus, .. } = self.symbol(other)?;
                    let how = link.how | SUBTRACTS;
                    links.push((place.piece, Link { at: place.plus, how, to, plus: plus as i64, ..link }));
                }
            }
        }
        Ok(links)
    }

    fn symbol(&self, SymbolIndex(index): SymbolIndex) -> Result<Symbol, Reason> {
        let symbol = self.symbols.get(index).copied().flatten();
        symbol.ok_or_else(|| "it links to something that we do not read".into())
    }

    /// Where a relocation of a section leads.
    fn one(&self, section: &Section<'a, '_>, at: u64, relocation: &read::Relocation) -> Result<Link, Reason> {
        let link = Link { at, how: how(relocation), hole: 0, to: To::Nowhere, plus: relocation.addend() };
        match relocation.target() {
            RelocationTarget::Absolute => Ok(link),
            RelocationTarget::Symbol(index) => {
                if let Some(link) = self.by_section(index, link) {
                    return Ok(link);
                }
                let symbol = self.symbol(index)?;
                Ok(Link { to: symbol.to, plus: link.plus.wrapping_add(symbol.plus as i64), ..link })
            }
            RelocationTarget::Section(target) => {
                let written = section.data_range(section.address().wrapping_add(at), 8).map_err(unreadable)?;
                let address = written.and_then(|it| Some(u64::from_le_bytes(it.try_into().ok()?)));
                let start = self.cuts.get(target.0).and_then(Option::as_ref).map(|it| it.address);
                let place = address.zip(start).and_then(|(it, start)| self.place(target, it.wrapping_sub(start)));
                let place = place.ok_or("it links to a place that is not there")?;
                Ok(Link { hole: 8, to: To::Piece(place.piece), plus: place.plus as i64, ..link })
            }
            _ => Err("it links in a way that we do not know".into()),
        }
    }

    /// A link to a section that the linker cuts by what is in it, by the section and not by a name. What it is about is
    /// then in the distance, and some links count that from somewhere else.
    fn by_section(&self, index: SymbolIndex, link: Link) -> Option<Link> {
        let symbol = self.file.symbol_by_index(index).ok()?;
        let section = symbol.section_index().filter(|_| symbol.kind() == SymbolKind::Section)?;
        let all = self.cuts.get(section.0)?.as_ref()?.all?;
        let is_whole = |it: u32| [elf::R_X86_64_64, elf::R_X86_64_32, elf::R_X86_64_32S].iter().any(|one| one.0 == it);
        if self.format == Format::ElfX86 && !is_whole(link.how) {
            return Some(Link { to: To::Piece(all), ..link });
        }
        let place = self.place(section, u64::try_from(link.plus).ok()?)?;
        Some(Link { to: To::Piece(place.piece), plus: place.plus as i64, ..link })
    }

    /// Links each function to what the unwinder reads about it.
    fn frames(&mut self, section: &Section<'a, '_>, links: &mut Vec<(u32, Link)>) -> Result<(), Reason> {
        let mut found = Vec::new();
        for (at, relocation) in section.relocations() {
            found.push(self.one_of_frame(section, at, &relocation)?);
        }
        found.sort_by_key(|it| it.at);
        let (name, bytes) = (section.name().map_err(unreadable)?, section.data().map_err(unreadable)?);
        let near = |distance: u64| self.near(section.address().wrapping_add(distance)).map(|it| it.piece);
        let first = self.cuts[section.index().0].as_ref().map_or(0, |it| it.first);
        for (own, frame) in (first..).zip(unwind::frames(name, bytes, &found, &near)?) {
            links.extend(frame.links.into_iter().map(|it| (own, it)));
            // Those of all the functions that are unwound in the same way are together.
            let shared = frame.shared.map(|it| Link { to: To::Piece(first + it), ..UNWINDS });
            links.extend(shared.map(|it| (own, it)));
            links.extend(frame.function.map(|it| (it, Link { to: To::Piece(own), ..UNWINDS })));
            // A zero there does nothing, and the last record of a file has some until its end is at an even place.
            self.object.pieces[own as usize].bytes = without_zeros(frame.bytes);
        }
        Ok(())
    }

    /// Where a relocation leads in what the unwinder reads. That is always about this file, although another one may
    /// have something with the same name.
    fn one_of_frame(&self, section: &Section<'a, '_>, at: u64, relocation: &read::Relocation) -> Result<Link, Reason> {
        let RelocationTarget::Symbol(index) = relocation.target() else { return self.one(section, at, relocation) };
        if let Some(from) = relocation.subtractor() {
            return self.difference(section, at, from, index, relocation);
        }
        let link = self.one(section, at, relocation)?;
        let link = Link { hole: relocation.size() / 8, ..link };
        let here = self.symbol(index)?.here;
        Ok(here.map_or(link, |it| Link {
            to: To::Piece(it.piece),
            plus: relocation.addend().wrapping_add(it.plus as i64),
            ..link
        }))
    }

    /// The piece at an address of the file, whatever its section. Only in a file for macOS each one has its own.
    fn near(&self, address: u64) -> Option<Place> {
        let is_there = |cut: &Cut| (cut.address..cut.address.saturating_add(cut.size)).contains(&address);
        let all = if self.format == Format::MachO { &self.cuts[..] } else { &[] };
        let index = all.iter().position(|it| it.as_ref().is_some_and(is_there))?;
        self.place(SectionIndex(index), address - self.cuts[index].as_ref()?.address)
    }

    /// Where something is that is written as how far it is from another place.
    fn difference(
        &self,
        section: &Section<'a, '_>,
        at: u64,
        from: SymbolIndex,
        to: SymbolIndex,
        relocation: &read::Relocation,
    ) -> Result<Link, Reason> {
        let address = |it| self.file.symbol_by_index(it).map(|it| it.address()).map_err(unreadable);
        let place = section.address().wrapping_add(at);
        let written = section.data_range(place, 8).map_err(unreadable)?;
        let written = written.and_then(|it| Some(u64::from_le_bytes(it.try_into().ok()?))).unwrap_or_default();
        let target = address(to)?.wrapping_sub(address(from)?).wrapping_add(written).wrapping_add(place);
        let place = self.near(target).ok_or("it links to a place that is not there")?;
        Ok(Link { at, how: how(relocation), hole: 8, to: To::Piece(place.piece), plus: place.plus as i64 })
    }
}

/// What a section is, and whether it counts without anybody naming it. Nothing if it is not in the program.
fn kind(format: Format, section: &Section) -> Result<Option<(Kind, bool)>, Reason> {
    let name = section.name().map_err(unreadable)?;
    match section.flags() {
        SectionFlags::Elf { sh_type, sh_flags } => kind_of_elf(name, sh_type, sh_flags),
        SectionFlags::MachO { flags, .. } => {
            let segment = section.segment_name().map_err(unreadable)?.unwrap_or_default();
            Ok(kind_of_mach(segment, name, flags.typ()))
        }
        _ => Err(format!("we do not know what a section of {format:?} is")),
    }
}

fn kind_of_elf(name: &str, kind: elf::SectionType, flags: elf::SectionFlags) -> Result<Option<(Kind, bool)>, Reason> {
    /// Tables of functions that the system calls at the start or at the end, whatever the section says of itself.
    const RUN: [&str; 7] = [".init_array", ".fini_array", ".preinit_array", ".ctors", ".dtors", ".init", ".fini"];
    let is_there = flags.contains(elf::SHF_ALLOC);
    let is_known = [elf::SHT_PROGBITS, elf::SHT_NOBITS, elf::SHT_X86_64_UNWIND].contains(&kind);
    let runs = [elf::SHT_INIT_ARRAY, elf::SHT_FINI_ARRAY, elf::SHT_PREINIT_ARRAY].contains(&kind);
    if !is_there || kind == elf::SHT_NOTE {
        return Ok(None);
    }
    if !is_known && !runs {
        return Err(format!("we do not know what its section {name} is for"));
    }
    let is_of = |family: &&str| name.strip_prefix(*family).is_some_and(|it| it.is_empty() || it.starts_with('.'));
    let runs = runs || RUN.iter().any(is_of);
    // The linker makes a name for the start and for the end of a section that is called like something in C.
    let has_ends = !name.is_empty() && name.bytes().all(|it| it.is_ascii_alphanumeric() || it == b'_');
    let is = if flags.contains(elf::SHF_EXECINSTR) {
        Kind::Code
    } else if flags.contains(elf::SHF_TLS) {
        Kind::OfThread
    } else if flags.contains(elf::SHF_WRITE) && !is_written_once(name) {
        Kind::State
    } else {
        Kind::Constant
    };
    Ok(Some((is, runs || has_ends)))
}

/// Data that only the loader changes, because it says where things are.
fn is_written_once(name: &str) -> bool {
    name.starts_with(".data.rel.ro") || name.contains(".DW.ref.") || name.starts_with(".eh_frame")
}

fn kind_of_mach(segment: &str, name: &str, kind: macho::SectionType) -> Option<(Kind, bool)> {
    let is = match (segment, name) {
        // The linker does not copy these. What rustc says of a library is in one of them. `content` does not read them.
        ("__DWARF" | "__LLVM", _) => return None,
        ("__TEXT", "__text" | "__StaticInit") => Kind::Code,
        ("__TEXT", "__const" | "__cstring" | "__literal4" | "__literal8" | "__literal16" | "__gcc_except_tab")
        | ("__TEXT", "__eh_frame")
        | ("__DATA", "__const")
        | ("__LD", "__compact_unwind") => Kind::Constant,
        ("__DATA", "__data" | "__bss" | "__common") => Kind::State,
        ("__DATA", "__thread_vars" | "__thread_data" | "__thread_bss") => Kind::OfThread,
        // Functions that run by themselves, and what somebody can look for by the name of the section.
        _ => return Some((if segment == "__TEXT" { Kind::Constant } else { Kind::State }, true)),
    };
    let runs = [macho::S_MOD_INIT_FUNC_POINTERS, macho::S_MOD_TERM_FUNC_POINTERS, macho::S_INTERPOSING].contains(&kind);
    Some((is, runs))
}

fn is_about_frames(section: &str) -> bool {
    [".eh_frame", "__eh_frame", "__compact_unwind"].contains(&section)
}

/// Each record of a section for the unwinder is a piece.
fn records(section: &Section) -> Result<Starts, Reason> {
    let starts = unwind::records(section.name().map_err(unreadable)?, section.data().map_err(unreadable)?)?;
    Ok(if starts.is_empty() { Starts::One } else { Starts::At(starts) })
}

/// The texts of a section that has nothing else, each one with the zero at its end. The linker can put each one in
/// another place, so whoever names one cannot get to the next.
fn texts(section: &Section) -> Option<Starts> {
    let SectionFlags::Elf { sh_flags, .. } = section.flags() else { return None };
    let is_cut = sh_flags.contains(elf::SHF_MERGE) && sh_flags.contains(elf::SHF_STRINGS);
    // In others each letter has several bytes.
    let is_text = is_cut && section.name().is_ok_and(|it| it.starts_with(".rodata.str1."));
    let bytes = section.data().ok().filter(|it| is_text && it.last() == Some(&0))?;
    let ends = bytes.iter().enumerate().filter(|it| *it.1 == 0).map(|it| it.0 as u64 + 1);
    Some(Starts::At([0].into_iter().chain(ends.filter(|it| *it < bytes.len() as u64)).collect()))
}

/// Every how many bytes the data of a section can start.
///
/// For Linux each piece has a section of its own. For macOS many share one, which says what the strictest of them
/// wants. So there it counts for all of them, and only from 16 on: less than that is what any pointer wants, and the
/// first one would change all that is next to it.
fn align(is_mach: bool, of_section: u64) -> u64 {
    if is_mach && of_section < 16 { 0 } else { of_section }
}

/// Whether the linker cannot leave out what is in a section.
fn stays(flags: SectionFlags) -> bool {
    match flags {
        SectionFlags::Elf { sh_flags, .. } => sh_flags.contains(elf::SHF_GNU_RETAIN),
        SectionFlags::MachO { flags, .. } => flags.contains(macho::S_ATTR_NO_DEAD_STRIP),
        _ => false,
    }
}

fn without_zeros(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().rposition(|it| *it != 0).map_or(0, |it| it + 1);
    &bytes[..end]
}

/// The number that a relocation has in its format.
fn how(relocation: &read::Relocation) -> u32 {
    match relocation.flags() {
        RelocationFlags::Elf { r_type } => r_type.0,
        RelocationFlags::MachO { r_type, r_pcrel, r_length } => {
            u32::from(r_type.0) | (u32::from(r_pcrel) << 8) | (u32::from(r_length) << 9)
        }
        _ => u32::MAX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::object;

    const CODE: &str = r#"
        int counted;
        static int hidden = 3;
        const int table[3] = {1, 2, 3};
        __thread int mine = 4;
        extern int far(int);
        __attribute__((weak)) int soft(int it) { return it + hidden++; }
        int near(int it) { return far(it) + table[it] + counted++ + mine; }
        __attribute__((constructor)) static void first(void) { counted = 1; }
        int uses(void) { return soft(1); }
    "#;

    /// The piece that others know by this name.
    fn called<'a>(object: &'a Object, name: &str) -> &'a Piece<'a> {
        let at = object.names.binary_search_by_key(&name, |it| it.0).unwrap_or_else(|_| panic!("there is no {name}"));
        &object.pieces[object.names[at].1.piece as usize]
    }

    /// Where the links of a piece lead: the names of what is in the file, and of what others define.
    fn leads<'a>(object: &'a Object, piece: &Piece) -> Vec<&'a str> {
        let links = &object.links[piece.links.start as usize..piece.links.end as usize];
        let name = |it: &Link| match it.to {
            To::Piece(piece) => object.pieces[piece as usize].name,
            To::Name(name) => object.wanted[name as usize],
            To::Nowhere => "",
        };
        let mut names: Vec<_> = links.iter().map(name).filter(|it| !it.is_empty()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    #[test]
    fn each_piece_has_its_kind() {
        let bytes = object(CODE);
        let object = read(&bytes).unwrap();
        for (name, kind) in [
            ("near", Kind::Code),
            ("soft", Kind::Code),
            ("table", Kind::Constant),
            ("counted", Kind::State),
            ("mine", Kind::OfThread),
        ] {
            assert_eq!(called(&object, name).kind, kind, "{name}");
        }
    }

    #[test]
    fn a_piece_leads_to_all_that_it_names() {
        let bytes = object(CODE);
        let object = read(&bytes).unwrap();
        let near = leads(&object, called(&object, "near"));
        assert!(["counted", "far", "mine", "table"].iter().all(|it| near.contains(it)), "{near:?}");
        // The linker may take the one of another file.
        assert_eq!(leads(&object, called(&object, "uses")), ["soft"]);
        assert!(object.wanted.contains(&"soft"));
    }

    #[test]
    fn data_that_only_a_file_of_c_has_gets_no_name() {
        let bytes = object(CODE);
        let object = read(&bytes).unwrap();
        let soft = called(&object, "soft");
        let states = object.links[soft.links.start as usize..soft.links.end as usize].iter().filter_map(|it| {
            let To::Piece(piece) = it.to else { return None };
            Some(&object.pieces[piece as usize]).filter(|it| it.kind == Kind::State)
        });
        let states: Vec<_> = states.collect();
        assert!(!states.is_empty() && states.iter().all(|it| it.name.is_empty()), "{states:?}");
    }

    /// Without that, every format string of a file would count for whoever has one.
    #[test]
    fn a_text_does_not_lead_to_the_ones_next_to_it() {
        let bytes = object("const char *a(void) { return \"first\"; } const char *b(void) { return \"second\"; }");
        let object = read(&bytes).unwrap();
        let texts = |name| {
            let piece = called(&object, name);
            let links = &object.links[piece.links.start as usize..piece.links.end as usize];
            let bytes = links.iter().filter_map(|it| if let To::Piece(it) = it.to { Some(it) } else { None });
            let pieces = bytes.map(|it| &object.pieces[it as usize]).filter(|it| it.section.contains("str"));
            pieces.map(|it| String::from_utf8_lossy(it.bytes).replace('\0', "")).collect::<Vec<_>>()
        };
        // One link can be two halves of the same place.
        assert!(!texts("a").is_empty() && texts("a").iter().all(|it| it == "first"), "{:?}", texts("a"));
        assert!(!texts("b").is_empty() && texts("b").iter().all(|it| it == "second"), "{:?}", texts("b"));
    }

    #[test]
    fn a_number_that_other_files_know_by_a_name_is_an_error() {
        let mark = if cfg!(target_os = "macos") { "_" } else { "" };
        let code = format!("__asm__(\".globl {mark}many\\n{mark}many = 7\"); int a(void) {{ return 1; }}");
        assert_eq!(read(&object(&code)).unwrap_err(), "its name many is a number");
    }

    #[test]
    fn code_that_calls_the_system_by_itself_is_seen() {
        let call = if cfg!(target_arch = "x86_64") { "syscall" } else { "svc #0x80" };
        let bytes = object(&format!("int a(void) {{ __asm__(\"{call}\"); return 1; }} int b(void) {{ return 2; }}"));
        let object = read(&bytes).unwrap();
        let calls = |name| has_system_call(called(&object, name).bytes, object.is_x86);
        assert!(calls("a") && !calls("b"));
    }

    /// Whatever this machine is: nothing, and then the call.
    #[test]
    fn a_call_of_the_system_is_seen_in_the_code_of_both_machines() {
        let (arm, x86) = ([0x1f, 0x20, 0x03, 0xd5, 0x01, 0x10, 0x00, 0xd4], [0x90, 0x0f, 0x05]);
        assert!(has_system_call(&arm, false) && has_system_call(&x86, true));
        assert!(!has_system_call(&arm[..4], false) && !has_system_call(&x86[..1], true));
    }

    #[test]
    fn what_runs_by_itself_is_found_without_a_name() {
        let bytes = object(CODE);
        assert!(has_found(&bytes).unwrap());
        let object = read(&bytes).unwrap();
        let leads: Vec<_> = object.found.iter().flat_map(|it| leads(&object, &object.pieces[*it as usize])).collect();
        assert_eq!(leads, ["first"]);
        assert!(!has_found(&self::object("int a(void) { return 1; }")).unwrap());
    }

    /// What a C compiler writes for older systems, and what runs at the end.
    #[cfg(target_os = "linux")]
    #[test]
    fn every_table_of_functions_that_the_system_runs_is_found() {
        for section in [".fini_array", ".ctors", ".dtors"] {
            let mark = format!("__attribute__((section(\"{section}\"), used))");
            let bytes = object(&format!("static void it(void) {{}} {mark} static void (*table)(void) = it;"));
            assert!(has_found(&bytes).unwrap(), "{section}");
        }
    }

    #[test]
    fn whatever_is_damaged_is_an_error_or_something_else() {
        chispa_vandal::read_damaged(&[object(CODE)], |bytes| {
            let Ok(object) = read(bytes) else { return };
            // What it says has to be there, because whoever reads it trusts that.
            for link in &object.links {
                match link.to {
                    To::Piece(piece) => assert!((piece as usize) < object.pieces.len()),
                    To::Name(name) => assert!((name as usize) < object.wanted.len()),
                    To::Nowhere => {}
                }
            }
            assert!(object.names.iter().all(|it| (it.1.piece as usize) < object.pieces.len()));
        });
    }
}
