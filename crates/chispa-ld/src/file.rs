//! One object file, cut into the pieces that a linker moves.
//!
//! A compiler marks its files as ready to be cut at every name that they define. Here each file is read once, and what
//! stays is what everybody who uses it has to know: where its pieces are, what names they have and what they refer to.
//! The bytes of the file are not here. Every place is a distance from their start.

use std::fmt::Display;
use std::num::NonZeroU64;
use std::ops::Range;

use object::macho::{self, MachHeader64, Nlist64, Relocation, RelocationInfo, Section64, SymbolDesc, SymtabCommand};
use object::read::StringTable;
use object::read::macho::{MachHeader, Nlist, Section as _, Segment};

use crate::exits::{self, Exit, Frame, Table};
use crate::number::number;
use crate::part::Part;
use crate::references::{self, Reference};
use crate::sections::{Cut, Use};
use crate::{ENDIAN, LittleEndian, Reason, source};

/// What everybody who uses an object file has to know of it.
#[derive(Debug, Default)]
pub(crate) struct File {
    /// By section, and in each one by address.
    pub pieces: Vec<Piece>,
    /// The names of the pieces, in the same order.
    pub names: Vec<Name>,
    /// What the pieces refer to, from the first byte of each one to the last.
    pub references: Vec<Reference>,
    /// The names that somebody else has to define.
    pub wanted: Vec<Wanted>,
    /// How to leave the code of the pieces, in the same order.
    pub exits: Vec<Exit>,
    /// The details of some of them.
    pub frames: Vec<Frame>,
    /// The path of its source, for debuggers. Nothing if it says nothing for them.
    pub source: Option<Result<Vec<u8>, Reason>>,
}

/// What a linker moves as one: a function, a variable, a text.
#[derive(Debug)]
pub(crate) struct Piece {
    pub part: Part,
    /// Where its bytes are in the file. Those that are all zero are nowhere.
    pub start: u32,
    pub size: u32,
    pub align: Align,
    pub names: Range<u32>,
    pub references: Range<u32>,
    pub exits: Range<u32>,
    /// The number of its bytes, if one like it can take its place. Texts and numbers have no address that counts.
    pub content: Option<NonZeroU64>,
    /// Whether the compiler expects that it hardly ever runs. Such functions go together, at the end.
    pub is_cold: bool,
    /// Whether it stays even if nobody refers to it.
    pub is_kept: bool,
}

/// Where something can start: a distance from any multiple of a power of two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Align {
    pub power: u8,
    pub distance: u32,
}

/// A name that this file defines.
#[derive(Debug, Clone)]
pub(crate) struct Name {
    pub text: Text,
    /// Who else can use it.
    pub reach: Reach,
    /// Whether other images can have another one that takes its place.
    pub is_replaceable: bool,
    pub at: Point,
}

/// Who can use a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// Only its file.
    File,
    /// All the files of the same program.
    Program,
    /// Other images too.
    Everybody,
}

/// A name that somebody else has to define.
#[derive(Debug)]
pub(crate) struct Wanted {
    pub text: Text,
    /// Whether the program can start without it.
    pub is_optional: bool,
}

/// Where the bytes of a name are in the file, and their number. Names that only one file knows have none: nobody looks
/// for them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Text {
    pub start: u32,
    pub size: u32,
    pub number: u64,
}

/// A place in a file: one of its pieces, and how far from its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Point {
    pub piece: u32,
    pub distance: i32,
}

/// What a symbol of an object file stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum To {
    Here(Point),
    /// One of the names that the file wants.
    Wanted(u32),
}

/// A section that is for the program.
pub(crate) struct Section<'a> {
    pub name: String,
    pub part: Part,
    cut: Cut,
    /// The file has addresses of its own, and symbols and some references use them.
    pub address: Range<u32>,
    power: u8,
    start: u32,
    pub relocations: &'a [Relocation<LittleEndian>],
    is_kept: bool,
    /// Its pieces.
    pub pieces: Range<u32>,
}

/// An object file while it is read.
pub(crate) struct Reader<'a> {
    pub bytes: &'a [u8],
    /// All its sections, as they are in the file.
    all: &'a [Section64<LittleEndian>],
    /// By the number that symbols and references use, from 1. Those that are not for the program are nothing.
    sections: Vec<Option<Section<'a>>>,
    symbols: &'a [Nlist64<LittleEndian>],
    strings: StringTable<'a>,
    strings_start: u32,
    /// Whether each name starts a piece. If not, all of a section goes together.
    can_be_cut: bool,
    /// What each symbol stands for.
    targets: Vec<Option<To>>,
    /// The two tables that say how to leave the code.
    pub exits: Table<'a>,
    pub frames: Table<'a>,
}

/// A symbol that is somewhere in the file.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Mark {
    section: usize,
    address: u32,
    symbol: usize,
}

impl File {
    /// Reads all of it.
    pub fn read(bytes: &[u8]) -> Result<Self, Reason> {
        let mut reader = Reader::new(bytes)?;
        let mut file = Self::default();
        let marks = reader.read_symbols(&mut file)?;
        for section in 1..=reader.sections.len() {
            let start = marks.partition_point(|it| it.section < section);
            let own = &marks[start..marks.partition_point(|it| it.section <= section)];
            reader.cut(section, own, &mut file)?;
        }
        for section in reader.sections.iter().flatten() {
            references::read(&reader, section, &mut file)?;
        }
        exits::read(&reader, &mut file)?;
        file.source = source::read(|name| reader.for_debuggers(name));
        Ok(file)
    }

    /// The names of a piece.
    pub fn names_of(&self, piece: &Piece) -> &[Name] {
        &self.names[piece.names.start as usize..piece.names.end as usize]
    }

    /// What a piece refers to.
    pub fn references_of(&self, piece: &Piece) -> &[Reference] {
        &self.references[piece.references.start as usize..piece.references.end as usize]
    }

    /// How to leave a piece. If it has several functions, each one has its own way.
    pub fn exits_of(&self, piece: &Piece) -> &[Exit] {
        &self.exits[piece.exits.start as usize..piece.exits.end as usize]
    }

    /// How many bytes there are from a name to the next one of its piece, or to the end.
    pub fn size_of(&self, name: &Name) -> u32 {
        let piece = &self.pieces[name.at.piece as usize];
        let names = self.names_of(piece);
        let next = names.get(names.partition_point(|it| it.at.distance <= name.at.distance));
        (next.map_or(piece.size as i32, |it| it.at.distance) - name.at.distance) as u32
    }

    /// Where the functions of a piece of code start. There is only one, but in a file that cannot be cut every name is
    /// one more.
    pub fn functions_of(&self, piece: &Piece) -> impl Iterator<Item = i32> {
        let mut last = None;
        let starts = std::iter::once(0).chain(self.names_of(piece).iter().map(|it| it.at.distance));
        // What has no size is no function.
        starts.filter(move |it| *it < piece.size as i32 && last.replace(*it) != Some(*it))
    }
}

impl Piece {
    /// Its bytes, of those of its file.
    pub fn bytes<'a>(&self, file: &'a [u8]) -> &'a [u8] {
        if self.part.is_zeros() { &[] } else { &file[self.start as usize..][..self.size as usize] }
    }
}

impl Text {
    /// Its letters, of the bytes of its file.
    pub fn of<'a>(&self, file: &'a [u8]) -> &'a [u8] {
        &file[self.start as usize..][..self.size as usize]
    }
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, Reason> {
        // Everything here counts with 32 bits, and with signs.
        if bytes.len() > i32::MAX as usize {
            return Err("it is too big".into());
        }
        let header = MachHeader64::<LittleEndian>::parse(bytes, 0).map_err(|_| "it is not an object file")?;
        let (cpu, kind) = (header.cputype(ENDIAN), header.filetype(ENDIAN));
        if cpu != macho::CPU_TYPE_ARM64 || header.cpusubtype.get(ENDIAN).0 != 0 || kind != macho::MH_OBJECT {
            return Err("it is not an object file for arm64".into());
        }
        let flags = header.flags(ENDIAN);
        if flags.0 & !macho::MH_SUBSECTIONS_VIA_SYMBOLS.0 != 0 {
            return Err(format!("we do not know what the flags {flags:#x} of its header are for"));
        }
        let mut reader = Self {
            bytes,
            all: &[],
            sections: Vec::new(),
            symbols: &[],
            strings: StringTable::default(),
            strings_start: 0,
            can_be_cut: flags.0 != 0,
            targets: Vec::new(),
            exits: Table::default(),
            frames: Table::default(),
        };
        let mut commands = header.load_commands(ENDIAN, bytes, 0).map_err(unreadable)?;
        while let Some(command) = commands.next().map_err(unreadable)? {
            match command.cmd() {
                macho::LC_SEGMENT_64 => {
                    let Some((segment, sections)) = command.segment_64().map_err(unreadable)? else { continue };
                    reader.read_sections(segment.sections(ENDIAN, sections).map_err(unreadable)?)?;
                }
                macho::LC_SYMTAB => {
                    let Some(table) = command.symtab().map_err(unreadable)? else { continue };
                    reader.read_table(table)?;
                }
                // Tables of code that is not code, which nobody could find if we lose them.
                macho::LC_DATA_IN_CODE => {
                    let table: &macho::LinkeditDataCommand<_> = command.data().map_err(unreadable)?;
                    if table.datasize.get(ENDIAN) != 0 {
                        return Err("it has data in the middle of its code".into());
                    }
                }
                // A file for a telephone has the same instructions, and expects another system.
                macho::LC_BUILD_VERSION => {
                    let version: &macho::BuildVersionCommand<_> = command.data().map_err(unreadable)?;
                    if version.platform.get(ENDIAN) != macho::PLATFORM_MACOS {
                        return Err("it is not for macOS".into());
                    }
                }
                it if HARMLESS.contains(&it) => {}
                it => return Err(format!("we do not know what its command {} is for", it.0)),
            }
        }
        Ok(reader)
    }

    fn read_sections(&mut self, sections: &'a [Section64<LittleEndian>]) -> Result<(), Reason> {
        if !self.sections.is_empty() {
            return Err("it has two lists of sections".into());
        }
        self.all = sections;
        // A damaged file could say the same bytes again and again, and we would believe that there is more than there
        // is.
        let mut size = 0;
        for section in sections {
            let name = format!("{},{}", lossy(section.segment_name()), lossy(section.name()));
            let own = Use::of(section).ok_or_else(|| format!("we do not know what its section {name} is for"))?;
            if own == Use::Nothing {
                self.sections.push(None);
                continue;
            }
            let table = self.table(section, &name)?;
            size += table.content.len() + size_of_val(table.notes);
            let before = match own {
                Use::Exits => std::mem::replace(&mut self.exits, table),
                Use::Frames => std::mem::replace(&mut self.frames, table),
                Use::Program(..) | Use::Nothing => Table::default(),
            };
            if size > self.bytes.len() || !before.content.is_empty() {
                return Err(format!("its section {name} is there twice, or on top of another one"));
            }
            self.sections.push(match own {
                Use::Program(part, cut) => Some(self.section(section, name, &table, (part, cut))?),
                _ => None,
            });
        }
        Ok(())
    }

    /// What there is in a section, whatever it is for.
    fn table(&self, section: &'a Section64<LittleEndian>, name: &str) -> Result<Table<'a>, Reason> {
        let (start, address) = (section.offset.get(ENDIAN), section.addr.get(ENDIAN));
        // Everything here counts with 32 bits, and with signs.
        let end = address.checked_add(section.size.get(ENDIAN)).filter(|it| *it <= i32::MAX as u64);
        end.ok_or_else(|| format!("its section {name} is too big"))?;
        let content = section.data(ENDIAN, self.bytes, start.into());
        let content = content.map_err(|_| format!("its section {name} is not in the file"))?;
        let notes = section.relocations(ENDIAN, self.bytes).map_err(unreadable)?;
        Ok(Table { start, address, content, notes })
    }

    fn section(
        &self,
        section: &Section64<LittleEndian>,
        name: String,
        table: &Table<'a>,
        (part, cut): (Part, Cut),
    ) -> Result<Section<'a>, Reason> {
        let (size, power) = (section.size.get(ENDIAN) as u32, section.align.get(ENDIAN));
        if power > crate::part::PAGE.ilog2() {
            return Err(format!("its section {name} wants to start at a multiple of 2^{power}"));
        }
        if part.is_zeros() && !table.notes.is_empty() {
            return Err(format!("its section {name} says that it is zero, and it has addresses"));
        }
        let address = table.address as u32;
        Ok(Section {
            name,
            part,
            cut,
            address: address..address + size,
            power: power as u8,
            // What is zero has no bytes, and then each piece counts from the first.
            start: if part.is_zeros() { 0 } else { table.start },
            relocations: table.notes,
            is_kept: section.flags.get(ENDIAN).0 & macho::S_ATTR_NO_DEAD_STRIP.0 != 0 || part == Part::Starts,
            pieces: 0..0,
        })
    }

    fn read_table(&mut self, table: &SymtabCommand<LittleEndian>) -> Result<(), Reason> {
        if !self.symbols.is_empty() {
            return Err("it has two lists of names".into());
        }
        let symbols = table.symbols::<MachHeader64<_>, _>(ENDIAN, self.bytes).map_err(unreadable)?;
        self.strings = symbols.strings();
        self.strings_start = table.stroff.get(ENDIAN);
        self.symbols = symbols.symbols();
        Ok(())
    }

    /// Reads all the names, and sorts those of the file by where they are.
    fn read_symbols(&mut self, file: &mut File) -> Result<Vec<Mark>, Reason> {
        let mut marks = Vec::with_capacity(self.symbols.len());
        self.targets = vec![None; self.symbols.len()];
        for (at, symbol) in self.symbols.iter().enumerate() {
            let (name, desc) = (self.name_of(symbol)?, symbol.n_desc(ENDIAN));
            let wrong = |what: &str| Err(format!("{what} {}", lossy(name)));
            if symbol.is_stab() {
                return wrong("it has notes of another linker for debuggers, such as");
            } else if MADE_UP.iter().any(|it| name.starts_with(it)) {
                return wrong("it looks at the program with");
            }
            match symbol.n_type().typ() {
                macho::N_UNDF if symbol.n_value(ENDIAN) == 0 => {
                    self.targets[at] = Some(To::Wanted(file.wanted.len() as u32));
                    let text = self.text(symbol, name, true);
                    file.wanted.push(Wanted { text, is_optional: has(desc, macho::N_WEAK_REF) });
                }
                macho::N_UNDF => return wrong("several files can define"),
                macho::N_SECT if has(desc, macho::N_SYMBOL_RESOLVER) => {
                    return wrong("the loader chooses what this is when the program starts:");
                }
                macho::N_SECT if has(desc, macho::N_ALT_ENTRY) => {
                    return wrong("this is in the middle of something else:");
                }
                macho::N_SECT => marks
                    .push(self.mark(at, symbol).ok_or_else(|| format!("{} is outside of its section", lossy(name)))?),
                _ => return wrong("we do not know what kind of name this is:"),
            }
        }
        // Without the ones that are in sections that nobody needs. If somebody refers to them, there is a reason.
        marks.retain(|it: &Mark| self.sections[it.section - 1].is_some());
        marks.sort_unstable();
        Ok(marks)
    }

    /// Where a symbol is. Nothing if it is not in its section. At the end is fine: something without a size can be
    /// there.
    fn mark(&self, at: usize, symbol: &Nlist64<LittleEndian>) -> Option<Mark> {
        let section = usize::from(symbol.n_sect());
        let own = self.sections.get(section.checked_sub(1)?)?;
        let address = u32::try_from(symbol.n_value(ENDIAN)).ok()?;
        let is_inside = |it: &Section| (it.address.start..=it.address.end).contains(&address);
        own.as_ref().is_none_or(is_inside).then_some(Mark { section, address, symbol: at })
    }

    /// Cuts a section into pieces, and gives each one its names.
    fn cut(&mut self, section: usize, marks: &[Mark], file: &mut File) -> Result<(), Reason> {
        let Some(mut own) = self.sections[section - 1].take() else { return Ok(()) };
        let first = file.pieces.len();
        if !own.address.is_empty() || !marks.is_empty() {
            let cuts = self.cuts(&own, marks)?;
            let ends = cuts.iter().skip(1).copied().chain([own.address.end]);
            for (start, end) in cuts.iter().copied().zip(ends) {
                file.pieces.push(self.piece(&own, start..end));
            }
        }
        own.pieces = first as u32..file.pieces.len() as u32;
        let mut piece = first;
        let address = |piece: &Piece| own.address.start + (piece.start - own.start);
        for mark in marks {
            while file.pieces.get(piece + 1).is_some_and(|it| address(it) <= mark.address) {
                piece += 1;
            }
            let distance = (mark.address - address(&file.pieces[piece])) as i32;
            self.name(mark.symbol, Point { piece: piece as u32, distance }, file)?;
        }
        self.sections[section - 1] = Some(own);
        Ok(())
    }

    /// The addresses where the pieces of a section start.
    fn cuts(&self, section: &Section, marks: &[Mark]) -> Result<Vec<u32>, Reason> {
        let address = &section.address;
        let mut cuts = vec![address.start];
        match section.cut {
            Cut::Names if !self.can_be_cut => {}
            Cut::Names => {
                cuts.extend(marks.iter().map(|it| it.address));
                cuts.dedup();
            }
            Cut::Texts => {
                let content = self.content(section);
                if content.last().is_some_and(|it| *it != 0) {
                    return Err(format!("the last text of its section {} has no end", section.name));
                }
                let ends = content.iter().enumerate().filter(|(_, it)| **it == 0);
                cuts.extend(ends.map(|(at, _)| address.start + at as u32 + 1).filter(|it| *it < address.end));
            }
            Cut::Numbers(size) | Cut::Every(size) => {
                if !address.len().is_multiple_of(size as usize) {
                    return Err(format!("the last piece of its section {} is not whole", section.name));
                }
                cuts.extend(address.clone().step_by(size as usize).skip(1));
            }
        }
        Ok(cuts)
    }

    fn piece(&self, section: &Section, address: Range<u32>) -> Piece {
        let align = match section.cut.power() {
            Some(power) => Align { power, distance: 0 },
            None => Align { power: section.power, distance: address.start % (1 << section.power) },
        };
        let mut piece = Piece {
            part: section.part,
            start: section.start + (address.start - section.address.start),
            size: address.len() as u32,
            align,
            names: 0..0,
            references: 0..0,
            exits: 0..0,
            content: None,
            is_cold: false,
            is_kept: section.is_kept,
        };
        if section.cut.is_by_content() {
            piece.content = NonZeroU64::new(number(piece.bytes(self.bytes)) | 1);
        }
        piece
    }

    /// Gives a name to a piece.
    fn name(&mut self, symbol: usize, at: Point, file: &mut File) -> Result<(), Reason> {
        self.targets[symbol] = Some(To::Here(at));
        let symbol = &self.symbols[symbol];
        let reach = reach(symbol);
        let next = file.names.len() as u32;
        let text = self.text(symbol, self.name_of(symbol)?, reach != Reach::File);
        let is_replaceable = reach == Reach::Everybody && has(symbol.n_desc(ENDIAN), macho::N_WEAK_DEF);
        file.names.push(Name { text, reach, is_replaceable, at });
        let piece = &mut file.pieces[at.piece as usize];
        let first = if piece.names.is_empty() { next } else { piece.names.start };
        piece.names = first..next + 1;
        piece.is_cold |= piece.part == Part::Code && has(symbol.n_desc(ENDIAN), macho::N_COLD_FUNC);
        piece.is_kept |= has(symbol.n_desc(ENDIAN), macho::N_NO_DEAD_STRIP);
        Ok(())
    }

    /// The letters of a name.
    fn name_of(&self, symbol: &Nlist64<LittleEndian>) -> Result<&'a [u8], Reason> {
        symbol.name(ENDIAN, self.strings).map_err(unreadable)
    }

    /// Where the letters of a name are.
    fn text(&self, symbol: &Nlist64<LittleEndian>, name: &[u8], is_for_others: bool) -> Text {
        let start = self.strings_start + symbol.n_strx(ENDIAN);
        Text { start, size: name.len() as u32, number: if is_for_others { number(name) } else { 0 } }
    }

    /// What the symbol of a note stands for. Nothing if it is not for the program.
    pub fn target(&self, note: RelocationInfo) -> Option<To> {
        self.targets.get(note.r_symbolnum as usize).copied().flatten()
    }

    /// The section where a symbol is, and its address. Nothing if it is in another file.
    pub fn symbol(&self, number: u32) -> Option<(usize, u64)> {
        let symbol = self.symbols.get(number as usize).filter(|it| it.is_definition())?;
        Some((symbol.n_sect().into(), symbol.n_value(ENDIAN)))
    }

    /// The bytes of a section that no linker copies. There are none if it is not there.
    fn for_debuggers(&self, name: &str) -> &'a [u8] {
        let mut all = self.all.iter();
        let own = all.find(|it| it.segment_name() == b"__DWARF" && it.name() == name.as_bytes());
        let content = own.and_then(|it| it.data(ENDIAN, self.bytes, it.offset.get(ENDIAN).into()).ok());
        content.unwrap_or_default()
    }

    /// The bytes of a section.
    pub fn content(&self, section: &Section) -> &'a [u8] {
        &self.bytes[section.start as usize..][..section.address.len()]
    }

    /// The point of the file at an address of one of its sections. The end of a section is the end of its last piece.
    pub fn point(&self, section: usize, address: u64, file: &File) -> Option<Point> {
        let section = self.sections.get(section.checked_sub(1)?)?.as_ref()?;
        let from_start = u32::try_from(address).ok()?.checked_sub(section.address.start)?;
        let pieces = &file.pieces[section.pieces.start as usize..section.pieces.end as usize];
        let after = pieces.partition_point(|it| it.start - section.start <= from_start);
        let at = after.checked_sub(1).filter(|_| from_start <= section.address.len() as u32)?;
        let distance = (from_start - (pieces[at].start - section.start)) as i32;
        Some(Point { piece: section.pieces.start + at as u32, distance })
    }
}

/// Commands that say something about the file, and ask for nothing. What could be faster in the code of the file is one
/// of them, and we leave it as it is.
const HARMLESS: [macho::LoadCommandType; 3] =
    [macho::LC_DYSYMTAB, macho::LC_VERSION_MIN_MACOSX, macho::LC_LINKER_OPTIMIZATION_HINT];

/// How the names start that a linker makes up, about the program that they end up in. The last one is for the functions
/// of C++ that run at the end.
const MADE_UP: [&[u8]; 4] = [b"section$", b"segment$", b"__mh_", b"___dso_handle"];

fn has(desc: SymbolDesc, mark: SymbolDesc) -> bool {
    desc.0 & mark.0 != 0
}

fn reach(symbol: &Nlist64<LittleEndian>) -> Reach {
    match (symbol.n_type().is_ext(), symbol.n_type().is_pext()) {
        (false, _) => Reach::File,
        (true, true) => Reach::Program,
        (true, false) => Reach::Everybody,
    }
}

pub(crate) fn unreadable(problem: impl Display) -> Reason {
    format!("it makes no sense: {problem}")
}

pub(crate) fn lossy(text: &[u8]) -> String {
    String::from_utf8_lossy(text).into_owned()
}
