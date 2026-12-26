//! Where everything goes.
//!
//! The order is the one of Apple's linker: part by part, and in each part file by file. Only what hardly ever runs goes
//! after the rest of the code. Each piece is as far from a round address as it was in its file.
//!
//! Every place is a distance from the start of the program, in memory and in the file at once: both are the same up to
//! what is zero at first, and that is at the end.

use crate::alive::Alive;
use crate::commands::{self, Tables};
use crate::file::{Align, Point};
use crate::files::Files;
use crate::number::Map;
use crate::outside::Outside;
use crate::part::{PAGE, Part, Segment};
use crate::unwinding::Unwinding;
use crate::{Program, Reason};

/// Where everything goes.
pub(crate) struct Layout {
    /// By the number of each piece among those of all the files. For what is not in the program it means nothing.
    places: Vec<u32>,
    /// The pieces that are in each part, in order: a file and one of its pieces.
    pub pieces: [Vec<(u32, u32)>; Part::COUNT],
    pub parts: [Span; Part::COUNT],
    /// Those that the program has.
    pub segments: Vec<Mapped>,
    /// How to leave the code.
    pub unwinding: Unwinding,
    /// Where the tables for the loader start in memory, which is after what is zero, and where in the file.
    pub tables: u32,
    pub size: u32,
}

/// Some bytes one after another.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Span {
    pub start: u32,
    pub size: u32,
    /// It starts at a multiple of 2 to the power of this.
    pub power: u8,
}

/// What the system maps with the same permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mapped {
    pub segment: Segment,
    pub start: u32,
    /// In memory, and in the file.
    pub size: u32,
    pub file: u32,
}

/// How much code there can be. A jump reaches 128 MB, and the stubs are after the code.
const CODE: u64 = 120 << 20;

/// How much there can be of everything together, so that every distance fits in 31 bits and the loader can count the
/// pages of each segment with 16.
const EVERYTHING: u64 = 512 << 20;

/// What stays free after the commands, as in the programs of Apple's linker. Some tools add one there.
const SPARE: u32 = 32;

/// The size of a stub, and of a slot.
pub(crate) const STUB: u32 = 12;
pub(crate) const SLOT: u32 = 8;

impl Layout {
    /// Gives everything that is alive a place.
    pub fn new(program: &Program, files: &Files, alive: &Alive, outside: &Outside) -> Result<Self, Reason> {
        let pieces = list(files, alive);
        let mut layout = Self {
            places: vec![0; files.pieces()],
            unwinding: Unwinding::plan(files, alive, outside, &pieces[Part::Code as usize])?,
            pieces,
            parts: [Span::default(); Part::COUNT],
            segments: Vec::new(),
            tables: 0,
            size: 0,
        };
        let mut sum = 0;
        for part in Part::all() {
            let (size, power) = match part {
                Part::Stubs => ((outside.stubs * STUB).into(), 2),
                Part::Slots => ((outside.slots * SLOT).into(), 3),
                Part::Unwinding => (layout.unwinding.index_size() as u64, 2),
                Part::Frames => (layout.unwinding.frames_size, 3),
                _ => layout.join(part, files),
            };
            layout.parts[part as usize] = Span { start: 0, size: size as u32, power };
            sum += size;
            if sum > EVERYTHING || part == Part::Code && sum > CODE {
                return Err(format!("with its {} it has {sum} bytes, and that is too much for us", part.name()));
            }
        }
        // Both together are what a new thread gets, so they are as far from a round address there as here.
        let power = [Part::ThreadData, Part::ThreadZeros].map(|it| layout.parts[it as usize].power);
        for part in [Part::ThreadData, Part::ThreadZeros] {
            layout.parts[part as usize].power = power[0].max(power[1]);
        }
        layout.spread(program);
        layout.settle(files);
        Ok(layout)
    }

    /// Puts the pieces of a part one after another. Says how much they take, and how round the address of the part has
    /// to be. If a text or a number is there already, that one is good for both.
    fn join(&mut self, part: Part, files: &Files) -> (u64, u8) {
        let (mut end, mut power) = (0, 0_u8);
        let mut known = Map::default();
        let mut pieces = std::mem::take(&mut self.pieces[part as usize]);
        pieces.retain(|&(file, piece)| {
            let own = files.piece(file, piece);
            let mut place = own.align.after(end);
            power = power.max(own.align.power);
            if let Some(content) = own.content {
                let (first, its_place) = *known.entry(content.get()).or_insert(((file, piece), place));
                if own.align.fits(its_place) && files.bytes(first) == files.bytes((file, piece)) {
                    place = its_place;
                }
            }
            self.places[files.number(file, piece)] = place as u32;
            let is_new = place >= end;
            if is_new {
                end = place + u64::from(own.size);
            }
            is_new
        });
        self.pieces[part as usize] = pieces;
        (end, power)
    }

    /// Gives each part its place, and maps those of each segment.
    fn spread(&mut self, program: &Program) {
        let parts = |segment: Segment| Part::all().filter(move |it| it.segment() == segment);
        for segment in Segment::ALL {
            // The commands are in the first one.
            if segment == Segment::Text || parts(segment).any(|it| self.has(it)) {
                self.segments.push(Mapped { segment, start: 0, size: 0, file: 0 });
            }
        }
        // They take as much room whatever they say.
        let mut end = commands::write(program, self, &Tables::default()).bytes.len() as u32 + SPARE;
        let mut segments = std::mem::take(&mut self.segments);
        for own in &mut segments {
            if own.segment != Segment::Text {
                own.start = end.next_multiple_of(PAGE);
                (end, self.size) = (own.start, own.start);
            }
            for part in parts(own.segment).filter(|it| self.has(*it)).collect::<Vec<_>>() {
                let span = &mut self.parts[part as usize];
                span.start = end.next_multiple_of(1 << span.power);
                end = span.start + span.size;
                if !part.is_zeros() {
                    self.size = end;
                }
            }
            self.size = self.size.next_multiple_of(PAGE);
            own.size = (end - own.start).next_multiple_of(PAGE);
            own.file = self.size - own.start;
        }
        self.segments = segments;
        self.tables = end.next_multiple_of(PAGE);
    }

    /// Adds to the place of each piece in its part the place of the part.
    fn settle(&mut self, files: &Files) {
        for (piece, place) in files.all.iter().flat_map(|it| &it.object.file.pieces).zip(&mut self.places) {
            *place += self.parts[piece.part as usize].start;
        }
    }

    /// Whether there is something in a part.
    pub fn has(&self, part: Part) -> bool {
        self.parts[part as usize].size > 0
    }

    /// The parts that the program has, in order.
    pub fn sections(&self) -> impl Iterator<Item = Part> {
        Part::all().filter(move |it| self.has(*it))
    }

    /// The number of a part among those that the program has, from 1.
    pub fn section(&self, part: Part) -> u8 {
        self.sections().take_while(|it| *it != part).count() as u8 + 1
    }

    /// Where a piece starts.
    pub fn start(&self, files: &Files, file: u32, piece: u32) -> u32 {
        self.places[files.number(file, piece)]
    }

    /// Where something of the program is.
    pub fn place(&self, files: &Files, file: u32, point: Point) -> u32 {
        self.start(files, file, point.piece).wrapping_add_signed(point.distance)
    }

    /// Where the things start that each new thread gets a copy of.
    pub fn thread(&self) -> u32 {
        let [data, zeros] = [Part::ThreadData, Part::ThreadZeros].map(|it| self.parts[it as usize].start);
        if self.has(Part::ThreadData) { data } else { zeros }
    }

    /// Where a stub is, and where a slot.
    pub fn stub(&self, number: u32) -> u32 {
        self.parts[Part::Stubs as usize].start + number * STUB
    }

    pub fn slot(&self, number: u32) -> u32 {
        self.parts[Part::Slots as usize].start + number * SLOT
    }
}

/// What is alive, by its part and in the order of the program.
fn list(files: &Files, alive: &Alive) -> [Vec<(u32, u32)>; Part::COUNT] {
    let mut all = [const { Vec::new() }; Part::COUNT];
    let mut cold = Vec::new();
    for file in &files.order {
        let member = &files.all[*file as usize];
        let is_alive = &alive.pieces[member.first_piece as usize..];
        for (at, (piece, _)) in member.object.file.pieces.iter().zip(is_alive).enumerate().filter(|it| *it.1.1) {
            let list = if piece.is_cold { &mut cold } else { &mut all[piece.part as usize] };
            list.push((*file, at as u32));
        }
    }
    all[Part::Code as usize].append(&mut cold);
    all
}

impl Align {
    /// The first place where it can start, from another one.
    fn after(self, end: u64) -> u64 {
        let size = 1 << self.power;
        end + (size + u64::from(self.distance) - end % size) % size
    }

    /// Whether it can start there.
    fn fits(self, place: u64) -> bool {
        self.after(place) == place
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_as_far_from_a_round_address_as_it_was() {
        let align = Align { power: 4, distance: 4 };
        assert_eq!([0, 4, 5, 20, 21].map(|it| align.after(it)), [4, 4, 20, 20, 36]);
        assert!(align.fits(36) && !align.fits(32));
        let anywhere = Align { power: 0, distance: 0 };
        assert_eq!(anywhere.after(7), 7);
    }
}
