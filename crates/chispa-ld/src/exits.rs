//! How to leave the functions of an object file, when a panic or an exception goes through them.
//!
//! There are two tables. The short one says in 32 bits where a function keeps what it has to give back. If that is not
//! enough, as in nearly everything that rustc compiles without optimizing, it only says that the details are in the
//! long one, which is the one of DWARF.
//!
//! Source: LLVM's
//! [`compact_unwind_encoding.h`](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/libunwind/include/mach-o/compact_unwind_encoding.h).

use object::macho::{self, Relocation, RelocationInfo};

use crate::file::{File, Point, Reader, To};
use crate::part::Part;
use crate::{ENDIAN, LittleEndian, Reason};

/// How to leave some code.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Exit {
    /// Where the code starts.
    pub at: Point,
    /// The 32 bits, without those that depend on the program.
    pub encoding: u32,
    /// Who knows how to clean up, and the list of what there is to clean up.
    pub personality: Option<To>,
    pub cleanup: Option<Point>,
    /// Which of the frames of the file has the details, if the encoding says that one does.
    pub frame: Option<u32>,
}

/// The details of how to leave some code.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame {
    /// Where they are in the file.
    pub start: u32,
    pub size: u32,
    /// What they share with others.
    pub common: Common,
    /// Where the code starts, and the list of what there is to clean up.
    pub at: Point,
    pub cleanup: Option<Point>,
}

/// What several frames share.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Common {
    pub start: u32,
    pub size: u32,
    pub personality: Option<To>,
}

/// One of the two tables, as it is in the file.
#[derive(Clone, Copy, Default)]
pub(crate) struct Table<'a> {
    pub start: u32,
    pub address: u64,
    pub content: &'a [u8],
    pub notes: &'a [Relocation<LittleEndian>],
}

/// What some bytes of a table lead to.
#[derive(Clone, Copy)]
enum Field {
    /// A point of the same file, which is in this part.
    Here(Part, Point),
    /// Who knows how to clean up.
    Personality(To),
}

/// The bits of an encoding that say what kind it is, and the kind of those with their details somewhere else.
const KIND: u32 = 0x0f00_0000;
pub(crate) const DETAILS: u32 = 0x0300_0000;

/// The bit that says that there is something to clean up.
pub(crate) const HAS_CLEANUP: u32 = 0x4000_0000;

/// An entry of the short table has 32 bytes: where the code starts, its size, the encoding, and the addresses of who
/// cleans up and of the list for it.
const ENTRY: usize = 32;
const ENCODING: usize = 12;
const WHO: usize = 16;
const LIST: usize = 24;

/// The only two ways in which LLVM starts what several frames share for this processor: when nobody cleans up, and when
/// somebody does. The letters say what each frame has. The rest is always the same, but for how far the slot of who
/// cleans up is.
const PLAIN: &[u8] = b"\x10\0\0\0\0\0\0\0\x01zR\0\x01\x78\x1e\x01\x10\x0c\x1f\0";
const WITH_CLEANUP: (&[u8], &[u8]) = (b"\x18\0\0\0\0\0\0\0\x01zPLR\0\x01\x78\x1e\x07\x9b", b"\x10\x10\x0c\x1f\0");

/// Where the second one says how far that slot is, in 4 bytes.
pub(crate) const PERSONALITY: usize = WITH_CLEANUP.0.len();

/// Where a frame says how far what it shares is, how far its code is, how many bytes come for the letters, and how far
/// the list of what to clean up is.
pub(crate) const COMMON: usize = 4;
pub(crate) const FUNCTION: usize = 8;
const MORE: usize = 24;
pub(crate) const CLEANUP: usize = 25;

/// Reads both tables, and gives each piece of code its exits.
pub(crate) fn read(reader: &Reader, file: &mut File) -> Result<(), Reason> {
    file.frames = frames(&reader.frames, long(reader, file).ok_or_else(unknown)?)?;
    file.exits = exits(&reader.exits, short(reader, file).ok_or_else(unknown)?, file)?;
    for (at, exit) in (0..).zip(&file.exits) {
        let own = &mut file.pieces[exit.at.piece as usize].exits;
        *own = if own.start == own.end { at } else { own.start }..at + 1;
    }
    Ok(())
}

/// Reads the short table, in the order of the code.
fn exits(table: &Table, mut fields: Vec<(usize, Field)>, file: &File) -> Result<Vec<Exit>, Reason> {
    let (entries, rest) = table.content.as_chunks::<ENTRY>();
    if !rest.is_empty() {
        return Err("the last entry about how to leave its code is not whole".into());
    }
    let mut frames: Vec<_> = (0..).zip(&file.frames).map(|(at, it)| (it.at, at)).collect();
    frames.sort_unstable();
    let mut exits = Vec::with_capacity(entries.len());
    for (at, entry) in entries.iter().enumerate() {
        let mut field = |place: usize| fields.pop_if(|it| it.0 == at * ENTRY + place).map(|it| it.1);
        exits.push(exit(entry, [field(0), field(WHO), field(LIST)], file, &frames)?);
    }
    exits.sort_by_key(|it| it.at);
    // One of them would be lost without anybody noticing.
    if exits.windows(2).any(|it| it[0].at == it[1].at) {
        return Err("it says twice how to leave some code".into());
    }
    if exits.iter().filter(|it| it.frame.is_some()).count() != frames.len() {
        return Err("it has details of how to leave some code, and nothing says so".into());
    }
    if fields.is_empty() { Ok(exits) } else { Err(unknown()) }
}

/// Reads an entry of the short table, and finds the details in the long one if it needs them.
fn exit(entry: &[u8; ENTRY], fields: [Option<Field>; 3], file: &File, frames: &[(Point, u32)]) -> Result<Exit, Reason> {
    let [Some(Field::Here(Part::Code, at)), who, list] = fields else { return Err(unknown()) };
    if !file.functions_of(&file.pieces[at.piece as usize]).any(|it| it == at.distance) {
        return Err("it says how to leave some code that has no name".into());
    }
    let whole = word(entry, ENCODING);
    let encoding = whole & !HAS_CLEANUP;
    // Without a frame, with the details somewhere else, and with a frame. The bits above are for the linker.
    if !(2..=4).contains(&(encoding >> 24)) {
        return Err(format!("we do not know the way {whole:#x} to leave its code"));
    }
    let (has_details, has_cleanup) = (encoding & KIND == DETAILS, whole != encoding);
    let mut exit = Exit { at, encoding, personality: None, cleanup: None, frame: None };
    match (who, list) {
        (None, None) if has_details => exit.look_up(file, frames)?,
        (None, None) if !has_cleanup => {}
        (Some(Field::Personality(who)), None) if !has_details && !has_cleanup => exit.personality = Some(who),
        (Some(Field::Personality(who)), Some(Field::Here(Part::Cleanups, list))) if !has_details => {
            (exit.personality, exit.cleanup) = (Some(who), Some(list));
        }
        _ => return Err(unknown()),
    }
    Ok(exit)
}

impl Exit {
    /// Takes what is in the details. What the encoding says besides that is for the linker to fill in.
    fn look_up(&mut self, file: &File, frames: &[(Point, u32)]) -> Result<(), Reason> {
        let place = frames.binary_search_by_key(&self.at, |it| it.0);
        let frame = frames[place.map_err(|_| "the details of how to leave its code are not there")?].1;
        let Frame { common, cleanup, .. } = file.frames[frame as usize];
        (self.encoding, self.personality, self.cleanup) = (DETAILS, common.personality, cleanup);
        self.frame = Some(frame);
        Ok(())
    }
}

/// Reads the long table: some parts that several frames share, and the frames.
fn frames(table: &Table, mut fields: Vec<(usize, Field)>) -> Result<Vec<Frame>, Reason> {
    let (mut commons, mut frames) = (Vec::<Common>::new(), Vec::new());
    let mut at = 0;
    while at < table.content.len() {
        let bytes = first(&table.content[at..]).ok_or("some details of how to leave its code are not whole")?;
        let mut field = |place: usize| fields.pop_if(|it| it.0 == at + place).map(|it| it.1);
        let (start, size) = (table.start + at as u32, bytes.len() as u32);
        match word(bytes, COMMON) {
            0 => {
                let personality = personality(bytes, field(PERSONALITY)).ok_or_else(unknown)?;
                commons.push(Common { start, size, personality });
            }
            distance => {
                let common = (start + COMMON as u32).checked_sub(distance);
                let common = commons.iter().find(|it| Some(it.start) == common);
                let common = *common.ok_or("some details of how to leave its code are for a part that is not there")?;
                let own = (field(FUNCTION), field(CLEANUP));
                let (at, cleanup) = function(bytes, own, common.personality.is_some()).ok_or_else(unknown)?;
                frames.push(Frame { start, size, common, at, cleanup });
            }
        }
        at += bytes.len();
    }
    if fields.is_empty() { Ok(frames) } else { Err(unknown()) }
}

/// The first entry of the long table, with the 4 bytes that say its size. All of them have round sizes.
fn first(table: &[u8]) -> Option<&[u8]> {
    let size = u32::from_le_bytes(*table.first_chunk()?) as usize;
    table.get(..size.checked_add(4)?).filter(|it| it.len() > COMMON + 4 && it.len().is_multiple_of(4))
}

/// Who cleans up, as the part says that several frames share. Nothing if we do not know the part.
fn personality(bytes: &[u8], who: Option<Field>) -> Option<Option<To>> {
    match who {
        None => (bytes == PLAIN).then_some(None),
        Some(Field::Personality(to)) => {
            // Between both there is the place of the field itself, which means nothing here.
            let place = bytes.strip_prefix(WITH_CLEANUP.0)?.strip_suffix(WITH_CLEANUP.1)?;
            (place.len() == 4).then_some(Some(to))
        }
        Some(Field::Here(..)) => None,
    }
}

/// The code that a frame is for, and the list of what to clean up. Nothing if we do not know the frame.
fn function(bytes: &[u8], fields: (Option<Field>, Option<Field>), has_cleanup: bool) -> Option<(Point, Option<Point>)> {
    match (fields, bytes.get(MORE)?) {
        ((Some(Field::Here(Part::Code, at)), None), 0) if !has_cleanup => Some((at, None)),
        ((Some(Field::Here(Part::Code, at)), Some(Field::Here(Part::Cleanups, list))), 8) if has_cleanup => {
            // The distance to the list is inside.
            (bytes.len() >= CLEANUP + 8).then_some((at, Some(list)))
        }
        _ => None,
    }
}

/// What leads somewhere in the short table, and where that is. The last one comes first.
fn short(reader: &Reader, file: &File) -> Option<Vec<(usize, Field)>> {
    let table = &reader.exits;
    let mut fields = Vec::with_capacity(table.notes.len());
    for note in table.notes {
        let note = note.info(ENDIAN);
        let place = note.r_address as usize;
        let stored = u64::from_le_bytes(*table.content.get(place..)?.first_chunk()?);
        let field = match (note.r_type, note.r_length, note.r_pcrel, note.r_extern) {
            (macho::ARM64_RELOC_UNSIGNED, 3, false, true) if place % ENTRY == WHO && stored == 0 => {
                Field::Personality(reader.target(note)?)
            }
            (macho::ARM64_RELOC_UNSIGNED, 3, false, true) => {
                let (section, address) = reader.symbol(note.r_symbolnum)?;
                here(reader, file, section, address.wrapping_add(stored))?
            }
            (macho::ARM64_RELOC_UNSIGNED, 3, false, false) => here(reader, file, note.r_symbolnum as usize, stored)?,
            _ => return None,
        };
        fields.push((place, field));
    }
    fields.sort_by_key(|it| std::cmp::Reverse(it.0));
    Some(fields)
}

/// The same for the long table.
fn long(reader: &Reader, file: &File) -> Option<Vec<(usize, Field)>> {
    let table = &reader.frames;
    let mut fields = Vec::with_capacity(table.notes.len());
    let mut from = None;
    for note in table.notes {
        let note = note.info(ENDIAN);
        let field = match (note.r_type, note.r_length, note.r_pcrel, note.r_extern, from.take()) {
            (macho::ARM64_RELOC_SUBTRACTOR, 3, false, true, None) => {
                from = Some(note);
                continue;
            }
            (macho::ARM64_RELOC_UNSIGNED, 3, false, true, Some(from)) => distance(reader, file, from, note)?,
            (macho::ARM64_RELOC_POINTER_TO_GOT, 2, true, true, None) => Field::Personality(reader.target(note)?),
            _ => return None,
        };
        fields.push((note.r_address as usize, field));
    }
    fields.sort_by_key(|it| std::cmp::Reverse(it.0));
    from.is_none().then_some(fields)
}

/// Where a distance of the long table leads. It counts from the place where it is. The two notes say it in another way:
/// it is what is stored there, and how far one symbol is from another.
fn distance(reader: &Reader, file: &File, from: RelocationInfo, to: RelocationInfo) -> Option<Field> {
    let table = &reader.frames;
    let stored = u64::from_le_bytes(*table.content.get(to.r_address as usize..)?.first_chunk()?);
    let ((_, start), (section, end)) = (reader.symbol(from.r_symbolnum)?, reader.symbol(to.r_symbolnum)?);
    let here_is = table.address + u64::from(to.r_address);
    let address = here_is.wrapping_add(stored).wrapping_add(end).wrapping_sub(start);
    if from.r_address == to.r_address { here(reader, file, section, address) } else { None }
}

fn here(reader: &Reader, file: &File, section: usize, address: u64) -> Option<Field> {
    let point = reader.point(section, address, file)?;
    Some(Field::Here(file.pieces[point.piece as usize].part, point))
}

/// A number of an entry, which has it.
fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("it has 4 bytes"))
}

fn unknown() -> Reason {
    "we do not know what a note about how to leave its code is for".into()
}
