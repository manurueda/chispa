//! Whether a program may use the third argument that the system gives to the function where it starts. That is the
//! list of all its variables, and nobody would see it look there.
//!
//! So we read the code. Programs in Rust write over the argument at once. Most of those in C do not know that it
//! exists, and leave it where it is. But any function can use that register for itself, so nobody finds there after
//! a call what was there before. If a program wants the argument, it uses it or keeps it somewhere else before it
//! calls the system for the first time, and that is not far from the start.

/// What we need to know about the memory of a program.
pub trait Memory {
    /// The instruction at an address, if there is code there and it is not of the system.
    fn instruction(&self, address: usize) -> Option<u32>;
    /// What the code would load from an address.
    fn load(&self, address: usize) -> usize;
    fn is_of_the_system(&self, address: usize) -> bool;
    /// Whether it is the only function of the system that promises to leave every register as it was. Programs call
    /// it to know whether there is room in the stack, before anything else.
    fn leaves_all_as_it_was(&self, address: usize) -> bool;
}

/// Follows the code from where the program starts, by all the ways that it can go. If something is not clear, or
/// takes too long, the argument may be used.
pub fn may_use_all_variables(start: usize, memory: &dyn Memory) -> bool {
    const ENOUGH: usize = 2000;
    Walk { memory, steps: ENOUGH }.follow(start) == Fate::Used
}

/// What becomes of the argument from some point on.
#[derive(Clone, Copy, PartialEq)]
enum Fate {
    /// Somebody may use it.
    Used,
    /// There is something else in the register.
    Lost,
    /// It is still there when that function ends.
    Kept,
}

struct Walk<'a> {
    memory: &'a dyn Memory,
    /// How many more instructions we are going to read.
    steps: usize,
}

impl Walk<'_> {
    fn follow(&mut self, mut at: usize) -> Fate {
        if self.memory.leaves_all_as_it_was(at) {
            return Fate::Kept;
        }
        // It can end in several ways, and only one of them has to leave the argument there.
        let mut fate = Fate::Lost;
        while !self.memory.is_of_the_system(at) {
            let Some(it) = self.memory.instruction(at).filter(|_| self.steps > 0) else { return Fate::Used };
            self.steps -= 1;
            let target = |place: u32, size: u32| {
                let distance = (it << (32 - place - size)) as i32 >> (32 - size);
                at.wrapping_add_signed(distance as isize * SIZE as isize)
            };
            let far = self.far_away(at, it);
            let next = at + if far.is_some() { 3 * SIZE } else { SIZE };
            let what = match far {
                Some((_, true)) => Does::Calls,
                Some((_, false)) => Does::Goes,
                None => what_it_does(it),
            };
            let there = far.map_or_else(|| target(0, 26), |(address, _)| address);
            at = match what {
                Does::Nothing => next,
                Does::Uses => return Fate::Used,
                Does::Writes | Does::Stops => return fate,
                Does::Returns => return Fate::Kept,
                Does::Goes => there,
                Does::Calls => match self.follow(there) {
                    Fate::Kept => next,
                    Fate::Used => return Fate::Used,
                    Fate::Lost => return fate,
                },
                Does::MayGo { size } => {
                    match self.follow(target(5, size)) {
                        Fate::Used => return Fate::Used,
                        Fate::Kept => fate = Fate::Kept,
                        Fate::Lost => {}
                    }
                    next
                }
            };
        }
        fate
    }

    /// To go to another library, or to call it, there are three instructions: two load the address in a register,
    /// and the last one goes there. Gives the address, and whether it is a call.
    fn far_away(&self, at: usize, page: u32) -> Option<(usize, bool)> {
        let register = page & 0x1f;
        if page & 0x9f00_0000 != 0x9000_0000 || register == REGISTER {
            return None;
        }
        let (load, go) = (self.memory.instruction(at + SIZE)?, self.memory.instruction(at + 2 * SIZE)?);
        let is_call = match go ^ register << 5 {
            0xd63f_0000 => true,
            0xd61f_0000 => false,
            _ => return None,
        };
        if load & 0xffc0_03ff != 0xf940_0000 | register << 5 | register {
            return None;
        }
        // How many pages away it is: the last two bits are in another place.
        let pages = ((page << 8) as i32 >> 13 << 2) as isize | (page >> 29 & 3) as isize;
        let table = (at & !0xfff).wrapping_add_signed(pages << 12);
        Some((self.memory.load(table + (load >> 10 & 0xfff) as usize * size_of::<usize>()), is_call))
    }
}

/// Every instruction has the same size.
const SIZE: usize = 4;

/// The register with the argument.
const REGISTER: u32 = 2;

/// What an instruction does with the argument, or where it goes next.
#[derive(Clone, Copy)]
enum Does {
    Nothing,
    Uses,
    Writes,
    Goes,
    /// It says how far in so many bits.
    MayGo {
        size: u32,
    },
    Calls,
    Returns,
    Stops,
}

/// Shapes of instructions: some bits, what they are in that shape, and what it does if the argument is not in any
/// of the places where it says which registers it uses. If it says `Writes`, that is only when the argument is in the
/// first place and in no other. The first shape that is right for an instruction is its own.
const SHAPES: [(u32, u32, Does, &[u32]); 29] = [
    (0xfc00_0000, 0x1400_0000, Does::Goes, &[]),
    (0xfc00_0000, 0x9400_0000, Does::Calls, &[]),
    (0xff00_0010, 0x5400_0000, Does::MayGo { size: 19 }, &[]),
    (0x7e00_0000, 0x3400_0000, Does::MayGo { size: 19 }, &[0]),
    (0x7e00_0000, 0x3600_0000, Does::MayGo { size: 14 }, &[0]),
    (0xffff_ffff, 0xd65f_03c0, Does::Returns, &[]),
    (0xffe0_001f, 0xd420_0000, Does::Stops, &[]),
    // Those that only say something to the processor.
    (0xffff_f01f, 0xd503_201f, Does::Nothing, &[]),
    // An address near the code. A number, which can be only for a part of the register.
    (0x1f00_0000, 0x1000_0000, Does::Writes, &[0]),
    (0x7f80_0000, 0x7280_0000, Does::Nothing, &[0]),
    (0x1f80_0000, 0x1280_0000, Does::Writes, &[0]),
    // Some bits of a register, which can also go in a part of another one. Some of two. A register and a number.
    (0x7f80_0000, 0x3300_0000, Does::Nothing, &[0, 5]),
    (0x1f80_0000, 0x1380_0000, Does::Writes, &[0, 5, 16]),
    (0x1c00_0000, 0x1000_0000, Does::Writes, &[0, 5]),
    // Only registers: sums and bits, one of two, products, and the rest.
    (0x1e00_0000, 0x0a00_0000, Does::Writes, &[0, 5, 16]),
    (0x1fe0_0000, 0x1a80_0000, Does::Writes, &[0, 5, 16]),
    (0x1f00_0000, 0x1b00_0000, Does::Writes, &[0, 5, 10, 16]),
    (0x0e00_0000, 0x0a00_0000, Does::Nothing, &[0, 5, 10, 16]),
    // Between memory and registers for numbers that are not whole, or several at once. Those are others.
    (0x3e00_0000, 0x2c00_0000, Does::Nothing, &[5]),
    (0x3f00_0000, 0x3d00_0000, Does::Nothing, &[5]),
    (0x3f20_0000, 0x3c00_0000, Does::Nothing, &[5]),
    (0x0e00_0000, 0x0c00_0000, Does::Nothing, &[5, 16]),
    (0x0e00_0000, 0x0e00_0000, Does::Nothing, &[5]),
    // From memory, and to memory: one register or two, and an address with a number.
    (0x3b40_0000, 0x3940_0000, Does::Writes, &[0, 5]),
    (0x3b60_0000, 0x3840_0000, Does::Writes, &[0, 5]),
    (0x3a40_0000, 0x2840_0000, Does::Writes, &[0, 5, 10]),
    (0x3a00_0000, 0x2800_0000, Does::Nothing, &[0, 5, 10]),
    (0x3b00_0000, 0x3900_0000, Does::Nothing, &[0, 5]),
    (0x0e00_0000, 0x0800_0000, Does::Nothing, &[0, 5, 10, 16]),
];

fn what_it_does(it: u32) -> Does {
    let Some((_, _, does, places)) = SHAPES.iter().find(|(bits, shape, ..)| it & bits == *shape) else {
        return Does::Uses;
    };
    let mut mentions = places.iter().filter(|place| it >> **place & 0x1f == REGISTER);
    match (does, mentions.next(), mentions.next()) {
        (Does::Writes, Some(0), None) => Does::Writes,
        (Does::Writes, None, _) => Does::Nothing,
        (does, None, _) => *does,
        _ => Does::Uses,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: usize = 0x5000;
    const SYSTEM: usize = 1 << 40;
    const LOOKS_AT_THE_STACK: usize = SYSTEM + 8;

    /// Some code, and the only address that it can load, with where that is.
    struct Program {
        code: Vec<u32>,
        table: [usize; 2],
    }

    impl Memory for Program {
        fn instruction(&self, address: usize) -> Option<u32> {
            self.code.get(address.checked_sub(START)? / SIZE).copied()
        }

        fn load(&self, address: usize) -> usize {
            assert_eq!(address, self.table[0]);
            self.table[1]
        }

        fn is_of_the_system(&self, address: usize) -> bool {
            address >= SYSTEM
        }

        fn leaves_all_as_it_was(&self, address: usize) -> bool {
            address == LOOKS_AT_THE_STACK
        }
    }

    fn may_use(code: &[u32]) -> bool {
        may_use_all_variables(START, &Program { code: code.into(), table: [0; 2] })
    }

    const RETURN: u32 = 0xd65f_03c0;
    /// `ldr x8, [x2]`.
    const USES: u32 = 0xf940_0048;
    /// `mov x2, x1`.
    const WRITES: u32 = 0xaa01_03e2;

    /// Goes that many instructions away.
    fn go(by: i32) -> u32 {
        0x1400_0000 | by as u32 & 0x3ff_ffff
    }

    fn call(by: i32) -> u32 {
        0x9400_0000 | by as u32 & 0x3ff_ffff
    }

    /// `cbz x0`, which may go there.
    fn may_go(by: i32) -> u32 {
        0xb400_0000 | (by as u32 & 0x7_ffff) << 5
    }

    #[test]
    fn what_each_instruction_does() {
        for (what, code, uses) in [
            ("ret", RETURN, false),
            ("mov x2, x1", WRITES, false),
            ("mov w2, w0", 0x2a00_03e2, false),
            ("mov w2, #0", 0x5280_0002, false),
            ("add x2, sp, #8", 0x9100_23e2, false),
            ("adr x2, 0", 0x1000_0002, false),
            ("csel x2, x0, x1, eq", 0x9a81_0002, false),
            ("madd x2, x0, x1, x3", 0x9b01_0c02, false),
            ("ubfx x2, x0, #1, #2", 0xd341_0802, false),
            ("extr x2, x0, x1, #3", 0x93c1_0c02, false),
            ("ldr x2, [sp]", 0xf940_03e2, false),
            ("ldur x2, [x29, #-8]", 0xf85f_83a2, false),
            ("ldp x2, x3, [sp]", 0xa940_0fe2, false),
            ("brk #1", 0xd420_0020, false),
            ("ldr x8, [x2]", USES, true),
            ("mov x19, x2", 0xaa02_03f3, true),
            ("add x2, x2, #8", 0x9100_2042, true),
            ("movk x2, #1", 0xf280_0022, true),
            ("bfi x2, x0, #1, #2", 0xb37f_0402, true),
            ("extr x0, x1, x2, #3", 0x93c2_0c20, true),
            ("csel x0, x2, x1, eq", 0x9a81_0040, true),
            ("madd x0, x0, x1, x2", 0x9b01_0800, true),
            ("str x2, [sp]", 0xf900_03e2, true),
            ("stur x2, [x29, #-8]", 0xf81f_83a2, true),
            ("stp x1, x2, [sp]", 0xa900_0be1, true),
            ("ldr x8, [x1, x2]", 0xf862_6828, true),
            ("ldr q0, [x2]", 0x3dc0_0040, true),
            ("ldr q0, [x1, x2]", 0x3ce2_6820, true),
            ("swp x2, x0, [x1]", 0xf822_8020, true),
            ("cas x2, x0, [x1]", 0xc8a2_7c20, true),
            ("stlr x2, [x0]", 0xc89f_fc02, true),
            ("fmov d0, x2", 0x9e67_0040, true),
            ("cbz x2, 0", 0xb400_0002, true),
            ("tbz w2, #1, 0", 0x3608_0002, true),
            // It has no place to write, so it is not `x2` that is there.
            ("ccmp x0, x1, #2, eq", 0xfa41_0002, true),
            // We do not know where these go.
            ("blr x8", 0xd63f_0100, true),
            ("br x2", 0xd61f_0040, true),
            ("svc #0x80", 0xd400_1001, true),
        ] {
            assert_eq!(may_use(&[code, RETURN]), uses, "{what}");
        }
    }

    #[test]
    fn what_says_nothing_about_the_argument_goes_on() {
        for (what, code) in [
            ("nop", 0xd503_201f),
            ("bti c", 0xd503_245f),
            ("pacibsp", 0xd503_237f),
            ("stp x29, x30, [sp, #-16]!", 0xa9bf_7bfd),
            ("sub sp, sp, #48", 0xd100_c3ff),
            ("cmp x0, #0", 0xf100_001f),
            ("movi.2d v2, #0", 0x6f00_e402),
            ("str q2, [sp]", 0x3d80_03e2),
            ("stp d9, d8, [sp, #32]", 0x6d02_23e9),
            ("ldrb w8, [x0]", 0x3940_0008),
        ] {
            assert!(may_use(&[code, USES]), "{what}");
            assert!(!may_use(&[code, WRITES, USES]), "{what}");
        }
    }

    #[test]
    fn every_way_that_the_code_can_go_counts() {
        assert!(may_use(&[may_go(2), RETURN, USES]));
        assert!(may_use(&[may_go(2), USES, RETURN]));
        assert!(!may_use(&[may_go(3), WRITES, RETURN, WRITES, RETURN]));
        assert!(may_use(&[go(3), USES, RETURN, go(-2)]));
        assert!(!may_use(&[go(2), USES, RETURN]));
        // `b.eq` and `tbz w0`.
        assert!(may_use(&[0x5400_0040, RETURN, USES]));
        assert!(may_use(&[0x3600_0040, RETURN, USES]));
    }

    #[test]
    fn a_function_of_the_program_gets_the_argument_too() {
        assert!(may_use(&[call(2), RETURN, USES]));
        // It comes back with the argument in its place, and then somebody uses it.
        assert!(may_use(&[call(3), USES, RETURN, RETURN]));
        assert!(!may_use(&[call(3), USES, RETURN, WRITES, RETURN]));
        // It only comes back with the argument sometimes.
        assert!(may_use(&[call(3), USES, RETURN, may_go(3), WRITES, RETURN, RETURN]));
    }

    #[test]
    fn what_does_not_end_or_is_not_code_may_use_it() {
        assert!(may_use(&[go(0)]));
        assert!(may_use(&[call(0)]));
        assert!(may_use(&[go(1000)]));
        assert!(may_use(&[]));
    }

    /// Goes to the address that is in a table, with the three instructions that the linker uses.
    fn far_away(table: usize, register: u32, last: u32) -> [u32; 3] {
        let pages = (table >> 12).wrapping_sub(START >> 12) as u32;
        let page = 0x9000_0000 | (pages & 3) << 29 | (pages >> 2 & 0x7_ffff) << 5 | register;
        let load = 0xf940_0000 | ((table as u32 & 0xfff) / 8) << 10 | register << 5 | register;
        [page, load, last | register << 5]
    }

    const CALLS: u32 = 0xd63f_0000;
    const GOES: u32 = 0xd61f_0000;

    #[test]
    fn nobody_finds_the_argument_after_a_call_to_the_system() {
        for table in [0x1_2348, 0x3ff8, 0x1008, 0x7654_3210] {
            for (last, target, uses) in [
                (CALLS, SYSTEM, false),
                (GOES, SYSTEM, false),
                (CALLS, LOOKS_AT_THE_STACK, true),
                // Another library, which starts where the program says that it returns, or right after.
                (CALLS, START + 5 * SIZE, true),
                (CALLS, START + 4 * SIZE, true),
                (GOES, START + 4 * SIZE, false),
            ] {
                for register in [8, 16] {
                    let mut code = far_away(table, register, last).to_vec();
                    code.extend([USES, RETURN, USES]);
                    let program = Program { code, table: [table, target] };
                    assert_eq!(may_use_all_variables(START, &program), uses, "{table:x} {last:x} {target:x}");
                }
            }
        }
    }
}
