//! How to leave every function of a program: an index of all of them, and the frames with the details of some.
//!
//! The unwinder looks for the address where it is in the index: first for its page, and then in the page. What it finds
//! is good up to the next entry. If that is not enough, it says where the frame is.

use crate::Reason;
use crate::alive::Alive;
use crate::content::put;
use crate::exits::{CLEANUP, COMMON, Exit, FUNCTION, HAS_CLEANUP, PERSONALITY};
use crate::file::Point;
use crate::files::Files;
use crate::layout::Layout;
use crate::outside::Outside;
use crate::part::Part;

/// The index and the frames, before anybody knows where everything is.
#[derive(Default)]
pub(crate) struct Unwinding {
    /// In the order of the code.
    entries: Vec<Entry>,
    /// The slot of each of those who know how to clean up. An entry has the number of one of them, from 1.
    personalities: Vec<u32>,
    /// In the order of the files.
    frames: Vec<Placed>,
    /// How much they take.
    pub frames_size: u64,
}

/// How to leave the code from a point on.
struct Entry {
    file: u32,
    at: Point,
    encoding: u32,
    cleanup: Option<Point>,
}

/// One of the frames of a file, and where it goes, from the start of its part.
struct Placed {
    file: u32,
    frame: u32,
    place: u32,
    /// Where what it shares with others is, and whether it is the first one that needs it.
    common: u32,
    is_first: bool,
}

/// The sizes of what the index has: seven numbers at the start, three about each page, and two for each thing in a list
/// or in a page. A page starts with two as well.
const HEADER: usize = 28;
const WHERE: usize = 12;
const PAIR: usize = 8;

/// How many entries fit in a page of 4 KB, after its start.
const IN_PAGE: usize = 4096 / PAIR - 1;

/// An encoding has two bits for the number of who cleans up, and zero is nobody.
pub(crate) const PERSONALITIES: usize = 3;
const PERSONALITY_SHIFT: u32 = 28;

/// And 24 for the place of the frame.
const PLACE: u32 = 24;

impl Unwinding {
    /// Decides which entries and which frames there are, for the code in the order of the program.
    pub fn plan(files: &Files, alive: &Alive, outside: &Outside, code: &[(u32, u32)]) -> Result<Self, Reason> {
        let personalities = alive.personalities.iter().map(|it| outside.slot_of(*it)).collect();
        let mut unwinding = Self { personalities, ..Self::default() };
        let places = unwinding.place_frames(files, alive);
        if unwinding.frames_size >> PLACE != 0 {
            return Err("the details of how to leave its code are too long".into());
        }
        for (file, piece) in code {
            let object = files.all[*file as usize].object.file;
            let own = files.piece(*file, *piece);
            for distance in object.functions_of(own) {
                let exit = object.exits_of(own).iter().find(|it| it.at.distance == distance);
                let encoding = exit.map_or(0, |it| encoding(files, alive, *file, it, &places[*file as usize]));
                let at = Point { piece: *piece, distance };
                unwinding.add(Entry { file: *file, at, encoding, cleanup: exit.and_then(|it| it.cleanup) });
            }
        }
        if unwinding.entries.iter().all(|it| it.encoding == 0) {
            unwinding.entries.clear();
        }
        Ok(unwinding)
    }

    /// Adds an entry, if it says something else than the one before. A list of what to clean up is for one function
    /// only.
    fn add(&mut self, entry: Entry) {
        let is_same = |it: &Entry| it.encoding == entry.encoding && entry.cleanup.is_none();
        if !self.entries.last().is_some_and(is_same) {
            self.entries.push(entry);
        }
    }

    /// Puts the frames of what is alive one after another. Says where each one of each file is.
    fn place_frames(&mut self, files: &Files, alive: &Alive) -> Vec<Vec<u32>> {
        let mut places = vec![Vec::new(); files.all.len()];
        for file in &files.order {
            let frames = &files.all[*file as usize].object.file.frames;
            let own = &mut places[*file as usize];
            own.resize(frames.len(), 0);
            let mut commons: Vec<(u32, u32)> = Vec::new();
            for (number, frame) in frames.iter().enumerate() {
                if !alive.pieces[files.number(*file, frame.at.piece)] {
                    continue;
                }
                let known = commons.iter().find(|it| it.0 == frame.common.start).map(|it| it.1);
                let common = known.unwrap_or_else(|| self.take(frame.common.size));
                if known.is_none() {
                    commons.push((frame.common.start, common));
                }
                own[number] = self.take(frame.size);
                let (frame, place) = (number as u32, own[number]);
                self.frames.push(Placed { file: *file, frame, place, common, is_first: known.is_none() });
            }
        }
        places
    }

    /// Takes some room among the frames, and says where it is.
    fn take(&mut self, size: u32) -> u32 {
        let place = self.frames_size as u32;
        self.frames_size += u64::from(size);
        place
    }

    /// How much the index takes.
    pub fn index_size(&self) -> usize {
        if self.entries.is_empty() {
            return 0;
        }
        let pages = self.entries.len().div_ceil(IN_PAGE);
        // Each page has a start as big as an entry.
        let pairs = self.cleanups() + pages + self.entries.len();
        HEADER + 4 * self.personalities.len() + WHERE * (pages + 1) + PAIR * pairs
    }

    fn cleanups(&self) -> usize {
        self.entries.iter().filter(|it| it.cleanup.is_some()).count()
    }

    /// The index, now that everything has its place.
    pub fn index(&self, files: &Files, layout: &Layout) -> Vec<u8> {
        let mut index = Vec::with_capacity(self.index_size());
        let mut add = |numbers: &[u32]| index.extend(numbers.iter().flat_map(|it| it.to_le_bytes()));
        let place = |entry: &Entry, at: Point| layout.place(files, entry.file, at);
        let pages = self.entries.chunks(IN_PAGE);

        let first = HEADER + 4 * self.personalities.len();
        let mut list = first + WHERE * (pages.len() + 1);
        let mut page = list + PAIR * self.cleanups();
        // Its version, and no list of encodings that several pages share: that is for another kind of page.
        add(&[1, HEADER as u32, 0]);
        add(&[HEADER as u32, self.personalities.len() as u32, first as u32, pages.len() as u32 + 1]);
        self.personalities.iter().for_each(|it| add(&[layout.slot(*it)]));
        for own in pages.clone() {
            add(&[place(&own[0], own[0].at), page as u32, list as u32]);
            page += PAIR * (own.len() + 1);
            list += PAIR * own.iter().filter(|it| it.cleanup.is_some()).count();
        }
        // After the last function there is nothing.
        let code = layout.parts[Part::Code as usize];
        add(&[code.start + code.size, 0, list as u32]);
        for (entry, cleanup) in self.entries.iter().filter_map(|it| Some((it, it.cleanup?))) {
            add(&[place(entry, entry.at), place(entry, cleanup)]);
        }
        for own in pages {
            // The kind with two numbers for each entry, where the first one is, and how many there are.
            add(&[2, PAIR as u32 | (own.len() as u32) << 16]);
            own.iter().for_each(|it| add(&[place(it, it.at), it.encoding]));
        }
        index
    }

    /// Copies the frames, and says in each one how far everything is.
    pub fn write_frames(&self, bytes: &mut [u8], files: &Files, outside: &Outside, layout: &Layout) {
        let start = layout.parts[Part::Frames as usize].start;
        for own in &self.frames {
            let object = files.all[own.file as usize].object;
            let frame = &object.file.frames[own.frame as usize];
            let part = |start: u32, size: u32| &object.bytes[start as usize..][..size as usize];
            if own.is_first {
                put(bytes, start + own.common, part(frame.common.start, frame.common.size));
                if let Some(personality) = frame.common.personality {
                    let field = start + own.common + PERSONALITY as u32;
                    let slot = layout.slot(outside.slot_of(files.thing(own.file, personality)));
                    put(bytes, field, &slot.wrapping_sub(field).to_le_bytes());
                }
            }
            let place = start + own.place;
            put(bytes, place, part(frame.start, frame.size));
            put(bytes, place + COMMON as u32, &(own.place + COMMON as u32 - own.common).to_le_bytes());
            for (field, point) in [(FUNCTION, Some(frame.at)), (CLEANUP, frame.cleanup)] {
                if let Some(point) = point {
                    let field = place + field as u32;
                    let distance = i64::from(layout.place(files, own.file, point)) - i64::from(field);
                    put(bytes, field, &distance.to_le_bytes());
                }
            }
        }
    }
}

/// What the index says of an exit: what its file said, and what depends on the program.
fn encoding(files: &Files, alive: &Alive, file: u32, exit: &Exit, frames: &[u32]) -> u32 {
    let number = exit.personality.map_or(0, |it| {
        let who = files.thing(file, it);
        alive.personalities.iter().position(|it| *it == who).expect("whatever is alive has added it") as u32 + 1
    });
    let cleanup = if exit.cleanup.is_some() { HAS_CLEANUP } else { 0 };
    let place = exit.frame.map_or(0, |it| frames[it as usize]);
    exit.encoding | number << PERSONALITY_SHIFT | cleanup | place
}
