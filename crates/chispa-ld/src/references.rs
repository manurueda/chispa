//! What the pieces of an object file refer to.
//!
//! Where a compiler does not know an address yet, it leaves a note for the linker: which bytes want it, what is there
//! and in what form. Each kind of note that we know is here, with the instructions where it makes sense.

use object::macho::{self, Relocation, RelocationInfo};

use crate::code;
use crate::file::{File, Point, Reader, Section, To};
use crate::part::Part;
use crate::{ENDIAN, LittleEndian, Reason};

/// Some bytes of a piece that want to know where something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reference {
    /// How far they are from the start of their piece.
    pub at: u32,
    pub form: Form,
    pub to: To,
    /// How far from there it wants to go.
    pub more: i32,
}

/// How a reference says where something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    /// A call, or a jump.
    Jump,
    /// The page, in an `adrp`.
    Page,
    /// The place in its page, in the instruction after it.
    Offset,
    /// The same two for a slot with the address, because it can be in another image.
    SlotPage,
    SlotOffset,
    /// The same two for a variable of which each thread has its own.
    ThreadPage,
    ThreadOffset,
    /// The whole address, which the loader adjusts.
    Address,
    /// How far something is from the start of what each new thread gets.
    ThreadDistance,
}

/// Reads what the pieces of a section refer to.
pub(crate) fn read(reader: &Reader, section: &Section, file: &mut File) -> Result<(), Reason> {
    let mut all = pairs(section.relocations)?;
    all.sort_by_key(|it| it.0.r_address);
    let mut piece = section.pieces.start;
    let mut end = 0;
    for (note, more) in all {
        let size = 1 << note.r_length;
        if note.r_address < end || note.r_address.saturating_add(size) > section.address.len() as u32 {
            return Err(format!("something in its section {} is on top of something else", section.name));
        }
        end = note.r_address + size;
        let first = file.pieces[section.pieces.start as usize].start;
        while piece + 1 < section.pieces.end && file.pieces[piece as usize + 1].start - first <= note.r_address {
            piece += 1;
        }
        let own = &file.pieces[piece as usize];
        let at = note.r_address - (own.start - first);
        if at + size > own.size {
            return Err(format!("a name of its section {} cuts an address in two", section.name));
        }
        // An address that is in two pages stops the program: the kernel adjusts one page at a time.
        if own.part != Part::Code && (own.align.power < 3 || !(own.align.distance + at).is_multiple_of(8)) {
            return Err(format!("an address of its section {} is at an odd place", section.name));
        }
        let reference = reference(reader, section, note, more, at, file)?;
        let next = file.references.len() as u32;
        let own = &mut file.pieces[piece as usize].references;
        *own = if own.start == own.end { next } else { own.start }..next + 1;
        file.references.push(reference);
    }
    Ok(())
}

/// The notes with what each one adds to the address, which is in a note of its own before it.
fn pairs(notes: &[Relocation<LittleEndian>]) -> Result<Vec<(RelocationInfo, i32)>, Reason> {
    let mut all = Vec::with_capacity(notes.len());
    let mut more = None;
    for note in notes {
        let note = note.info(ENDIAN);
        if note.r_type == macho::ARM64_RELOC_ADDEND && more.is_none() {
            // A number of 24 bits, and the highest one is the sign.
            more = Some((note.r_address, (note.r_symbolnum << 8) as i32 >> 8));
            continue;
        }
        let own = more.take();
        if own.is_some_and(|(address, _)| address != note.r_address || !takes_more(note)) {
            return Err("it adds something to an address that is not there".into());
        }
        all.push((note, own.map_or(0, |it| it.1)));
    }
    if more.is_some() { Err("it adds something to nothing".into()) } else { Ok(all) }
}

fn takes_more(note: RelocationInfo) -> bool {
    [macho::ARM64_RELOC_BRANCH26, macho::ARM64_RELOC_PAGE21, macho::ARM64_RELOC_PAGEOFF12].contains(&note.r_type)
}

fn reference(
    reader: &Reader,
    section: &Section,
    note: RelocationInfo,
    more: i32,
    at: u32,
    file: &File,
) -> Result<Reference, Reason> {
    let bytes = &reader.content(section)[note.r_address as usize..];
    let form = form(section.part, note, at).filter(|it| it.makes_sense(bytes)).ok_or_else(|| {
        format!("we do not know what the note {} of its section {} is for", note.r_type, section.name)
    })?;
    let (to, more) = match form {
        Form::Address | Form::ThreadDistance => {
            let stored = u64::from_le_bytes(*bytes.first_chunk().expect("form() has looked at its size"));
            address(reader, section, note, stored, file)?
        }
        _ => (target(reader, note)?, more),
    };
    if let To::Here(point) = to {
        check((form, more), point, file).map_err(|reason| format!("its section {} {reason}", section.name))?;
    }
    Ok(Reference { at, form, to, more })
}

/// What a note means, if it can be in this part.
fn form(part: Part, note: RelocationInfo, at: u32) -> Option<Form> {
    let is_code = part == Part::Code;
    match (note.r_type, note.r_length, note.r_pcrel, note.r_extern) {
        (macho::ARM64_RELOC_BRANCH26, 2, true, true) if is_code => Some(Form::Jump),
        (macho::ARM64_RELOC_PAGE21, 2, true, true) if is_code => Some(Form::Page),
        (macho::ARM64_RELOC_PAGEOFF12, 2, false, true) if is_code => Some(Form::Offset),
        (macho::ARM64_RELOC_GOT_LOAD_PAGE21, 2, true, true) if is_code => Some(Form::SlotPage),
        (macho::ARM64_RELOC_GOT_LOAD_PAGEOFF12, 2, false, true) if is_code => Some(Form::SlotOffset),
        (macho::ARM64_RELOC_TLVP_LOAD_PAGE21, 2, true, true) if is_code => Some(Form::ThreadPage),
        (macho::ARM64_RELOC_TLVP_LOAD_PAGEOFF12, 2, false, true) if is_code => Some(Form::ThreadOffset),
        // It has three numbers: a function that finds it, a key, and how far it is from the others.
        (macho::ARM64_RELOC_UNSIGNED, 3, false, _) if part == Part::ThreadVariables => match at {
            0 => Some(Form::Address),
            16 => Some(Form::ThreadDistance),
            _ => None,
        },
        (macho::ARM64_RELOC_UNSIGNED, 3, false, _) if part.takes_addresses() => Some(Form::Address),
        _ => None,
    }
}

impl Form {
    /// Whether what is there can hold it. Everything else would be changed into something else.
    fn makes_sense(self, bytes: &[u8]) -> bool {
        let instruction = || bytes.first_chunk().map_or(0, |it| u32::from_le_bytes(*it));
        match self {
            Self::Jump => code::is_jump(instruction()),
            Self::Page | Self::SlotPage | Self::ThreadPage => code::is_page(instruction()),
            Self::Offset => code::scale(instruction()).is_some(),
            Self::SlotOffset | Self::ThreadOffset => code::is_load(instruction()),
            Self::Address | Self::ThreadDistance => bytes.len() >= size_of::<u64>(),
        }
    }
}

/// What the symbol of a note stands for.
fn target(reader: &Reader, note: RelocationInfo) -> Result<To, Reason> {
    reader.target(note).ok_or_else(|| "it refers to something that is not for the program".into())
}

/// Where an address leads, and how far from there. The bytes say the second. Without a symbol they say all of it, with
/// the addresses that the file has for itself.
fn address(
    reader: &Reader,
    section: &Section,
    note: RelocationInfo,
    stored: u64,
    file: &File,
) -> Result<(To, i32), Reason> {
    if note.r_extern {
        let more = i32::try_from(stored as i64);
        let more = more.map_err(|_| format!("an address of its section {} is too far away", section.name))?;
        return Ok((target(reader, note)?, more));
    }
    let point = reader.point(note.r_symbolnum as usize, stored, file);
    let point = point.ok_or_else(|| format!("an address of its section {} leads nowhere", section.name))?;
    Ok((To::Here(point), 0))
}

/// Whether something of a file can be at the other end of a reference. What another file has there is known only when
/// both are in a program.
pub(crate) fn check((form, more): (Form, i32), point: Point, file: &File) -> Result<(), Reason> {
    let target = &file.pieces[point.piece as usize];
    let distance = point.distance.checked_add(more).ok_or("refers to something too far away")?;
    // Another one can take its place, and what comes after it is something else then.
    if target.content.is_some() && !(0..=i64::from(target.size)).contains(&i64::from(distance)) {
        return Err("refers to what comes before or after a text".into());
    }
    let is_right = match form {
        Form::ThreadPage | Form::ThreadOffset => target.part == Part::ThreadVariables && distance == 0,
        Form::ThreadDistance => matches!(target.part, Part::ThreadData | Part::ThreadZeros),
        Form::Jump => target.part == Part::Code,
        _ => !matches!(target.part, Part::ThreadVariables | Part::ThreadData | Part::ThreadZeros),
    };
    if is_right { Ok(()) } else { Err("refers to something of another kind".into()) }
}
