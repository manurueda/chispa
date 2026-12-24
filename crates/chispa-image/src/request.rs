//! What runs the first time that a program calls a function of another library, in the older format: a bit of code
//! that asks the loader for it.

use crate::arm64::{Operation, decode};
use crate::image::Image;
use crate::jumps::Jump;

/// What one of those asks.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Request {
    /// The place of the function in the list of those that wait.
    pub record: u32,
    /// The word of the program where the loader takes its notes.
    pub notes: u64,
    /// The pointer to whoever looks for it, in the loader.
    pub loader: u64,
}

/// `stp x16, x17, [sp, #-16]!`: what the loader finds in the stack.
const LEAVE_BOTH: u32 = 0xa9bf_47f0;

impl Request {
    /// The one at an address, if there is one.
    ///
    /// Source: LLVM's linker, which writes [the same code](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/Arch/ARM64.cpp#L102)
    /// as Apple's.
    pub fn read(image: &Image, address: u64) -> Option<Self> {
        let word = |address| Some(u32::from_le_bytes(image.content(address, 4)?.try_into().ok()?));
        let at = |start: u64, place: u64| {
            let address = start.checked_add(place * 4)?;
            Some(decode(word(address)?, address))
        };
        // `ldr w16`, of 32 bits.
        let is_short = word(address)? >> 24 == 0x18;
        let (Operation::LoadNear { register: 16, address: record }, true) = (at(address, 0)?, is_short) else {
            return None;
        };
        // The rest is the same for all of them.
        let Operation::Jump { to } = at(address, 1)? else { return None };
        let notes = match (at(to, 0)?, at(to, 1)?) {
            (Operation::Page { register: 17, address }, Operation::Add { register: 17, from: 17, offset }) => {
                address.wrapping_add(offset)
            }
            (Operation::Address { register: 17, address }, Operation::Other) => address,
            _ => return None,
        };
        if word(to.checked_add(2 * 4)?)? != LEAVE_BOTH {
            return None;
        }
        let Jump::Through(loader) = Jump::read(image, to.checked_add(3 * 4)?)? else { return None };
        Some(Self { record: word(record)?, notes, loader })
    }
}
