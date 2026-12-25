//! The instructions of arm64 that have a part of an address in them.
//!
//! No instruction has room for a whole address. `adrp` says how many pages of 4 KB away something is, and the next one
//! where it is inside of its page.

/// The pages that `adrp` counts, whatever the system maps.
const PAGE: u32 = 0x1000;

/// Whether it is `adrp`.
pub(crate) fn is_page(instruction: u32) -> bool {
    instruction & 0x9f00_0000 == 0x9000_0000
}

/// Whether it is `b` or `bl`.
pub(crate) fn is_jump(instruction: u32) -> bool {
    instruction & 0x7c00_0000 == 0x1400_0000
}

/// Whether it reads 8 bytes: `ldr x0, [x1, #offset]`.
pub(crate) fn is_load(instruction: u32) -> bool {
    instruction & 0xffc0_0000 == 0xf940_0000
}

/// The offset in a load or a store counts things of the size that it reads or writes. This is that size, as a power of
/// two. An `add` counts bytes. Nothing if the instruction has no offset.
pub(crate) fn scale(instruction: u32) -> Option<u32> {
    let is_sum = instruction & 0x7fc0_0000 == 0x1100_0000;
    let is_access = instruction & 0x3b00_0000 == 0x3900_0000;
    // The size of a vector register does not fit in the two bits that the others have for theirs.
    let is_vector = instruction & 0xc480_0000 == 0x0480_0000;
    match (is_sum, is_access) {
        (true, _) => Some(0),
        (_, true) if is_vector => Some(4),
        (_, true) => Some(instruction >> 30),
        _ => None,
    }
}

/// An `adrp` that is at one place and wants the page of another.
pub(crate) fn with_page(instruction: u32, from: u32, to: u32) -> u32 {
    let pages = (to / PAGE).wrapping_sub(from / PAGE);
    instruction & 0x9f00_001f | (pages & 3) << 29 | (pages >> 2 & 0x7_ffff) << 5
}

/// The instruction after it, with the place of that same thing in its page. Nothing if it is not at a multiple of what
/// the instruction counts.
pub(crate) fn with_offset(instruction: u32, to: u32) -> Option<u32> {
    let (offset, scale) = (to % PAGE, scale(instruction)?);
    let is_exact = offset & ((1 << scale) - 1) == 0;
    is_exact.then_some(instruction & 0xffc0_03ff | offset >> scale << 10)
}

/// A jump from one place to another. It reaches 128 MB, and no program here has that much code.
pub(crate) fn with_jump(instruction: u32, from: u32, to: u32) -> u32 {
    instruction & 0xfc00_0000 | to.wrapping_sub(from) >> 2 & 0x03ff_ffff
}

/// What reads an address from a slot, as an `add` that computes it. Nobody needs a slot for what is in the program.
pub(crate) fn load_to_sum(instruction: u32) -> u32 {
    0x9100_0000 | instruction & 0x3ff
}

/// How a function of another image is called: `adrp x16`, `ldr x16, [x16]` and `br x16`, with the place of its slot.
pub(crate) fn stub(from: u32, slot: u32) -> [u32; 3] {
    let load = with_offset(0xf940_0210, slot).expect("slots are at multiples of 8");
    [with_page(0x9000_0010, from, slot), load, 0xd61f_0200]
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADRP: u32 = 0x9000_0008;
    const LDR: u32 = 0xf940_0108;
    const ADD: u32 = 0x9100_0108;
    const BL: u32 = 0x9400_0000;

    /// Where an `adrp` at a place leads.
    fn page(instruction: u32, from: u32) -> u32 {
        let pages = (instruction >> 29 & 3) | (instruction >> 5 & 0x7_ffff) << 2;
        // The highest of the 21 bits is the sign.
        let pages = (pages << 11) as i32 >> 11;
        (from / PAGE).wrapping_add_signed(pages) * PAGE
    }

    #[test]
    fn an_address_comes_in_two_halves() {
        for (from, to) in
            [(0x4000, 0x4008), (0x4ffc, 0x5000), (0x9000, 0x1230), (0x10_0000, 0x7fff_fff8), (0x7000_0000, 8)]
        {
            let first = with_page(ADRP, from, to);
            assert_eq!(first & 0x1f, ADRP & 0x1f, "the register stays");
            assert!(is_page(first));
            assert_eq!(page(first, from), to & !(PAGE - 1), "{from:#x} {to:#x}");
            assert_eq!(with_offset(ADD, to), Some(ADD | (to % PAGE) << 10));
            assert_eq!(with_offset(LDR, to), Some(LDR | (to % PAGE / 8) << 10));
        }
        assert_eq!(with_offset(LDR, 0x4004), None, "it reads 8 bytes at multiples of 8");
    }

    #[test]
    fn each_instruction_counts_things_of_its_size() {
        for (instruction, expected) in [
            (ADD, Some(0)),
            (0x1100_0108, Some(0)), // add w8, w8
            (0x3940_0108, Some(0)), // ldrb w8
            (0x7940_0108, Some(1)), // ldrh w8
            (0xb940_0108, Some(2)), // ldr w8
            (LDR, Some(3)),
            (0xf900_0108, Some(3)), // str x8
            (0xb980_0108, Some(2)), // ldrsw x8
            (0x3d40_0100, Some(0)), // ldr b0
            (0xfd40_0100, Some(3)), // ldr d0
            (0x3dc0_0100, Some(4)), // ldr q0
            (0x3d80_0100, Some(4)), // str q0
            (0x9140_0108, None),    // add x8, x8, #0, lsl #12
            (0xf840_0108, None),    // ldur x8
            (0xd61f_0200, None),
        ] {
            assert_eq!(scale(instruction), expected, "{instruction:#x}");
        }
    }

    #[test]
    fn jumps_go_both_ways() {
        assert_eq!(with_jump(BL, 0x4000, 0x4010), BL | 4);
        assert_eq!(with_jump(BL, 0x4010, 0x4000), BL | 0x03ff_fffc);
        assert_eq!(with_jump(BL | 7, 0x4000, 0x4000), BL, "what was there before does not count");
        assert!(is_jump(BL) && is_jump(0x1400_0001) && !is_jump(ADRP) && !is_jump(0x5400_0000));
    }

    #[test]
    fn what_is_in_the_program_needs_no_slot() {
        assert!(is_load(LDR) && !is_load(ADD) && !is_load(0xb940_0108));
        assert_eq!(with_offset(load_to_sum(LDR), 0x4123), Some(ADD | 0x123 << 10));
    }

    #[test]
    fn a_stub_jumps_to_what_is_in_its_slot() {
        let [first, second, third] = stub(0x1_2340, 0x8_4568);
        assert_eq!(page(first, 0x1_2340), 0x8_4000);
        assert_eq!((first & 0x1f, second & 0x3ff), (16, 16 << 5 | 16));
        assert_eq!(second >> 10 & 0xfff, 0x568 / 8);
        assert_eq!(third, 0xd61f_0200);
    }
}
