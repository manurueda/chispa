//! The few instructions that have an address inside, or finish one.
//!
//! Source of the encodings: Arm's Architecture Reference Manual, sections C4.1.86 to C4.1.94, and what
//! `objdump` says of them in the tests.

/// What an instruction does with addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operation {
    /// `b`.
    Jump { to: u64 },
    /// `bl`.
    Call { to: u64 },
    /// `b.cond`, `cbz`, `tbz` and their opposites.
    MayJump { to: u64 },
    /// `adr`.
    Address { register: u8, address: u64 },
    /// `adrp`, which gives a multiple of 4 KB.
    Page { register: u8, address: u64 },
    /// `add` of a number to 64 bits.
    Add { register: u8, from: u8, offset: u64 },
    /// `ldr` of 64 bits.
    Load { register: u8, from: u8, offset: u64 },
    /// Any other load or store at a register plus a number.
    Access { from: u8, offset: u64 },
    /// `ldr` of something at a fixed distance.
    LoadNear { register: u8, address: u64 },
    /// `br`.
    JumpToRegister { register: u8 },
    /// `mov` of 64 bits, between two registers.
    Copy { register: u8, from: u8 },
    /// Nothing that matters here.
    Other,
}

/// The instructions of some code, in order.
pub(crate) fn words(code: &[u8]) -> impl Iterator<Item = u32> {
    code.as_chunks().0.iter().map(|it| u32::from_le_bytes(*it))
}

/// What the instruction at an address does.
pub(crate) fn decode(word: u32, address: u64) -> Operation {
    let near = |bits, from| address.wrapping_add_signed(signed(word, bits, from) * 4);
    let register = (word & 31) as u8;
    let from = (word >> 5 & 31) as u8;
    let number = u64::from(word >> 10 & 0xfff);
    if word & 0xfc00_0000 == 0x1400_0000 {
        Operation::Jump { to: near(26, 0) }
    } else if word & 0xfc00_0000 == 0x9400_0000 {
        Operation::Call { to: near(26, 0) }
    } else if word & 0xff00_0000 == 0x5400_0000 || word & 0x7e00_0000 == 0x3400_0000 {
        Operation::MayJump { to: near(19, 5) }
    } else if word & 0x7e00_0000 == 0x3600_0000 {
        Operation::MayJump { to: near(14, 5) }
    } else if word & 0x1f00_0000 == 0x1000_0000 {
        let distance = signed(word, 19, 5) << 2 | i64::from(word >> 29 & 3);
        if word >> 31 == 0 {
            Operation::Address { register, address: address.wrapping_add_signed(distance) }
        } else {
            Operation::Page { register, address: (address & !0xfff).wrapping_add_signed(distance << 12) }
        }
    } else if word & 0xff80_0000 == 0x9100_0000 {
        let is_shifted = word >> 22 & 1 != 0;
        Operation::Add { register, from, offset: if is_shifted { number << 12 } else { number } }
    } else if word & 0xffc0_0000 == 0xf940_0000 {
        Operation::Load { register, from, offset: number * 8 }
    } else if word & 0x3b00_0000 == 0x3900_0000 {
        // Vectors of 128 bits have the size of a byte and a bit of their own.
        let is_vector = word >> 26 & 1 != 0 && word >> 23 & 1 != 0;
        let scale = if is_vector { 4 } else { word >> 30 };
        Operation::Access { from, offset: number << scale }
    } else if word & 0x3b00_0000 == 0x1800_0000 {
        Operation::LoadNear { register, address: near(19, 5) }
    } else if word & 0xffff_fc1f == 0xd61f_0000 {
        Operation::JumpToRegister { register: from }
    } else if word & 0xffe0_ffe0 == 0xaa00_03e0 {
        Operation::Copy { register, from: (word >> 16 & 31) as u8 }
    } else {
        Operation::Other
    }
}

/// A place in the stack, as the distance to one of the two registers that point to it.
pub(crate) type Slot = (u8, i64);

/// A register of 64 bits that waits in the stack while it is needed for something else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    /// `str`, or `stur`.
    Start { register: u8, slot: Slot },
    /// `ldr`, or `ldur`.
    End { register: u8, slot: Slot },
}

impl Wait {
    /// What an instruction does with the stack, if it is only this.
    pub fn by(word: u32) -> Option<Self> {
        let (register, base) = ((word & 31) as u8, (word >> 5 & 31) as u8);
        let far = (base, i64::from(word >> 10 & 0xfff) * 8);
        let near = (base, signed(word, 9, 12));
        let wait = match (word & 0xffc0_0000, word & 0xffe0_0c00) {
            (0xf900_0000, _) => Self::Start { register, slot: far },
            (0xf940_0000, _) => Self::End { register, slot: far },
            (_, 0xf800_0000) => Self::Start { register, slot: near },
            (_, 0xf840_0000) => Self::End { register, slot: near },
            _ => return None,
        };
        matches!(base, 29 | 31).then_some(wait)
    }
}

/// A branch, a load or a store without the address that it has inside. A load is the same whichever the way to say
/// from where. Anything else stays as it is.
pub(crate) fn without_address(word: u32) -> u32 {
    match decode(word, 0) {
        Operation::Jump { .. } | Operation::Call { .. } => word & 0xfc00_0000,
        Operation::MayJump { .. } if word & 0x7e00_0000 == 0x3600_0000 => word & !(0x3fff << 5),
        Operation::MayJump { .. } => word & !(0x7_ffff << 5),
        Operation::Load { .. } | Operation::Access { .. } => word & !(0x1_ffff << 5),
        Operation::LoadNear { register, .. } => {
            let from_far = match (word >> 26 & 1, word >> 30) {
                (0, 0) => 0xb940_0000,
                (0, 1) => 0xf940_0000,
                (0, 2) => 0xb980_0000,
                (0, _) => 0xf980_0000,
                (_, 0) => 0xbd40_0000,
                (_, 1) => 0xfd40_0000,
                (_, _) => 0x3dc0_0000,
            };
            from_far | u32::from(register)
        }
        _ => word,
    }
}

/// Whether it goes where a register says: `br`, `blr` and `ret`, with a signature to check or without.
pub(crate) fn is_to_register(word: u32) -> bool {
    word & 0xfe00_0000 == 0xd600_0000
}

/// Whether an instruction is `bl`, or one of the kinds of `blr`.
pub(crate) fn is_call(word: u32) -> bool {
    matches!(decode(word, 0), Operation::Call { .. }) || word & 0xfe60_0000 == 0xd620_0000
}

/// A number with sign inside an instruction: how many bits, and from which one.
fn signed(word: u32, bits: u32, from: u32) -> i64 {
    let top = 32 - bits;
    i64::from((word >> from << top) as i32 >> top)
}

#[cfg(test)]
mod tests {
    use super::Operation::*;
    use super::*;

    /// Each one as an assembler wrote it, with its address and what `objdump` says.
    #[test]
    fn instructions_are_read_as_objdump_does() {
        for (word, address, text, expected) in [
            (0x1400_0002, 0x00, "b 0x8", Jump { to: 8 }),
            (0x97ff_ffff, 0x04, "bl 0x0", Call { to: 0 }),
            (0x54ff_ffc1, 0x08, "b.ne 0x0", MayJump { to: 0 }),
            (0xb4ff_ffa3, 0x0c, "cbz x3, 0x0", MayJump { to: 0 }),
            (0x3500_0183, 0x10, "cbnz w3, 0x40", MayJump { to: 0x40 }),
            (0xb60f_ff63, 0x14, "tbz x3, #0x21, 0x0", MayJump { to: 0 }),
            (0x3718_0143, 0x18, "tbnz w3, #0x3, 0x40", MayJump { to: 0x40 }),
            (0x30ff_ff25, 0x1c, "adr x5, 0x1", Address { register: 5, address: 1 }),
            (0x9000_0005, 0x20, "adrp x5, 0x0", Page { register: 5, address: 0 }),
            (0x9000_0025, 0x24, "adrp x5, 0x4000", Page { register: 5, address: 0x4000 }),
            (0xf0ff_fff0, 0x2094, "adrp x16, 0x1000", Page { register: 16, address: 0x1000 }),
            (0x9104_8cc5, 0x28, "add x5, x6, #0x123", Add { register: 5, from: 6, offset: 0x123 }),
            (0x9144_8cc5, 0x2c, "add x5, x6, #0x123, lsl #12", Add { register: 5, from: 6, offset: 0x123000 }),
            (0x1104_8cc5, 0x30, "add w5, w6, #0x123", Other),
            (0xb104_8cc5, 0x34, "adds x5, x6, #0x123", Other),
            (0xf940_1610, 0x38, "ldr x16, [x16, #0x28]", Load { register: 16, from: 16, offset: 0x28 }),
            (0xf940_1441, 0x9c, "ldr x1, [x2, #0x28]", Load { register: 1, from: 2, offset: 0x28 }),
            (0xb940_2841, 0x3c, "ldr w1, [x2, #0x28]", Access { from: 2, offset: 0x28 }),
            (0x3940_a041, 0x40, "ldrb w1, [x2, #0x28]", Access { from: 2, offset: 0x28 }),
            (0x7940_5041, 0x44, "ldrh w1, [x2, #0x28]", Access { from: 2, offset: 0x28 }),
            (0x3dc0_1041, 0x48, "ldr q1, [x2, #0x40]", Access { from: 2, offset: 0x40 }),
            (0xfd40_2041, 0x4c, "ldr d1, [x2, #0x40]", Access { from: 2, offset: 0x40 }),
            (0xf900_1441, 0x50, "str x1, [x2, #0x28]", Access { from: 2, offset: 0x28 }),
            (0xf980_1440, 0x54, "prfm pldl1keep, [x2, #0x28]", Access { from: 2, offset: 0x28 }),
            (0xb980_2841, 0x8c, "ldrsw x1, [x2, #0x28]", Access { from: 2, offset: 0x28 }),
            (0x58ff_fd41, 0x58, "ldr x1, 0x0", LoadNear { register: 1, address: 0 }),
            (0x18ff_ff21, 0x5c, "ldr w1, 0x40", LoadNear { register: 1, address: 0x40 }),
            (0x98ff_ff01, 0x60, "ldrsw x1, 0x40", LoadNear { register: 1, address: 0x40 }),
            (0x9cff_fee1, 0x64, "ldr q1, 0x40", LoadNear { register: 1, address: 0x40 }),
            (0xd61f_0200, 0x6c, "br x16", JumpToRegister { register: 16 }),
            (0xaa08_03f3, 0x94, "mov x19, x8", Copy { register: 19, from: 8 }),
            (0xaa08_0033, 0x98, "orr x19, x1, x8", Other),
            (0xd71f_0a11, 0x70, "braa x16, x17", Other),
            (0xd63f_0200, 0x74, "blr x16", Other),
            (0xd65f_03c0, 0x78, "ret", Other),
            (0xd503_201f, 0x7c, "nop", Other),
            (0xb880_4041, 0x80, "ldursw x1, [x2, #0x4]", Other),
            (0xf863_6841, 0x84, "ldr x1, [x2, x3]", Other),
            (0xf840_8441, 0x88, "ldr x1, [x2], #0x8", Other),
            (0xf820_1441, 0x90, "ldraa x1, [x2, #0x8]", Other),
        ] {
            assert_eq!(decode(word, address), expected, "{text}");
        }
    }

    #[test]
    fn without_its_address_a_branch_is_still_the_same_kind() {
        for (one, other) in [
            (0x1400_0002, 0x17ff_ffff),
            (0x97ff_ffff, 0x9400_0001),
            (0x54ff_ffc1, 0x5400_0041),
            (0xb4ff_ffa3, 0xb400_0183),
            (0xb60f_ff63, 0xb608_0143),
        ] {
            assert_eq!(without_address(one), without_address(other), "{one:#x} and {other:#x}");
        }
        // `b.ne` and `b.eq`, `cbz` of two registers, and `tbz` of two bits.
        for (one, other) in [(0x54ff_ffc1, 0x54ff_ffc0), (0xb4ff_ffa3, 0xb4ff_ffa4), (0xb60f_ff63, 0xb61f_ff63)] {
            assert_ne!(without_address(one), without_address(other), "{one:#x} and {other:#x}");
        }
    }

    #[test]
    fn without_its_address_a_load_is_the_same_from_near_and_from_far() {
        for (far, near, text) in [
            (0xf940_1441, 0x58ff_fd41, "ldr x1"),
            (0xb940_2841, 0x18ff_ff21, "ldr w1"),
            (0xb980_2841, 0x98ff_ff01, "ldrsw x1"),
            (0x3dc0_1041, 0x9cff_fee1, "ldr q1"),
            (0xfd40_2041, 0x5c00_0001, "ldr d1"),
            (0xbd40_2041, 0x1c00_0001, "ldr s1"),
            (0xf980_1440, 0xd800_0000, "prfm pldl1keep"),
        ] {
            assert_eq!(without_address(far), without_address(near), "{text}");
        }
        assert_ne!(without_address(0xf940_1441), without_address(0xb940_2841));
        // Anything else stays as it is, with its numbers.
        assert_eq!(without_address(0x1104_8cc5), 0x1104_8cc5);
        assert_eq!(without_address(0xf840_8441), 0xf840_8441);
    }

    #[test]
    fn registers_that_wait_in_the_stack_are_followed() {
        for (word, text, expected) in [
            (0xf900_0be8, "str x8, [sp, #0x10]", Some(Wait::Start { register: 8, slot: (31, 0x10) })),
            (0xf940_0bef, "ldr x15, [sp, #0x10]", Some(Wait::End { register: 15, slot: (31, 0x10) })),
            (0xf81e_83a8, "stur x8, [x29, #-0x18]", Some(Wait::Start { register: 8, slot: (29, -0x18) })),
            (0xf85e_83af, "ldur x15, [x29, #-0x18]", Some(Wait::End { register: 15, slot: (29, -0x18) })),
            // Only half of a register, a place that is not in the stack, and a stack that moves.
            (0xb900_13e8, "str w8, [sp, #0x10]", None),
            (0xf900_0828, "str x8, [x1, #0x10]", None),
            (0xf81f_0fe8, "str x8, [sp, #-0x10]!", None),
        ] {
            assert_eq!(Wait::by(word), expected, "{text}");
        }
    }
}
