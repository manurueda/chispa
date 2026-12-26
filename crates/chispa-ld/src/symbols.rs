//! The names of a program, for whoever looks at it: a debugger, a panic that says where it was, or the loader.
//!
//! First those that only the program knows, by where they are. Then those that it offers to others and those that it
//! takes from them, by name.
//!
//! Debuggers want much more than names, and that stays in the object files. After its own names a program can have
//! notes that say which files those are, and what of the program comes from each one.

use object::macho::{self, Nlist64, SymbolDesc, SymbolFlags, SymbolStab};
use object::{U16, U32, U64, bytes_of};

use crate::alive::Alive;
use crate::exports::Export;
use crate::file::{File, Name, Reach};
use crate::files::Files;
use crate::layout::Layout;
use crate::outside::Outside;
use crate::part::{BASE, Part};
use crate::{ENDIAN, LittleEndian, Program};

/// The table of names.
#[derive(Default)]
pub(crate) struct Symbols<'a> {
    /// One entry of 16 bytes for each name.
    pub entries: Vec<u8>,
    /// The letters of all of them. Each entry says where its own start.
    pub texts: Vec<u8>,
    /// How many names of each of the three kinds there are.
    pub own: u32,
    pub offered: u32,
    pub taken: u32,
    /// For each stub and then for each slot, the entry of its name.
    pub indirect: Vec<u8>,
    /// What the program offers, by name.
    pub exports: Vec<Export<'a>>,
}

/// Something of the program that has a name.
struct Own {
    /// A file, and one of its names.
    file: u32,
    name: u32,
    /// Where its letters are.
    text: u32,
    /// Where it is in the program.
    section: u8,
    place: u32,
}

/// The name that every program offers for its own first byte.
const HEADER: &[u8] = b"__mh_execute_header";

/// Where a text without letters is.
const NO_TEXT: u32 = 0;

impl<'a> Symbols<'a> {
    /// Collects the names of everything that is in a program.
    pub fn collect(
        program: &Program,
        (files, alive): (&Files<'a>, &Alive),
        outside: &Outside,
        layout: &Layout,
    ) -> Self {
        let mut symbols = Self { texts: vec![0], ..Self::default() };
        let mut offered = vec![(Export { name: HEADER, place: 0, is_of_thread: false }, 1, symbols.text(HEADER))];
        let mut all = Vec::new();
        for part in layout.sections() {
            let section = layout.section(part);
            for (file, name) in names(files, layout, part) {
                let (own, letters) = (files.name_at(file, name), files.text(file, name));
                let is_offered = own.reach == Reach::Everybody || alive.shown.contains(&(file, name));
                if !is_offered && !is_for_others(own, letters) {
                    continue;
                }
                let (text, place) = (symbols.text(letters), layout.place(files, file, own.at));
                all.push(Own { file, name, text, section, place });
                if is_offered {
                    // Some that a file keeps for its program are shown all the same.
                    let is_of_thread = part == Part::ThreadVariables;
                    offered.push((Export { name: letters, place, is_of_thread }, section, text));
                } else {
                    let hidden = if own.reach == Reach::Program { macho::N_PEXT } else { SymbolFlags(0) };
                    symbols.add(text, SymbolFlags(macho::N_SECT.0 | hidden.0), section, 0, BASE + u64::from(place));
                    symbols.own += 1;
                }
            }
        }
        if program.is_for_debuggers {
            symbols.add_sources(files, all);
        }
        offered.sort_unstable();
        for (export, section, text) in offered {
            // The loader itself refers to the header, whatever others do.
            let desc = if export.name == HEADER { macho::REFERENCED_DYNAMICALLY.0 } else { 0 };
            let kind = SymbolFlags(macho::N_SECT.0 | macho::N_EXT.0);
            symbols.add(text, kind, section, desc, BASE + u64::from(export.place));
            symbols.offered += 1;
            symbols.exports.push(export);
        }
        symbols.take(outside);
        symbols
    }

    /// Says which source each object file was made from, and what is in the program of those that say so.
    fn add_sources(&mut self, files: &Files, mut all: Vec<Own>) {
        all.retain(|it| files.all[it.file as usize].object.file.source.is_some() && it.is_for_debuggers(files));
        // The order of the files, and in each one the order that they have there.
        let mut order = vec![0; files.all.len()];
        files.order.iter().enumerate().for_each(|(at, file)| order[*file as usize] = at);
        all.sort_unstable_by_key(|it| (order[it.file as usize], it.name));
        if !all.is_empty() {
            // Apple's linker starts with the end of a file that is not there.
            self.note(macho::N_SO, NO_TEXT, 1, 0);
        }
        for own in all.chunk_by(|one, other| one.file == other.file) {
            let object = files.all[own[0].file as usize].object;
            let Some(Ok(source)) = &object.file.source else { unreachable!("nobody links a file that we do not know") };
            let folder = source.iter().rposition(|it| *it == b'/').map_or(0, |it| it + 1);
            for part in [&source[..folder], &source[folder..]] {
                let text = self.text(part);
                self.note(macho::N_SO, text, 0, 0);
            }
            let text = self.text(object.name.as_bytes());
            self.note(macho::N_OSO, text, 0, 0);
            own.iter().for_each(|it| self.add_one(object.file, it));
            self.note(macho::N_SO, NO_TEXT, 1, 0);
        }
    }

    /// Says where something of an object file is in the program.
    fn add_one(&mut self, file: &File, own: &Own) {
        let name = &file.names[own.name as usize];
        let place = BASE + u64::from(own.place);
        if file.pieces[name.at.piece as usize].part == Part::Code {
            self.note(macho::N_BNSYM, NO_TEXT, own.section, place);
            self.note(macho::N_FUN, own.text, own.section, place);
            self.note(macho::N_FUN, NO_TEXT, 0, file.size_of(name).into());
            self.note(macho::N_ENSYM, NO_TEXT, own.section, place);
        } else if name.reach == Reach::File {
            self.note(macho::N_STSYM, own.text, own.section, place);
        } else {
            // The table has it once more, and says there where it is.
            self.note(macho::N_GSYM, own.text, 0, 0);
        }
    }

    /// Adds a note for debuggers. The one of an object file could say when somebody wrote it. rustc asks Apple's linker
    /// to say zero there, so that the same files make the same program.
    fn note(&mut self, kind: SymbolStab, text: u32, section: u8, value: u64) {
        // All those of object files have this number.
        let desc = if kind == macho::N_OSO { 1 } else { 0 };
        self.add(text, SymbolFlags(kind.0), section, desc, value);
        self.own += 1;
    }

    /// Adds the names of other images, and says which one is behind each stub and each slot.
    fn take(&mut self, outside: &Outside) {
        let first = self.own + self.offered;
        for import in &outside.imports {
            let text = self.text(import.name);
            self.add(text, macho::N_EXT, 0, u16::from(import.library) << 8, 0);
            self.taken += 1;
        }
        let entries = || (first..).zip(&outside.imports);
        let stubs = entries().filter(|it| it.1.stub.is_some());
        let slots = entries().filter(|it| it.1.slot.is_some());
        // The rest of the slots are for something of the program itself. The loader finds that without a name.
        let own = outside.own.iter().map(|_| macho::INDIRECT_SYMBOL_LOCAL.0);
        self.indirect = stubs.chain(slots).map(|it| it.0).chain(own).flat_map(u32::to_le_bytes).collect();
    }

    fn add(&mut self, text: u32, kind: SymbolFlags, section: u8, desc: u16, value: u64) {
        let entry = Nlist64::<LittleEndian> {
            n_strx: U32::new(ENDIAN, text),
            n_type: kind,
            n_sect: section,
            n_desc: U16::new(ENDIAN, SymbolDesc(desc)),
            n_value: U64::new(ENDIAN, value),
        };
        self.entries.extend(bytes_of(&entry));
    }

    /// Adds some letters, and says where they are.
    fn text(&mut self, letters: &[u8]) -> u32 {
        let place = self.texts.len() as u32;
        self.texts.extend(letters);
        self.texts.push(0);
        place
    }
}

impl Own {
    /// Whether debuggers look for it. Nobody does for a text, nor for the list of what a function has to clean up.
    fn is_for_debuggers(&self, files: &Files) -> bool {
        let part = files.piece(self.file, files.name_at(self.file, self.name).at.piece).part;
        !matches!(part, Part::Texts | Part::Cleanups)
    }
}

/// The names of what is in a part, in order.
fn names(files: &Files, layout: &Layout, part: Part) -> impl Iterator<Item = (u32, u32)> {
    let pieces = &layout.pieces[part as usize];
    pieces.iter().flat_map(move |&(file, piece)| files.piece(file, piece).names.clone().map(move |it| (file, it)))
}

/// Whether anybody wants to know a name. Compilers mark those that are only between them and the linker.
fn is_for_others(name: &Name, text: &[u8]) -> bool {
    name.reach != Reach::File || !matches!(text.first(), Some(b'l' | b'L') | None)
}

/// Where each function starts, as the distance from the one before.
pub(crate) fn starts(files: &Files, layout: &Layout) -> Vec<u8> {
    let mut table = Vec::new();
    let mut last = 0;
    for (file, piece) in &layout.pieces[Part::Code as usize] {
        let start = layout.start(files, *file, *piece);
        let object = files.all[*file as usize].object.file;
        for distance in object.functions_of(files.piece(*file, *piece)) {
            let place = start.wrapping_add_signed(distance);
            table.extend(crate::exports::number((place - last).into(), 0));
            last = place;
        }
    }
    table.push(0);
    table
}
