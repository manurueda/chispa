//! What the compact table cannot say of a function, in the format that debuggers use.

use std::cell::OnceCell;
use std::collections::HashMap;

use gimli::{
    BaseAddresses, CallFrameInstruction, CieOrFde, EhFrame, EhFrameOffset, EndianSlice, FrameDescriptionEntry,
    LittleEndian, Pointer, Register, UnwindSection,
};

use crate::image::Image;

type Bytes<'a> = EndianSlice<'a, LittleEndian>;

/// How to leave one function.
#[derive(Clone)]
pub(crate) struct Details<'a> {
    /// Where it starts.
    pub function: u64,
    /// How many bytes of code they are for.
    pub length: u64,
    /// The list of what to clean up.
    pub cleanup: Option<u64>,
    /// Where the pointer to the function that knows how to clean up is.
    pub personality: Option<u64>,
    entry: FrameDescriptionEntry<Bytes<'a>>,
}

/// Where a function keeps the registers that it has to give back, after each of its instructions.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    /// How many bytes of code it is for.
    length: u64,
    /// Which one says where to go back.
    back: Register,
    /// What the distances of the steps are multiples of.
    factors: (u64, i64),
    steps: Vec<CallFrameInstruction<usize>>,
}

/// The section with the details of all the functions that have them.
pub(crate) struct Dwarf<'a> {
    table: EhFrame<Bytes<'a>>,
    bases: BaseAddresses,
    /// Those that can be read, by the start of their function.
    all: OnceCell<HashMap<u64, Details<'a>>>,
}

impl<'a> Dwarf<'a> {
    pub fn new(image: &Image<'a>) -> Self {
        // Without a section there is nothing in it, and nobody finds anything.
        let section = image.section("__TEXT", "__eh_frame");
        let (start, end) = section.map_or((0, 0), |it| (it.address.start, it.address.end));
        Self {
            table: EhFrame::new(image.content(start, end - start).unwrap_or_default(), LittleEndian),
            // What it says counts from where it is.
            bases: BaseAddresses::default().set_eh_frame(start),
            all: OnceCell::new(),
        }
    }

    /// Looks for the details of a function as the unwinder does: where the table says, and then everywhere.
    pub fn details(&self, function: u64, place: usize) -> Result<Option<Details<'a>>, String> {
        // Zero is no place. Apple's linker writes it when there are none, which is usual in code written by hand.
        if place == 0 {
            return Ok(self.all().get(&function).cloned());
        }
        let details = self.table.fde_from_offset(&self.bases, EhFrameOffset(place), EhFrame::cie_from_offset);
        let details = Details::new(details.map_err(|error| error.to_string())?);
        if details.function == function {
            return Ok(Some(details));
        }
        match self.all().get(&function) {
            Some(details) => Ok(Some(details.clone())),
            None => Err(format!("they are for the one at {:#x}", details.function)),
        }
    }

    /// What some details say about registers. Fails if they make no sense.
    pub fn kept(&self, details: &Details<'a>) -> Result<Kept, String> {
        let common = details.entry.cie();
        let factors = (common.code_alignment_factor(), common.data_alignment_factor());
        let mut steps = Vec::new();
        let own = details.entry.instructions(&self.table, &self.bases);
        for mut part in [common.instructions(&self.table, &self.bases), own] {
            while let Some(step) = part.next().map_err(|error| error.to_string())? {
                steps.push(step);
            }
        }
        Ok(Kept { length: details.length, back: common.return_address_register(), factors, steps })
    }

    fn all(&self) -> &HashMap<u64, Details<'a>> {
        self.all.get_or_init(|| {
            let mut all = HashMap::new();
            let mut entries = self.table.entries(&self.bases);
            // Those after a damaged one are lost, for the unwinder too.
            while let Ok(Some(entry)) = entries.next() {
                let CieOrFde::Fde(details) = entry else { continue };
                let Ok(details) = details.parse(EhFrame::cie_from_offset) else { break };
                all.insert(details.initial_address(), Details::new(details));
            }
            all
        })
    }
}

impl<'a> Details<'a> {
    fn new(entry: FrameDescriptionEntry<Bytes<'a>>) -> Self {
        Self {
            function: entry.initial_address(),
            length: entry.len(),
            cleanup: entry.lsda().map(address),
            personality: entry.personality().map(address),
            entry,
        }
    }
}

/// Where a pointer is, or what it points to: the function that cleans up is behind another pointer.
fn address(pointer: Pointer) -> u64 {
    match pointer {
        Pointer::Direct(address) | Pointer::Indirect(address) => address,
    }
}
