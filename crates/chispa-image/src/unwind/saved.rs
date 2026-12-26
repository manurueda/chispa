//! Which registers a function saves, according to its code.
//!
//! Source: LLVM's compiler, which [writes the
//! encoding](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/llvm/lib/Target/AArch64/MCTargetDesc/AArch64AsmBackend.cpp#L553)
//! from the same registers.

use super::compact::{Encoding, Way};
use crate::arm64::{Operation, decode, words};

/// The two registers with the frame and the place to return to.
const FRAME: (u32, u32) = (29, 30);
/// The other registers that a function has to give back as they were, with the bit of each pair in an encoding.
const WHOLE: [(u32, u32); 5] = [(1, 19), (1 << 1, 21), (1 << 2, 23), (1 << 3, 25), (1 << 4, 27)];
const DECIMAL: [(u32, u32); 4] = [(1 << 8, 8), (1 << 9, 10), (1 << 10, 12), (1 << 11, 14)];
/// All those bits.
const PAIRS: u32 = 0xf1f;

/// How much of a piece of code to look at, in bytes: saving all of them takes fewer instructions.
const MOST: usize = 16 * 4;

/// What some code stores in its frame.
#[derive(Default, Clone, Copy)]
struct Saved {
    has_frame: bool,
    pairs: u32,
}

/// What the encoding of a function says that is not so. `None` too when the encoding is not one of the two usual
/// ones: with a frame and without. `code` gives the instructions from an address to the end of its function.
pub(crate) fn difference<'a>(encoding: Encoding, start: u64, code: impl Fn(u64) -> &'a [u8]) -> Option<&'static str> {
    let own = Saved::by(code(start));
    let help = || Saved::by_help(start, &code);
    let (said, done) = (encoding.0 & PAIRS, own.pairs);
    match encoding.way() {
        Way::WithFrame if !own.has_frame && !help().has_frame => Some("has a frame, and its code makes none"),
        // Without a frame, a piece of code that the compiler shares between functions stores registers of theirs.
        Way::WithFrame if done & !said != 0 => Some("saves some registers, and its code saves more"),
        Way::WithoutFrame if own.has_frame => Some("has no frame, and its code makes one"),
        Way::WithFrame | Way::WithoutFrame if said & !done != 0 && said & !done & !help().pairs != 0 => {
            Some("saves some registers, and its code does not")
        }
        _ => None,
    }
}

impl Saved {
    fn by(code: &[u8]) -> Self {
        words(code).map(Self::by_one).fold(Self::default(), Self::and)
    }

    /// The first thing that a function calls, if its frame is not ready, saves registers for it. It is a piece of code
    /// that the compiler shares between functions, to make the program smaller. Anything else has to wait for the
    /// frame.
    fn by_help<'a>(start: u64, code: impl Fn(u64) -> &'a [u8]) -> Self {
        // `add x29, sp, #N`.
        let before = words(code(start)).enumerate().take_while(|it| it.1 & 0xffc0_03ff != 0x9100_03fd);
        let mut operations = before.map(|(place, word)| decode(word, start + place as u64 * 4));
        let called = operations.find_map(|it| if let Operation::Call { to } = it { Some(code(to)) } else { None });
        called.map_or_else(Self::default, |it| Self::by(&it[..it.len().min(MOST)]))
    }

    /// What one instruction stores.
    fn by_one(word: u32) -> Self {
        // `stp` of two registers of 64 bits, with or without moving the stack.
        let pairs = match word & 0xff40_0000 {
            0xa900_0000 => &WHOLE[..],
            0x6d00_0000 => &DECIMAL[..],
            _ => return Self::default(),
        };
        let (one, from, other) = (word & 31, word >> 5 & 31, word >> 10 & 31);
        // The stack or the frame.
        if from != 31 && from != 29 {
            return Self::default();
        }
        let (low, high) = (one.min(other), one.max(other));
        let pair = pairs.iter().find(|(_, first)| (low, high) == (*first, first + 1));
        Self { has_frame: (low, high) == FRAME && pairs.len() == WHOLE.len(), pairs: pair.map_or(0, |(bit, _)| *bit) }
    }

    fn and(self, other: Self) -> Self {
        Self { has_frame: self.has_frame || other.has_frame, pairs: self.pairs | other.pairs }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `stp x29, x30, [sp, #-32]!`, `stp x20, x19, [sp, #16]`, `stp d9, d8, [sp, #32]`.
    const FRAME_AND_TWO_PAIRS: [u32; 3] = [0xa9be_7bfd, 0xa901_4ff4, 0x6d02_23e9];

    fn difference_of(encoding: u32, code: &[u32]) -> Option<&'static str> {
        let code: Vec<_> = code.iter().flat_map(|it| it.to_le_bytes()).collect();
        difference(Encoding(encoding), 0, |it| if it == 0 { &code[..] } else { &[] })
    }

    #[test]
    fn what_is_said_has_to_be_done() {
        assert_eq!(difference_of(0x0400_0101, &FRAME_AND_TWO_PAIRS), None);
        assert_eq!(difference_of(0x0400_0101, &[]), Some("has a frame, and its code makes none"));
        assert_eq!(
            difference_of(0x0400_0103, &FRAME_AND_TWO_PAIRS),
            Some("saves some registers, and its code does not")
        );
        assert_eq!(difference_of(0x0200_0001, &[]), Some("saves some registers, and its code does not"));
    }

    #[test]
    fn what_is_done_has_to_be_said() {
        assert_eq!(
            difference_of(0x0400_0001, &FRAME_AND_TWO_PAIRS),
            Some("saves some registers, and its code saves more")
        );
        assert_eq!(difference_of(0x0200_0101, &FRAME_AND_TWO_PAIRS), Some("has no frame, and its code makes one"));
        // Written by hand, or with the details in DWARF.
        assert_eq!(difference_of(0, &FRAME_AND_TWO_PAIRS), None);
        assert_eq!(difference_of(0x0300_0014, &FRAME_AND_TWO_PAIRS), None);
        // Something stored elsewhere: `stp x20, x19, [x0]`.
        assert_eq!(difference_of(0x0400_0000, &[0xa9be_7bfd, 0xa900_4c14]), None);
    }
}
