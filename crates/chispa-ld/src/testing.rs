//! Object files and libraries for the tests, made by hand on any system, and a way to look at the programs.

use std::ops::Range;

use object::macho::{self, MachHeader64, Nlist64, RelocationInfo, RelocationType, SymbolStab};
use object::read::macho::{
    DyldChainedFixups, Fixup, LoadCommandVariant, MachHeader, MachOFile64, MachOSection64, Nlist as _,
};
use object::{Object as _, ObjectSection, ObjectSymbol, bytes_of};

use crate::first::{First, Library, System};
use crate::{ENDIAN, Input, LittleEndian, Program, Reason};

/// Some instructions. Those with an address have none yet.
pub(crate) const RET: u32 = 0xd65f_03c0;
pub(crate) const BL: u32 = 0x9400_0000;
pub(crate) const ADRP: u32 = 0x9000_0000;
pub(crate) const ADD: u32 = 0x9100_0000;
pub(crate) const LDR: u32 = 0xf940_0000;

/// What a section of code says of itself, and what one for tools does.
pub(crate) const CODE: u32 = 0x8000_0400;
const DEBUG: u32 = 0x0200_0000;

/// Who can use a name, and what else its entry says: the mark for the kind, and those for the rest.
pub(crate) const LOCAL: (u8, u16) = (0, 0);
pub(crate) const HIDDEN: (u8, u16) = (0x11, 0);
pub(crate) const SHOWN: (u8, u16) = (1, 0);

/// An object file while it is made.
#[derive(Clone)]
pub(crate) struct Maker {
    pub flags: u32,
    sections: Vec<Section>,
    symbols: Vec<Symbol>,
    /// Commands besides the usual ones.
    pub commands: Vec<Vec<u8>>,
}

#[derive(Clone)]
struct Section {
    name: &'static str,
    flags: u32,
    power: u32,
    content: Vec<u8>,
    size: usize,
    notes: Vec<Note>,
}

#[derive(Clone)]
struct Note {
    at: u32,
    kind: RelocationType,
    to: To,
}

#[derive(Clone)]
enum To {
    Name(String),
    /// A section, from 1, and how far from its start.
    Section(u32, u64),
    /// What is added to the next one.
    Number(i32),
}

#[derive(Clone)]
struct Symbol {
    name: String,
    section: usize,
    at: u64,
    kind: (u8, u16),
}

/// How to leave a function: its name and its size, the encoding, and who cleans up with the name of the list for it.
#[derive(Clone, Copy)]
pub(crate) struct Exit<'a> {
    pub function: &'a str,
    pub size: u32,
    pub encoding: u32,
    pub cleanup: Option<(&'a str, &'a str)>,
}

/// The encoding that says that the details are somewhere else, and the one of a function that keeps nothing.
pub(crate) const DETAILS: u32 = 0x0300_0000;
pub(crate) const NOTHING: u32 = 0x0200_0000;

impl Maker {
    pub fn new() -> Self {
        let flags = macho::MH_SUBSECTIONS_VIA_SYMBOLS.0;
        Self { flags, sections: Vec::new(), symbols: Vec::new(), commands: Vec::new() }
    }

    /// Adds a section, like `__TEXT,__text`. What comes next is about it.
    pub fn section(mut self, name: &'static str, flags: u32, power: u32, content: &[u8]) -> Self {
        let (content, size) = (content.to_vec(), content.len());
        self.sections.push(Section { name, flags, power, content, size, notes: Vec::new() });
        self
    }

    /// Adds some functions, one after another.
    pub fn code(self, instructions: &[u32]) -> Self {
        let content: Vec<_> = instructions.iter().flat_map(|it| it.to_le_bytes()).collect();
        self.section("__TEXT,__text", CODE, 2, &content)
    }

    /// Adds a section that only has a size.
    pub fn zeros(mut self, name: &'static str, flags: u32, power: u32, size: usize) -> Self {
        self = self.section(name, flags, power, &[]);
        self.last().size = size;
        self
    }

    /// Gives a name to a place of the last section.
    pub fn name(mut self, name: &str, kind: (u8, u16), at: u64) -> Self {
        let section = self.sections.len();
        self.symbols.push(Symbol { name: name.into(), section, at, kind });
        self
    }

    /// Makes a place of the last section refer to a name. If nobody defines it, the file wants it.
    pub fn note(mut self, at: u32, kind: RelocationType, name: &str) -> Self {
        self.last().notes.push(Note { at, kind, to: To::Name(name.into()) });
        self
    }

    /// Says that the program can start without a name that nobody defines.
    pub fn optional(mut self, name: &str) -> Self {
        self.symbols.push(Symbol { name: name.into(), section: 0, at: 0, kind: (1, macho::N_WEAK_REF.0) });
        self
    }

    /// Adds something to the address that the next note is for.
    pub fn more(mut self, at: u32, more: i32) -> Self {
        self.last().notes.push(Note { at, kind: macho::ARM64_RELOC_ADDEND, to: To::Number(more) });
        self
    }

    /// Makes an address of the last section lead to a place of another section, without a name.
    pub fn place(mut self, at: u32, section: u32, distance: u64) -> Self {
        self.last().notes.push(Note { at, kind: macho::ARM64_RELOC_UNSIGNED, to: To::Section(section, distance) });
        self
    }

    /// Says which source it was made from, for debuggers: a folder, and a name in it.
    pub fn source(self, folder: &str, name: &str) -> Self {
        let mut entry = [&[4, 0, 0, 0, 0, 0, 8, 1][..], name.as_bytes(), &[0], folder.as_bytes(), &[0]].concat();
        entry.splice(0..0, (entry.len() as u32).to_le_bytes());
        // An entry of the kind that says so, with two texts.
        let shapes = [1, 0x11, 0, 0x03, 0x08, 0x1b, 0x08, 0, 0, 0];
        self.section("__DWARF,__debug_info", DEBUG, 0, &entry).section("__DWARF,__debug_abbrev", DEBUG, 0, &shapes)
    }

    /// Says how to leave some functions, in short.
    pub fn exits(mut self, all: &[Exit]) -> Self {
        let content = all.iter().flat_map(|it| [0, 0, it.size, it.encoding, 0, 0, 0, 0].map(u32::to_le_bytes));
        self = self.section("__LD,__compact_unwind", DEBUG, 3, content.collect::<Vec<_>>().as_flattened());
        for (at, exit) in (0..).step_by(32).zip(all) {
            self = self.note(at, macho::ARM64_RELOC_UNSIGNED, exit.function);
            // The details have it, if there are any.
            if let Some((personality, list)) = exit.cleanup.filter(|_| exit.encoding != DETAILS) {
                self = self.note(at + 16, macho::ARM64_RELOC_UNSIGNED, personality);
                self = self.note(at + 24, macho::ARM64_RELOC_UNSIGNED, list);
            }
        }
        self
    }

    /// Says all the details of how to leave some functions, those of each one after a part that nobody shares.
    pub fn frames(mut self, all: &[Exit]) -> Self {
        let (mut content, mut notes) = (Vec::<u8>::new(), Vec::new());
        for exit in all {
            let common = content.len();
            match exit.cleanup {
                None => content.extend(b"\x10\0\0\0\0\0\0\0\x01zR\0\x01\x78\x1e\x01\x10\x0c\x1f\0"),
                Some((personality, _)) => {
                    notes.push((common + 19, macho::ARM64_RELOC_POINTER_TO_GOT, personality));
                    content.extend(b"\x18\0\0\0\0\0\0\0\x01zPLR\0\x01\x78\x1e\x07\x9b\0\0\0\0\x10\x10\x0c\x1f\0");
                }
            }
            let start = content.len();
            let mut frame = ((start + 4 - common) as u32).to_le_bytes().to_vec();
            // What is stored counts from the start of the section, and that is what the first note takes away.
            let mut leads_to = |frame: &mut Vec<u8>, name| {
                let place = start + 4 + frame.len();
                notes.push((place, macho::ARM64_RELOC_SUBTRACTOR, "ltmp"));
                notes.push((place, macho::ARM64_RELOC_UNSIGNED, name));
                frame.extend((place as u64).wrapping_neg().to_le_bytes());
            };
            leads_to(&mut frame, exit.function);
            frame.extend(u64::from(exit.size).to_le_bytes());
            frame.push(if exit.cleanup.is_some() { 8 } else { 0 });
            if let Some((_, list)) = exit.cleanup {
                leads_to(&mut frame, list);
            }
            // After its first instruction it has moved the stack by 16 bytes.
            frame.extend([0x44, 0x0e, 0x10]);
            frame.resize((frame.len() + 4).next_multiple_of(8) - 4, 0);
            content.extend((frame.len() as u32).to_le_bytes());
            content.extend(frame);
        }
        self = self.section("__TEXT,__eh_frame", 0x6800_000b, 3, &content).name("ltmp", LOCAL, 0);
        for (at, kind, name) in notes {
            self = self.note(at as u32, kind, name);
        }
        self
    }

    fn last(&mut self) -> &mut Section {
        self.sections.last_mut().expect("there is a section")
    }

    /// The bytes of the file.
    pub fn bytes(&self) -> Vec<u8> {
        let mut symbols = self.symbols.clone();
        let is_name = |it: &Note| if let To::Name(name) = &it.to { Some(name.clone()) } else { None };
        for name in self.sections.iter().flat_map(|it| &it.notes).filter_map(is_name) {
            if !symbols.iter().any(|it| it.name == name) {
                symbols.push(Symbol { name, section: 0, at: 0, kind: SHOWN });
            }
        }
        let mut address = 0;
        let addresses: Vec<u64> = self.sections.iter().map(|it| next(&mut address, it.size as u64, it.power)).collect();
        let (size, count) = (72 + 80 * self.sections.len(), 2 + self.commands.len());
        let commands = size + 24 + self.commands.iter().map(Vec::len).sum::<usize>();

        // What the header talks of comes after it, one after another.
        let start = 32 + commands;
        let (mut rest, mut headers) = (Vec::new(), Vec::new());
        for (section, own) in self.sections.iter().zip(&addresses) {
            let (segment, name) = section.name.split_once(',').expect("a segment and a section");
            let mut content = section.content.clone();
            let mut notes = Vec::<u8>::new();
            for note in &section.notes {
                if let To::Section(to, distance) = note.to {
                    let place = addresses[to as usize - 1] + distance;
                    content[note.at as usize..][..8].copy_from_slice(&place.to_le_bytes());
                }
                notes.extend(bytes_of(&note.info(&symbols).relocation(ENDIAN)));
            }
            let offset = start + rest.len();
            rest.extend(content);
            let reloff = start + rest.len();
            headers.extend([padded(name), padded(segment)].concat());
            headers.extend([*own, section.size as u64].map(u64::to_le_bytes).concat());
            let count = section.notes.len() as u32;
            let words = [offset as u32, section.power, reloff as u32, count, section.flags, 0, 0, 0];
            headers.extend(words.map(u32::to_le_bytes).concat());
            rest.extend(notes);
        }
        let (mut entries, mut texts) = (Vec::new(), vec![0]);
        for symbol in &symbols {
            let is_here = symbol.section > 0 && symbol.kind.0 & macho::N_ABS.0 == 0;
            let base = if is_here { addresses[symbol.section - 1] } else { 0 };
            let kind = if symbol.section > 0 { symbol.kind.0 | macho::N_SECT.0 } else { symbol.kind.0 };
            entries.extend((texts.len() as u32).to_le_bytes());
            entries.extend([kind, symbol.section as u8]);
            entries.extend(symbol.kind.1.to_le_bytes());
            entries.extend((base + symbol.at).to_le_bytes());
            texts.extend(symbol.name.as_bytes());
            texts.push(0);
        }
        let symoff = (start + rest.len()) as u32;
        let stroff = symoff + entries.len() as u32;

        let mut file = [0xfeed_facf, 0x0100_000c, 0, 1, count as u32, commands as u32, self.flags, 0]
            .map(u32::to_le_bytes)
            .concat();
        file.extend([0x19, size as u32].map(u32::to_le_bytes).concat());
        file.extend([0; 16]);
        file.extend([0, address, start as u64, rest.len() as u64].map(u64::to_le_bytes).concat());
        file.extend([7, 7, self.sections.len() as u32, 0].map(u32::to_le_bytes).concat());
        file.extend(headers);
        file.extend([2, 24, symoff, symbols.len() as u32, stroff, texts.len() as u32].map(u32::to_le_bytes).concat());
        file.extend(self.commands.concat());
        [file, rest, entries, texts].concat()
    }

    /// The file, as a linker reads it.
    pub fn input(&self, name: &str) -> Input {
        Input::read(name.into(), self.bytes()).unwrap()
    }
}

impl Note {
    fn info(&self, symbols: &[Symbol]) -> RelocationInfo {
        let (r_symbolnum, r_extern) = match &self.to {
            To::Name(name) => (symbols.iter().position(|it| it.name == *name).expect("it was added") as u32, true),
            To::Section(section, _) => (*section, false),
            To::Number(more) => (*more as u32 & 0x00ff_ffff, false),
        };
        let r_pcrel = [
            macho::ARM64_RELOC_BRANCH26,
            macho::ARM64_RELOC_PAGE21,
            macho::ARM64_RELOC_GOT_LOAD_PAGE21,
            macho::ARM64_RELOC_TLVP_LOAD_PAGE21,
            macho::ARM64_RELOC_POINTER_TO_GOT,
        ]
        .contains(&self.kind);
        let is_address = [macho::ARM64_RELOC_UNSIGNED, macho::ARM64_RELOC_SUBTRACTOR].contains(&self.kind);
        let r_length = if is_address { 3 } else { 2 };
        RelocationInfo { r_address: self.at, r_symbolnum, r_pcrel, r_length, r_extern, r_type: self.kind }
    }
}

/// Takes some bytes at a round address, and says where they are.
fn next(end: &mut u64, size: u64, power: u32) -> u64 {
    let start = end.next_multiple_of(1 << power);
    *end = start + size;
    start
}

fn padded(name: &str) -> [u8; 16] {
    std::array::from_fn(|at| name.as_bytes().get(at).copied().unwrap_or_default())
}

/// A library with some object files, and the list of the names that each one defines.
pub(crate) fn library(members: &[(&str, &Maker)]) -> Vec<u8> {
    let head = |name: &str, size: usize| format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{size:<10}`\n", 0, 0, 0, 644);
    let files: Vec<_> = members.iter().map(|it| it.1.bytes()).collect();
    let names: Vec<Vec<&str>> = members
        .iter()
        .map(|it| it.1.symbols.iter().filter(|it| it.kind.0 & 1 != 0).map(|it| it.name.as_str()).collect())
        .collect();
    let count = names.iter().flatten().count();
    let texts: String = names.iter().flatten().map(|it| format!("{it}\0")).collect();
    let list = (4 + 4 * count + texts.len()).next_multiple_of(2);
    let mut place = 8 + 60 + list;
    let mut content = (count as u32).to_be_bytes().to_vec();
    for (names, file) in names.iter().zip(&files) {
        names.iter().for_each(|_| content.extend((place as u32).to_be_bytes()));
        place += 60 + file.len().next_multiple_of(2);
    }
    content.extend(texts.as_bytes());
    content.resize(list, 0);
    let mut library = [&b"!<arch>\n"[..], head("/", list).as_bytes(), &content].concat();
    for ((name, _), file) in members.iter().zip(&files) {
        library.extend(head(&format!("{name}/"), file.len()).as_bytes());
        library.extend(file);
        library.resize(library.len().next_multiple_of(2), b'\n');
    }
    library
}

/// What Apple's linker says of a system with a few names.
pub(crate) fn first() -> First {
    let library = |name: &str| Library { name: name.into(), time: 2, current: 0x054c_0000, compatible: 0x1_0000 };
    let system = System { oldest: 0x000b_0000, known: 0x001b_0000, tools: vec![(3, 0x0530_0100)], source: Some(0) };
    let libraries = vec![library("/usr/lib/libSystem.B.dylib"), library("/usr/lib/libiconv.2.dylib")];
    let names = [
        ("_puts", 0),
        ("_exit", 0),
        ("_environ", 0),
        ("__tlv_bootstrap", 0),
        ("_personality", 0),
        ("_iconv", 1),
        ("__Znwm", 1),
    ];
    First { system, libraries, names: names.map(|it| (it.0.to_owned(), it.1)).into() }
}

/// A program in one part.
pub(crate) fn program<'a>(objects: &'a [&'a Input], libraries: &'a [&'a Input], first: &'a First) -> Program<'a> {
    let (name, run_paths) = ("program", &[]);
    Program { objects, libraries, shared: None, first, name, run_paths, is_for_debuggers: false }
}

/// Links some object files and libraries as one program.
pub(crate) fn link(objects: &[&Input], libraries: &[&Input]) -> Result<Linked, Reason> {
    crate::write(&program(objects, libraries, &first())).map(Linked::new)
}

/// What the index of a program says of how to leave a function.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Left {
    pub encoding: u32,
    /// Where the slot of who cleans up is, and the list for it.
    pub cleanup: Option<(u64, u64)>,
}

/// A program, to look at it.
pub(crate) struct Linked(pub Vec<u8>);

/// What the loader writes somewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Written {
    Own(u64),
    /// The number of a library, a name there, and what is added to it.
    Outside(u8, String, i64),
}

impl Linked {
    /// Takes a program that has nothing wrong. Without functions that know how to leave, nobody can say that all is
    /// right.
    pub fn new(bytes: Vec<u8>) -> Self {
        let report = chispa_image::check(&bytes, &mut chispa_image::ObjectFiles::default());
        assert!(report.broken.is_empty(), "{report:#?}");
        Self(bytes)
    }

    fn file(&self) -> MachOFile64<'_, LittleEndian> {
        MachOFile64::parse(&*self.0).unwrap()
    }

    /// Its sections, in order and with their size.
    pub fn sections(&self) -> Vec<(String, u64)> {
        let file = self.file();
        let name = |it: &MachOSection64<LittleEndian>| {
            format!("{},{}", it.segment_name().unwrap().unwrap(), it.name().unwrap())
        };
        file.sections().map(|it| (name(&it), it.size())).collect()
    }

    /// The address of a name of the program.
    pub fn symbol(&self, name: &str) -> Option<u64> {
        self.file().symbols().find(|it| it.is_definition() && it.name() == Ok(name)).map(|it| it.address())
    }

    /// All its names, in order.
    pub fn names(&self) -> Vec<String> {
        self.file().symbols().map(|it| it.name().unwrap().to_owned()).collect()
    }

    /// What it says to debuggers: the kind of each note, its name, its section and its value.
    pub fn notes(&self) -> Vec<(SymbolStab, String, u8, u64)> {
        let file = self.file();
        let table = file.macho_symbol_table();
        let name = |it: &Nlist64<_>| String::from_utf8(it.name(ENDIAN, table.strings()).unwrap().to_vec()).unwrap();
        let note = |it: &Nlist64<_>| Some((it.n_type.stab()?, name(it), it.n_sect, it.n_value.get(ENDIAN)));
        table.iter().filter_map(note).collect()
    }

    /// Where the loader looks for the libraries that say `@rpath`.
    pub fn run_paths(&self) -> Vec<String> {
        let (mut commands, mut paths) = (self.file().macho_load_commands().unwrap(), Vec::new());
        while let Some(command) = commands.next().unwrap() {
            if let LoadCommandVariant::Rpath(it) = command.variant().unwrap() {
                paths.push(String::from_utf8(command.string(ENDIAN, it.path).unwrap().to_vec()).unwrap());
            }
        }
        paths
    }

    /// The bytes at an address.
    pub fn at(&self, address: u64, size: usize) -> &[u8] {
        &self.0[(address - (1 << 32)) as usize..][..size]
    }

    pub fn word(&self, address: u64) -> u32 {
        u32::from_le_bytes(self.at(address, 4).try_into().unwrap())
    }

    /// Where a call leads.
    pub fn call(&self, address: u64) -> u64 {
        let steps = (self.word(address) << 6) as i32 >> 6;
        address.wrapping_add_signed(i64::from(steps) * 4)
    }

    /// Where an `adrp` and the instruction after it lead.
    pub fn pair(&self, address: u64) -> u64 {
        let (first, second) = (self.word(address), self.word(address + 4));
        let pages = (first >> 29 & 3) | (first >> 5 & 0x7_ffff) << 2;
        let page = (address & !0xfff).wrapping_add_signed(i64::from((pages << 11) as i32 >> 11) << 12);
        page + u64::from((second >> 10 & 0xfff) << crate::code::scale(second).unwrap())
    }

    /// What the index says of how to leave a function, from the entry that is for it.
    pub fn left(&self, function: u64) -> Left {
        let table = self.file().section_by_name("__unwind_info").unwrap().data().unwrap().to_vec();
        let word = |at: usize| u32::from_le_bytes(table[at..at + 4].try_into().unwrap());
        let address = |at: usize| (1 << 32) + u64::from(word(at));
        let (personalities, pages, count) = (word(12) as usize, word(20) as usize, word(24) as usize);
        let page = (0..count).map(|it| pages + it * 12).take_while(|it| address(*it) <= function).last().unwrap();
        let start = word(page + 4) as usize;
        assert_eq!((word(start), word(start + 4) & 0xffff), (2, 8), "the pages have two numbers for each entry");
        let entries = (0..word(start + 4) >> 16).map(|it| start + 8 + it as usize * 8);
        let encoding = word(entries.take_while(|it| address(*it) <= function).last().unwrap() + 4);
        let mut lists = (word(page + 8) as usize..word(page + 20) as usize).step_by(8);
        let cleanup = (encoding & 0x4000_0000 != 0).then(|| {
            let number = (encoding >> 28 & 3) as usize;
            let list = lists.find(|it| address(*it) == function).unwrap();
            (address(personalities + (number - 1) * 4), address(list + 4))
        });
        Left { encoding, cleanup }
    }

    /// Where a distance of 8 bytes leads, from the place where it is.
    pub fn away(&self, address: u64) -> u64 {
        address.wrapping_add(u64::from_le_bytes(self.at(address, 8).try_into().unwrap()))
    }

    /// Where a section starts.
    pub fn start(&self, section: &str) -> u64 {
        self.file().section_by_name(section).unwrap().address()
    }

    /// What the loader writes at an address.
    pub fn written(&self, address: u64) -> Option<Written> {
        let header = MachHeader64::<LittleEndian>::parse(&*self.0, 0).unwrap();
        let mut commands = header.load_commands(ENDIAN, &*self.0, 0).unwrap();
        let (mut segments, mut table) = (Vec::new(), None);
        while let Some(command) = commands.next().unwrap() {
            match command.variant().unwrap() {
                LoadCommandVariant::Segment64(it, _) => segments.push(it),
                LoadCommandVariant::LinkeditData(it) if command.cmd() == macho::LC_DYLD_CHAINED_FIXUPS => {
                    table = Some(DyldChainedFixups::parse(ENDIAN, it.data(ENDIAN, &*self.0).unwrap()).unwrap());
                }
                _ => {}
            }
        }
        let table = table.unwrap();
        let imports: Vec<_> = table.imports(ENDIAN).unwrap().map(Result::unwrap).collect();
        for chained in table.segments(ENDIAN).unwrap().map(Result::unwrap) {
            let segment = segments[chained.index() as usize];
            let start = segment.vmaddr.get(ENDIAN);
            let content = &self.0[segment.fileoff.get(ENDIAN) as usize..][..segment.filesize.get(ENDIAN) as usize];
            let mut fixups = chained.fixups(ENDIAN, 1 << 32, content);
            while let Some((offset, fixup)) = fixups.next().unwrap() {
                if start + offset != address {
                    continue;
                }
                return Some(match fixup {
                    Fixup::Rebase(it) => Written::Own((1 << 32) + it.target_offset),
                    Fixup::Bind(it) => {
                        let import = &imports[it.ordinal as usize];
                        let name = String::from_utf8(import.name.to_vec()).unwrap();
                        Written::Outside(import.dylib.0 as u8, name, import.addend + i64::from(it.addend))
                    }
                    _ => panic!("nobody wrote anything else"),
                });
            }
        }
        None
    }
}

/// The entries of all its names, and of what it says to debuggers between them.
pub(crate) fn entries(program: &[u8]) -> Vec<Nlist64<LittleEndian>> {
    MachOFile64::<LittleEndian>::parse(program).unwrap().macho_symbol_table().iter().copied().collect()
}

/// Where the table for the loader is in a program.
pub(crate) fn fixups(program: &[u8]) -> Range<usize> {
    let header = MachHeader64::<LittleEndian>::parse(program, 0).unwrap();
    let mut commands = header.load_commands(ENDIAN, program, 0).unwrap();
    while let Some(command) = commands.next().unwrap() {
        if let LoadCommandVariant::LinkeditData(it) = command.variant().unwrap()
            && command.cmd() == macho::LC_DYLD_CHAINED_FIXUPS
        {
            let start = it.dataoff.get(ENDIAN) as usize;
            return start..start + it.datasize.get(ENDIAN) as usize;
        }
    }
    panic!("it has none");
}

/// Changes a program that asks the system for a name: now it asks all images for another one, which is as long.
pub(crate) fn ask_weakly(program: &mut [u8], name: &str, other: &str) {
    assert_eq!(name.len(), other.len());
    let table = fixups(program);
    let table = &mut program[table];
    let word = |table: &[u8], at: usize| u32::from_le_bytes(*table[at..].first_chunk().unwrap());
    let (imports, names, count) = (word(table, 8) as usize, word(table, 12) as usize, word(table, 16) as usize);
    for at in (0..count).map(|it| imports + it * 8) {
        let text = names + (word(table, at) >> 9) as usize;
        if table[text..].starts_with(format!("{name}\0").as_bytes()) {
            table[at] = macho::BIND_SPECIAL_DYLIB_WEAK_LOOKUP.0 as u8;
            table[text..text + other.len()].copy_from_slice(other.as_bytes());
            return;
        }
    }
    panic!("it does not ask for {name}");
}
