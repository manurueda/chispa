//! The bytes of a program: a copy of each piece in its place, with the addresses of what it refers to.

use crate::Reason;
use crate::code;
use crate::files::{Files, Thing};
use crate::fixups::Fixups;
use crate::layout::Layout;
use crate::outside::{Import, Outside};
use crate::part::Part;
use crate::references::{Form, Reference};

/// The bytes of a program, but for its commands and its tables.
pub(crate) struct Content<'a> {
    pub bytes: Vec<u8>,
    /// What the loader has to adjust in them.
    pub fixups: Fixups<'a>,
}

impl<'a> Content<'a> {
    /// Writes all of it, from the first byte to the last.
    pub fn write(files: &Files<'a>, outside: &Outside<'a>, layout: &Layout) -> Result<Self, Reason> {
        let mut content = Self { bytes: vec![0; layout.size as usize], fixups: Fixups::default() };
        for part in layout.sections().filter(|it| !it.is_zeros()) {
            match part {
                Part::Stubs => content.write_stubs(outside, layout),
                Part::Slots => content.write_slots(files, outside, layout)?,
                Part::Unwinding => {
                    let index = layout.unwinding.index(files, layout);
                    put(&mut content.bytes, layout.parts[part as usize].start, &index);
                }
                Part::Frames => layout.unwinding.write_frames(&mut content.bytes, files, outside, layout),
                _ => {
                    for piece in &layout.pieces[part as usize] {
                        content.copy(files, outside, layout, *piece)?;
                    }
                }
            }
        }
        Ok(content)
    }

    fn write_stubs(&mut self, outside: &Outside, layout: &Layout) {
        for import in &outside.imports {
            if let (Some(stub), Some(slot)) = (import.stub, import.slot) {
                let place = layout.stub(stub);
                let code = code::stub(place, layout.slot(slot)).map(u32::to_le_bytes);
                put(&mut self.bytes, place, code.as_flattened());
            }
        }
    }

    fn write_slots(&mut self, files: &Files, outside: &Outside<'a>, layout: &Layout) -> Result<(), Reason> {
        for (at, import) in (0..).zip(&outside.imports) {
            if let Some(slot) = import.slot {
                self.fixups.outside(&mut self.bytes, layout.slot(slot), (at, import), 0)?;
            }
        }
        for (thing, slot) in &outside.own {
            if let Thing::Own(file, point) = *thing {
                self.fixups.own(&mut self.bytes, layout.slot(*slot), layout.place(files, file, point));
            }
        }
        Ok(())
    }

    /// Copies a piece, and writes there where everything that it refers to is.
    fn copy(
        &mut self,
        files: &Files,
        outside: &Outside<'a>,
        layout: &Layout,
        (file, number): (u32, u32),
    ) -> Result<(), Reason> {
        let (object, piece) = (files.all[file as usize].object, files.piece(file, number));
        let start = layout.start(files, file, number);
        put(&mut self.bytes, start, piece.bytes(object.bytes));
        for reference in object.file.references_of(piece) {
            let settled = match files.thing(file, reference.to) {
                Thing::Own(file, point) => self.own(reference, start, layout.place(files, file, point), layout),
                Thing::Outside(name) => self.outside(reference, start, outside.import(name), layout),
            };
            settled.map_err(|reason| format!("{}: {reason}", object.name))?;
        }
        Ok(())
    }

    /// Settles a reference to something of the program itself. No slot is needed to find it.
    fn own(&mut self, reference: &Reference, start: u32, target: u32, layout: &Layout) -> Result<(), Reason> {
        let at = start + reference.at;
        let target = target.checked_add_signed(reference.more).ok_or("it refers to something before the program")?;
        match reference.form {
            Form::Jump => self.change(at, |it| Some(code::with_jump(it, at, target))),
            Form::Page | Form::SlotPage | Form::ThreadPage => {
                self.change(at, |it| Some(code::with_page(it, at, target)))
            }
            Form::Offset => self.change(at, |it| code::with_offset(it, target)),
            Form::SlotOffset | Form::ThreadOffset => {
                self.change(at, |it| code::with_offset(code::load_to_sum(it), target))
            }
            Form::Address => {
                self.fixups.own(&mut self.bytes, at, target);
                Ok(())
            }
            Form::ThreadDistance => {
                put(&mut self.bytes, at, &u64::from(target.wrapping_sub(layout.thread())).to_le_bytes());
                Ok(())
            }
        }
    }

    /// Settles a reference to something of another image.
    fn outside(
        &mut self,
        reference: &Reference,
        start: u32,
        import: (u32, &Import<'a>),
        layout: &Layout,
    ) -> Result<(), Reason> {
        let at = start + reference.at;
        let slot = || layout.slot(import.1.slot.expect("whoever is alive has asked for it"));
        let stub = || layout.stub(import.1.stub.expect("whoever is alive has asked for it"));
        match reference.form {
            Form::Jump => self.change(at, |it| Some(code::with_jump(it, at, stub()))),
            Form::SlotPage | Form::ThreadPage => self.change(at, |it| Some(code::with_page(it, at, slot()))),
            Form::SlotOffset | Form::ThreadOffset => self.change(at, |it| code::with_offset(it, slot())),
            Form::Address => self.fixups.outside(&mut self.bytes, at, import, reference.more),
            Form::Page | Form::Offset | Form::ThreadDistance => unreachable!("nobody alive does that"),
        }
    }

    /// Changes an instruction.
    fn change(&mut self, at: u32, with: impl FnOnce(u32) -> Option<u32>) -> Result<(), Reason> {
        let place = self.bytes[at as usize..].first_chunk_mut().expect("it is inside of a piece");
        let changed = with(u32::from_le_bytes(*place)).ok_or("some code reads something from an odd place")?;
        *place = changed.to_le_bytes();
        Ok(())
    }
}

/// Writes some bytes at a place of the program.
pub(crate) fn put(program: &mut [u8], place: u32, bytes: &[u8]) {
    program[place as usize..][..bytes.len()].copy_from_slice(bytes);
}
