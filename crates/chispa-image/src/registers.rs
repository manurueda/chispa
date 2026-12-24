//! Which of the 31 general registers an instruction reads and which ones it changes.
//!
//! Source of the encodings: Arm's Architecture Reference Manual, section C4.1.

/// What an instruction does with the registers, one bit for each. The stack has none, because no linker writes an
/// address there. What a call does to them is for whoever calls to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Uses {
    pub read: u32,
    pub changed: u32,
}

/// What an instruction does with the registers. One that we do not know may read anything that it names.
pub(crate) fn uses(word: u32) -> Uses {
    let named = Named::by(word);
    let Named { low, base, middle, high } = named;
    let (read, changed) = match word >> 25 & 15 {
        0b1000 | 0b1001 => (with_number(word, named), low),
        0b1010 | 0b1011 => jump_or_system(word, named),
        0b0101 | 0b1101 => with_registers(word, named),
        0b0100 | 0b0110 | 0b1100 | 0b1110 => memory(word, named),
        0b0111 | 0b1111 => vector(word, named),
        _ => (low | base | middle | high, low),
    };
    // The last number is the stack, or none.
    Uses { read: read & !(1 << 31), changed: changed & !(1 << 31) }
}

/// The register in each of the four places where an instruction can name one.
#[derive(Clone, Copy)]
struct Named {
    low: u32,
    base: u32,
    middle: u32,
    high: u32,
}

impl Named {
    fn by(word: u32) -> Self {
        let at = |place: u32| 1 << (word >> place & 31);
        Self { low: at(0), base: at(5), middle: at(10), high: at(16) }
    }
}

fn bit(word: u32, place: u32) -> bool {
    word >> place & 1 != 0
}

/// Arithmetic with a number inside. All of it changes the first register.
fn with_number(word: u32, Named { low, base, high, .. }: Named) -> u32 {
    let kind = word >> 29 & 3;
    match word >> 23 & 7 {
        // `adr` and `adrp`.
        0 | 1 => 0,
        // `movk` and `bfm` keep a part of what was there.
        5 if kind == 3 => low,
        5 => 0,
        6 if kind == 1 => base | low,
        7 => base | high,
        _ => base,
    }
}

fn jump_or_system(word: u32, Named { low, base, .. }: Named) -> (u32, u32) {
    if word & 0x7c00_0000 == 0x3400_0000 {
        // `cbz`, `tbz` and their opposites.
        (low, 0)
    } else if word & 0xfe00_0000 == 0xd600_0000 {
        // `br`, `blr` and `ret`. Some check a signature with another register.
        (if bit(word, 11) { base | low } else { base }, 0)
    } else if word & 0xff00_0000 == 0xd500_0000 {
        // `mrs`, or `msr` and the rest.
        if bit(word, 21) { (0, low) } else { (low, 0) }
    } else {
        (0, 0)
    }
}

/// Arithmetic between registers.
fn with_registers(word: u32, Named { low, base, middle, high }: Named) -> (u32, u32) {
    match (bit(word, 28), word >> 21 & 15) {
        // `madd` and the like.
        (true, 8..) => (base | high | middle, low),
        // `ccmp`, with a register or a number.
        (true, 2) => (if bit(word, 11) { base } else { base | high }, 0),
        // `clz` and others of one register.
        (true, 6) if bit(word, 30) => (base, low),
        _ => (base | high, low),
    }
}

/// Loads and stores.
fn memory(word: u32, named: Named) -> (u32, u32) {
    let Named { low, base, middle, high } = named;
    let is_vector = bit(word, 26);
    match word >> 28 & 3 {
        // Several vectors at once.
        0 if is_vector => {
            if bit(word, 23) {
                (base | high, base)
            } else {
                (base, 0)
            }
        }
        0 => exclusive(word, named),
        // `ldr` of something near, or the hint for it.
        1 if !bit(word, 24) => (0, if is_vector || word >> 30 == 3 { 0 } else { low }),
        2 => {
            let (read, changed) = match (is_vector, bit(word, 22)) {
                (true, _) => (0, 0),
                (false, true) => (0, low | middle),
                (false, false) => (low | middle, 0),
            };
            (read | base, if bit(word, 23) { changed | base } else { changed })
        }
        _ => one(word, named),
    }
}

/// Loads and stores that check whether somebody else was there.
fn exclusive(word: u32, Named { low, base, middle, high }: Named) -> (u32, u32) {
    match (bit(word, 23), bit(word, 22), bit(word, 21)) {
        // `cas`, and `casp` with two pairs.
        (true, _, true) => (base | low | high, high),
        (false, _, true) if !bit(word, 31) => (base | low | low << 1 | high | high << 1, high | high << 1),
        (_, true, _) => (base, low | middle),
        (_, false, _) => (base | low | middle, high),
    }
}

/// Loads and stores of one register.
fn one(word: u32, Named { low, base, high, .. }: Named) -> (u32, u32) {
    let kind = word >> 22 & 3;
    let is_simple = bit(word, 24) || !bit(word, 21);
    let (read, changed) = match (is_simple, word >> 10 & 3) {
        // `ldadd` and the like: they read and write.
        (false, 0) => return (base | high, low),
        // `ldraa`, which checks a signature.
        (false, 1 | 3) => return (base, if bit(word, 11) { low | base } else { low }),
        (false, _) => (base | high, 0),
        // With the base moved before or after.
        (true, 1 | 3) if !bit(word, 24) => (base, base),
        (true, _) => (base, 0),
    };
    let is_hint = word >> 30 == 3 && kind == 2;
    match kind {
        _ if bit(word, 26) || is_hint => (read, changed),
        0 => (read | low, changed),
        _ => (read, changed | low),
    }
}

/// Decimal numbers and vectors, which have registers of their own. Only a few use a general one.
fn vector(word: u32, Named { low, base, .. }: Named) -> (u32, u32) {
    let (converts, copies) = (word & 0x7f00_0000 == 0x1e00_0000, word & 0x9fe0_8400 == 0x0e00_0400);
    if converts && (!bit(word, 21) || word & 0xfc00 == 0) {
        // `scvtf`, `ucvtf` and `fmov` one way, and the rest the other way.
        if matches!(word >> 16 & 7, 2 | 3 | 7) { (base, 0) } else { (0, low) }
    } else if copies && !bit(word, 29) {
        match word >> 11 & 15 {
            // `dup` and `ins`, or `smov` and `umov`.
            1 | 3 => (base, 0),
            5 | 7 => (0, low),
            _ => (0, 0),
        }
    } else {
        (0, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each instruction as an assembler wrote it, what `objdump` says, and what the manual says that it reads and
    /// changes.
    const TABLE: &[(u32, &str, &[u32], &[u32])] = &[
        (0x9100_0483, "add x3, x4, #0x1", &[4], &[3]),
        (0xf100_047f, "cmp x3, #0x1", &[3], &[]),
        (0x9240_0083, "and x3, x4, #0x1", &[4], &[3]),
        (0xd280_00e9, "mov x9, #0x7", &[], &[9]),
        (0xf2a0_0025, "movk x5, #0x1, lsl #16", &[5], &[5]),
        (0xd341_08e6, "ubfx x6, x7, #1, #2", &[7], &[6]),
        (0xb37f_04e6, "bfi x6, x7, #1, #2", &[6, 7], &[6]),
        (0x93c3_1041, "extr x1, x2, x3, #0x4", &[2, 3], &[1]),
        (0x9000_0008, "adrp x8, 0x0", &[], &[8]),
        (0x1000_0008, "adr x8, 0x24", &[], &[8]),
        (0x1400_0000, "b 0x28", &[], &[]),
        (0x9400_0000, "bl 0x2c", &[], &[]),
        (0x5400_0000, "b.eq 0x30", &[], &[]),
        (0xb400_0001, "cbz x1, 0x34", &[1], &[]),
        (0x3718_0002, "tbnz w2, #0x3, 0x38", &[2], &[]),
        (0xd61f_0200, "br x16", &[16], &[]),
        (0xd63f_0100, "blr x8", &[8], &[]),
        (0xd65f_03c0, "ret", &[30], &[]),
        (0xd53b_4209, "mrs x9, NZCV", &[], &[9]),
        (0xd51b_4209, "msr NZCV, x9", &[9], &[]),
        (0xd400_1001, "svc #0x80", &[], &[]),
        (0xd503_201f, "nop", &[], &[]),
        (0xd503_237f, "pacibsp", &[], &[]),
        (0xd420_0020, "brk #0x1", &[], &[]),
        (0x8b08_00e6, "add x6, x7, x8", &[7, 8], &[6]),
        (0x8b28_48e6, "add x6, x7, w8, uxtw #2", &[7, 8], &[6]),
        (0xaa08_03e6, "mov x6, x8", &[8], &[6]),
        (0x9b10_45ee, "madd x14, x15, x16, x17", &[15, 16, 17], &[14]),
        (0x9b10_7dee, "mul x14, x15, x16", &[15, 16], &[14]),
        (0x9ac3_0841, "udiv x1, x2, x3", &[2, 3], &[1]),
        (0x9a8d_018b, "csel x11, x12, x13, eq", &[12, 13], &[11]),
        (0xfa4a_0124, "ccmp x9, x10, #0x4, eq", &[9, 10], &[]),
        (0xfa4a_0924, "ccmp x9, #0xa, #0x4, eq", &[9], &[]),
        (0x9a03_0041, "adc x1, x2, x3", &[2, 3], &[1]),
        (0xdac0_10a4, "clz x4, x5", &[5], &[4]),
        (0xdac0_0ca4, "rev x4, x5", &[5], &[4]),
        (0x1ac3_4041, "crc32b w1, w2, w3", &[2, 3], &[1]),
        (0x5800_0007, "ldr x7, 0x94", &[], &[7]),
        (0x9c00_0007, "ldr q7, 0x98", &[], &[]),
        (0xd800_0000, "prfm pldl1keep, 0x9c", &[], &[]),
        (0xf940_058b, "ldr x11, [x12, #0x8]", &[12], &[11]),
        (0xf900_058b, "str x11, [x12, #0x8]", &[11, 12], &[]),
        (0x3900_218b, "strb w11, [x12, #0x8]", &[11, 12], &[]),
        (0xb980_098b, "ldrsw x11, [x12, #0x8]", &[12], &[11]),
        (0x39c0_218b, "ldrsb w11, [x12, #0x8]", &[12], &[11]),
        (0xf980_0580, "prfm pldl1keep, [x12, #0x8]", &[12], &[]),
        (0xfd40_058b, "ldr d11, [x12, #0x8]", &[12], &[]),
        (0x3d80_058b, "str q11, [x12, #0x10]", &[12], &[]),
        (0xf85f_f1cd, "ldur x13, [x14, #-0x1]", &[14], &[13]),
        (0xf81f_f1cd, "stur x13, [x14, #-0x1]", &[13, 14], &[]),
        (0xf840_85cd, "ldr x13, [x14], #0x8", &[14], &[13, 14]),
        (0xf840_8dcd, "ldr x13, [x14, #0x8]!", &[14], &[13, 14]),
        (0xf800_85cd, "str x13, [x14], #0x8", &[13, 14], &[14]),
        (0xfc00_8dcd, "str d13, [x14, #0x8]!", &[14], &[14]),
        (0xf871_6a0f, "ldr x15, [x16, x17]", &[16, 17], &[15]),
        (0xf831_6a0f, "str x15, [x16, x17]", &[15, 16, 17], &[]),
        (0xfc71_6a0f, "ldr d15, [x16, x17]", &[16, 17], &[]),
        (0xf8b1_6a00, "prfm pldl1keep, [x16, x17]", &[16, 17], &[]),
        (0xa940_2548, "ldp x8, x9, [x10]", &[10], &[8, 9]),
        (0xa8c1_2548, "ldp x8, x9, [x10], #0x10", &[10], &[8, 9, 10]),
        (0xa9bf_2548, "stp x8, x9, [x10, #-0x10]!", &[8, 9, 10], &[10]),
        (0xa900_2548, "stp x8, x9, [x10]", &[8, 9, 10], &[]),
        (0x6940_2548, "ldpsw x8, x9, [x10]", &[10], &[8, 9]),
        (0x6d40_2548, "ldp d8, d9, [x10]", &[10], &[]),
        (0x6d81_2548, "stp d8, d9, [x10, #0x10]!", &[10], &[10]),
        (0xa840_2548, "ldnp x8, x9, [x10]", &[10], &[8, 9]),
        (0xc85f_7d6a, "ldxr x10, [x11]", &[11], &[10]),
        (0xc80c_7dcd, "stxr w12, x13, [x14]", &[13, 14], &[12]),
        (0xc87f_8861, "ldaxp x1, x2, [x3]", &[3], &[1, 2]),
        (0xc824_8861, "stlxp w4, x1, x2, [x3]", &[1, 2, 3], &[4]),
        (0xc8df_fc41, "ldar x1, [x2]", &[2], &[1]),
        (0xc89f_fc41, "stlr x1, [x2]", &[1, 2], &[]),
        (0xc8a3_7ca4, "cas x3, x4, [x5]", &[3, 4, 5], &[3]),
        (0xf8bf_c041, "ldapr x1, [x2]", &[2], &[1]),
        (0xf821_0062, "ldadd x1, x2, [x3]", &[1, 3], &[2]),
        (0xf821_8062, "swp x1, x2, [x3]", &[1, 3], &[2]),
        (0xf820_04a4, "ldraa x4, [x5]", &[5], &[4]),
        (0xf820_1ca4, "ldraa x4, [x5, #0x8]!", &[5], &[4, 5]),
        (0x4c40_70c0, "ld1.16b { v0 }, [x6]", &[6], &[]),
        (0x4cdf_70c0, "ld1.16b { v0 }, [x6], #16", &[6], &[6]),
        (0x4cc7_70c0, "ld1.16b { v0 }, [x6], x7", &[6, 7], &[6]),
        (0x0d00_04c0, "st1.b { v0 }[1], [x6]", &[6], &[]),
        (0x9e66_0041, "fmov x1, d2", &[], &[1]),
        (0x9e67_0041, "fmov d1, x2", &[2], &[]),
        (0x1e60_4041, "fmov d1, d2", &[], &[]),
        (0x9e78_0083, "fcvtzs x3, d4", &[], &[3]),
        (0x9e64_0083, "fcvtas x3, d4", &[], &[3]),
        (0x9e62_0083, "scvtf d3, x4", &[4], &[]),
        (0x9e58_f5ee, "fcvtzs x14, d15, #0x3", &[], &[14]),
        (0x9e42_f5ee, "scvtf d14, x15, #0x3", &[15], &[]),
        (0x1e67_28c5, "fadd d5, d6, d7", &[], &[]),
        (0x1e66_20a0, "fcmp d5, d6", &[], &[]),
        (0x1e63_0c41, "fcsel d1, d2, d3, eq", &[], &[]),
        (0x0e03_3d28, "umov.b w8, v9[1]", &[], &[8]),
        (0x4e06_2d6a, "smov.h x10, v11[1]", &[], &[10]),
        (0x4e01_0dac, "dup.16b v12, w13", &[13], &[]),
        (0x4e03_1dac, "mov.b v12[1], w13", &[13], &[]),
        (0x4e03_05ac, "dup.16b v12, v13[1]", &[], &[]),
        (0x4e23_8441, "add.16b v1, v2, v3", &[], &[]),
    ];

    #[test]
    fn registers_are_used_as_the_manual_says() {
        let mask = |registers: &[u32]| registers.iter().map(|it| 1 << it).sum();
        for (word, text, read, changed) in TABLE {
            assert_eq!(uses(*word), Uses { read: mask(read), changed: mask(changed) }, "{text}");
        }
    }
}
