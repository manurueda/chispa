//! Which registers have an address that a linker wrote, in each instruction of a function.
//!
//! An address takes two instructions, with anything in between: other instructions, and jumps too. To know what an
//! instruction is about we follow the code as the processor would, once through each place.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::arm64::{Operation, Slot, Wait, decode, is_call, is_to_register};
use crate::numbers::Numbers;
use crate::registers::uses;

/// What a register has, if a linker wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Value {
    /// Nothing that a linker writes. If both programs have run the same code, it is the same in both.
    #[default]
    Own,
    /// The page of something: half of its address. And which instruction of the function put it there.
    Page { address: u64, by: u32 },
    /// The address of something. Used, if something was already read or written there.
    Address { address: u64, is_used: bool },
    /// The address of something of another library: what the loader leaves in the pointer at this address.
    Import(u64),
}

/// What all the general registers have, and what waits in the stack. Few instructions change it, and every place
/// where the processor arrives needs to know it: a copy is only made when something changes.
#[derive(Debug, Clone, Default)]
pub(super) struct Registers(Rc<Values>);

#[derive(Debug, Clone, Default)]
struct Values {
    registers: [Value; 31],
    /// Halves of addresses. Code without optimizations has one or two for a moment.
    waiting: [Option<(Slot, Value)>; 4],
}

impl Registers {
    /// What one has. The one with number 31 is the stack, or none.
    pub fn get(&self, register: u8) -> Value {
        self.0.registers.get(usize::from(register)).copied().unwrap_or_default()
    }

    fn set(&mut self, register: u8, value: Value) {
        if self.get(register) != value
            && let Some(it) = Rc::make_mut(&mut self.0).registers.get_mut(usize::from(register))
        {
            *it = value;
        }
    }

    /// Something goes to the stack, and replaces what was there. Whether it is half of an address, and there was
    /// room for it here.
    fn wait(&mut self, slot: Slot, value: Value) -> bool {
        let is_half = matches!(value, Value::Page { .. });
        if !is_half && self.waiting(slot).is_none() {
            return false;
        }
        let waiting = &mut Rc::make_mut(&mut self.0).waiting;
        for it in waiting.iter_mut() {
            it.take_if(|(taken, _)| *taken == slot);
        }
        let free = waiting.iter_mut().find(|it| it.is_none()).filter(|_| is_half);
        free.map(|it| *it = Some((slot, value))).is_some()
    }

    /// The half of an address that waits in a place of the stack.
    fn waiting(&self, slot: Slot) -> Option<Value> {
        self.0.waiting.iter().flatten().find(|(taken, _)| *taken == slot).map(|(_, value)| *value)
    }
}

/// What a pointer that the loader adjusts will have, if there is one at an address.
pub(super) type Pointers<'p> = dyn Fn(u64) -> Option<Value> + 'p;

/// What an instruction does, for a linker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// Puts an address in a register: a whole one of the program, or something else, as half of one. `nop` too:
    /// linkers leave it when they need fewer instructions.
    Address(Option<u64>),
    /// Reads or writes at an address.
    Access(u64),
    /// Moves half of an address to another register, or to the stack and back.
    Copy,
    /// Goes to an address, always or not.
    Jump(u64),
    /// Nothing that a linker has touched.
    Other,
}

/// One instruction, and what the registers have before it.
pub(super) struct Instruction {
    pub word: u32,
    pub address: u64,
    pub step: Step,
    pub registers: Registers,
}

/// A function, once followed.
pub(super) struct Flow<'f> {
    code: &'f [u8],
    start: u64,
    pointers: &'f Pointers<'f>,
    numbers: &'f Numbers,
    /// What the registers have in each place where the processor can arrive from somewhere else.
    arrivals: BTreeMap<usize, Registers>,
    /// The instructions that put half of an address in a register, without another one that ends it.
    unfinished: BTreeSet<u32>,
    /// Those that put the same half in the same register as another one, on another way to the same place.
    met: BTreeMap<u32, Vec<u32>>,
}

impl<'f> Flow<'f> {
    /// Follows the code that starts at an address.
    pub fn new(code: &'f [u8], start: u64, pointers: &'f Pointers<'f>, numbers: &'f Numbers) -> Self {
        let mut flow = Self {
            code,
            start,
            pointers,
            numbers,
            arrivals: BTreeMap::new(),
            unfinished: BTreeSet::new(),
            met: BTreeMap::new(),
        };
        flow.follow();
        flow.finish_met();
        flow
    }

    /// All the instructions, by address.
    pub fn instructions(&self) -> impl Iterator<Item = Instruction> {
        let mut registers = Registers::default();
        (0..self.count()).map(move |place| {
            if let Some(arrival) = self.arrivals.get(&place) {
                registers = arrival.clone();
            }
            let (word, address) = self.at(place);
            if self.numbers.has(address) {
                return Instruction { word, address, step: Step::Other, registers: Registers::default() };
            }
            let before = registers.clone();
            let step = self.run(place, &mut registers);
            Instruction { word, address, step, registers: before }
        })
    }

    /// The first instruction that puts half of an address in a register for something that we do not understand.
    pub fn unfinished(&self) -> Option<u64> {
        self.unfinished.first().map(|place| self.start + u64::from(*place) * 4)
    }

    fn count(&self) -> usize {
        self.code.len() / 4
    }

    /// The instruction in a place, and its address.
    fn at(&self, place: usize) -> (u32, u64) {
        let word = &self.code[place * 4..place * 4 + 4];
        (u32::from_le_bytes([word[0], word[1], word[2], word[3]]), self.start + place as u64 * 4)
    }

    /// The place of an address, if it is in this function.
    fn place(&self, address: u64) -> Option<usize> {
        let place = usize::try_from(address.checked_sub(self.start)? / 4).ok()?;
        (place < self.count()).then_some(place)
    }

    /// Goes once through each place. In correct code any way to reach one is good to know what the registers have
    /// there, if somebody uses them. So the first one is enough.
    fn follow(&mut self) {
        let mut ways = Ways {
            // Nobody goes through numbers.
            is_known: (0..self.count()).map(|it| self.numbers.has(self.at(it).1)).collect(),
            has_jump: self.places_with_jumps(),
            ready: vec![(0, Registers::default())],
            after_calls: BTreeMap::new(),
            at_table: Registers::default(),
        };
        self.follow_all(&mut ways);
        // What is left is in a table of jumps, or is where a panic lands. Zeros are no instructions.
        for place in 0..self.count() {
            if !ways.is_known[place] && self.at(place).0 != 0 {
                ways.ready.push((place, ways.at_table.clone()));
                self.follow_all(&mut ways);
            }
        }
    }

    /// Follows every way that is open, and those that they open.
    fn follow_all(&mut self, ways: &mut Ways) {
        while let Some((place, registers)) = ways.ready.pop().or_else(|| ways.after_calls.pop_first()) {
            self.follow_one(place, registers, ways);
        }
    }

    /// Goes from one place to the next, as far as the processor does, or to one that we know.
    fn follow_one(&mut self, start: usize, mut registers: Registers, ways: &mut Ways) {
        for place in start.. {
            match ways.is_known.get_mut(place) {
                Some(it) if !*it => *it = true,
                _ => return self.meet(place, &registers),
            }
            if place == start || ways.has_jump[place] {
                self.arrivals.insert(place, registers.clone());
            }
            self.count_halves(place, &registers);
            let step = self.run(place, &mut registers);
            let (word, _) = self.at(place);
            if let (Step::Jump(to), false) = (step, is_call(word)) {
                ways.ready.extend(self.place(to).map(|it| (it, registers.clone())));
            }
            let next = place + 1;
            match After::by(word) {
                After::Next => {}
                // Maybe it never returns, and what comes next is only for whoever jumps there.
                After::Call if ways.has_jump.get(next) == Some(&true) => {
                    ways.after_calls.entry(next).or_insert(registers);
                    return;
                }
                After::Call => {}
                After::Table => {
                    ways.at_table = registers;
                    return;
                }
                After::Nothing => return,
            }
        }
    }

    /// The processor arrives from somewhere else at a place that we know.
    fn meet(&mut self, place: usize, registers: &Registers) {
        let Some(known) = self.arrivals.get(&place).filter(|it| !Rc::ptr_eq(&it.0, &registers.0)) else { return };
        let pairs = (0..31).map(|it| (registers.get(it), known.get(it)));
        let waiting = registers.0.waiting.iter().flatten();
        let pairs = pairs.chain(waiting.map(|(slot, half)| (*half, known.waiting(*slot).unwrap_or_default())));
        for (one, other) in pairs {
            if let (Value::Page { address, by }, Value::Page { address: known, by: first }) = (one, other)
                && address == known
                && by != first
            {
                self.met.entry(first).or_default().push(by);
            }
        }
    }

    /// What ends the half of an address ends those that met it too.
    fn finish_met(&mut self) {
        let mut finished: Vec<_> = self.met.keys().filter(|it| !self.unfinished.contains(it)).copied().collect();
        while let Some(it) = finished.pop() {
            for other in self.met.remove(&it).unwrap_or_default() {
                if self.unfinished.remove(&other) {
                    finished.push(other);
                }
            }
        }
    }

    /// Whether some instruction of the function jumps to each one.
    fn places_with_jumps(&self) -> Vec<bool> {
        let mut has_jump = vec![false; self.count()];
        for place in 0..self.count() {
            let (word, address) = self.at(place);
            if let Operation::Jump { to } | Operation::MayJump { to } = decode(word, address)
                && !self.numbers.has(address)
                && let Some(place) = self.place(to)
            {
                has_jump[place] = true;
            }
        }
        has_jump
    }
}

/// Where the processor can still go in a function, with what the registers have then.
struct Ways {
    /// Whether somebody has gone through each place, or nobody has to.
    is_known: Vec<bool>,
    /// Whether another instruction of the function jumps to each one.
    has_jump: Vec<bool>,
    /// Where some instruction jumps.
    ready: Vec<(usize, Registers)>,
    /// After calls that maybe never return. The jumps to the same place know better, so these are the last.
    after_calls: BTreeMap<usize, Registers>,
    /// What the registers had in the last jump that takes its place from a table.
    at_table: Registers,
}

/// What runs after an instruction, besides where it says.
enum After {
    Next,
    /// The next one, if the call returns.
    Call,
    /// Somewhere that a register says.
    Table,
    Nothing,
}

impl After {
    fn by(word: u32) -> Self {
        let is_to_register = is_to_register(word);
        let is_trap = word & 0xffe0_001f == 0xd420_0000 || word >> 16 == 0;
        match word >> 21 & 7 {
            _ if is_call(word) => Self::Call,
            0 if is_to_register => Self::Table,
            _ if is_to_register || is_trap || matches!(decode(word, 0), Operation::Jump { .. }) => Self::Nothing,
            _ => Self::Next,
        }
    }
}

/// What an instruction does, if it moves half of an address to the stack or back.
fn through_the_stack(word: u32, registers: &mut Registers) -> Option<(Step, Option<(u8, Value)>)> {
    match Wait::by(word)? {
        Wait::Start { register, slot } => registers.wait(slot, registers.get(register)).then_some((Step::Copy, None)),
        Wait::End { register, slot } => registers.waiting(slot).map(|half| (Step::Copy, Some((register, half)))),
    }
}

/// Whether the instruction that comes next can run after this one.
pub(super) fn goes_on(word: u32) -> bool {
    matches!(After::by(word), After::Next | After::Call)
}

/// The registers that a function can change without giving them back: up to 18, and where to return.
const LOST_IN_A_CALL: u32 = ((1 << 19) - 1) | (1 << 30);

pub(super) const NOP: u32 = 0xd503_201f;

impl Flow<'_> {
    /// Runs an instruction, only as far as addresses go.
    fn run(&self, place: usize, registers: &mut Registers) -> Step {
        let (word, address) = self.at(place);
        let (step, result) = through_the_stack(word, registers).unwrap_or_else(|| self.effect(place, registers));
        if let Operation::Load { from, .. } | Operation::Access { from, .. } = decode(word, address)
            && let Value::Address { address, .. } = registers.get(from)
        {
            registers.set(from, Value::Address { address, is_used: true });
        }
        let changed = uses(word).changed | if is_call(word) { LOST_IN_A_CALL } else { 0 };
        for register in (0..31).filter(|it| changed >> it & 1 != 0) {
            registers.set(register, Value::Own);
        }
        if let Some((register, value)) = result {
            registers.set(register, value);
        }
        step
    }

    /// What an instruction does, and the address that it leaves in a register, or half of one.
    fn effect(&self, place: usize, registers: &Registers) -> (Step, Option<(u8, Value)>) {
        let (word, address) = self.at(place);
        // The address of a load or a store, if we know what its register has.
        let sum = |from: u8, offset: u64| match registers.get(from) {
            Value::Page { address, .. } | Value::Address { address, .. } => Some(address.wrapping_add(offset)),
            Value::Own | Value::Import(_) => None,
        };
        let known = |address| Value::Address { address, is_used: false };
        match decode(word, address) {
            Operation::Page { register, address } => {
                (Step::Address(None), Some((register, Value::Page { address, by: place as u32 })))
            }
            Operation::Address { register, address } => {
                (Step::Address(Some(address)), Some((register, known(address))))
            }
            Operation::Add { register, from, offset } => match registers.get(from) {
                Value::Page { address, .. } => {
                    let address = address.wrapping_add(offset);
                    (Step::Address(Some(address)), Some((register, known(address))))
                }
                // Something inside of what was there: any linker leaves it as it is.
                _ => (Step::Other, None),
            },
            Operation::Load { register, from, offset } => match sum(from, offset).map(|it| (it, (self.pointers)(it))) {
                Some((_, Some(pointer))) => (Step::Address(None), Some((register, pointer))),
                Some((to, None)) => (Step::Access(to), None),
                None => (Step::Other, None),
            },
            Operation::Access { from, offset } => (sum(from, offset).map_or(Step::Other, Step::Access), None),
            // Only the whole pointer.
            Operation::LoadNear { register, address } => {
                match (self.pointers)(address).filter(|_| word >> 24 == 0x58) {
                    Some(pointer) => (Step::Address(None), Some((register, pointer))),
                    None => (Step::Access(address), None),
                }
            }
            Operation::Jump { to } | Operation::Call { to } | Operation::MayJump { to } => (Step::Jump(to), None),
            Operation::Copy { register, from } => match registers.get(from) {
                half @ Value::Page { .. } => (Step::Copy, Some((register, half))),
                _ => (Step::Other, None),
            },
            _ if word == NOP => (Step::Address(None), None),
            _ => (Step::Other, None),
        }
    }

    /// Takes note of an instruction that puts half of an address in a register, or that has the other half.
    fn count_halves(&mut self, place: usize, before: &Registers) {
        let (word, address) = self.at(place);
        match decode(word, address) {
            Operation::Page { .. } => {
                self.unfinished.insert(place as u32);
            }
            Operation::Add { from, .. } | Operation::Load { from, .. } | Operation::Access { from, .. } => {
                if let Value::Page { by, .. } = before.get(from) {
                    self.unfinished.remove(&by);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Step::*;
    use super::*;

    /// Where the code of the tests starts. All their `adrp` are for this page.
    const START: u64 = 0x4000;
    const RET: u32 = 0xd65f_03c0;

    /// `bl` to itself, wherever it is.
    const CALL: u32 = 0x9400_0000;

    /// `adrp x8, PAGE`, `ldr x1, [x8, #0x20]` and `cbz x0` to three instructions later.
    const PAGE_IN_8: u32 = 0x9000_0008;
    const LOAD_FROM_8: u32 = 0xf940_1101;
    const SKIP_3: u32 = 0xb400_0060;

    /// What `adrp` does, and what loading a pointer does.
    const HALF: Step = Address(None);
    const POINTER: Step = Address(None);

    /// Follows some code. There is a pointer to something of its own at 0x4100, and to another library at 0x4108.
    fn steps(code: &[u32]) -> Vec<Step> {
        let code: Vec<_> = code.iter().flat_map(|it| it.to_le_bytes()).collect();
        let pointers = |address| match address {
            0x4100 => Some(Value::Address { address: 0x5000, is_used: false }),
            0x4108 => Some(Value::Import(0x4108)),
            _ => None,
        };
        Flow::new(&code, START, &pointers, &Numbers::default()).instructions().map(|it| it.step).collect()
    }

    #[test]
    fn an_address_is_followed_through_a_jump() {
        // Used in both sides, the second time after a `ret`.
        let add = 0x9100_4100; // add x0, x8, #0x10
        let code = [PAGE_IN_8, SKIP_3, add, RET, LOAD_FROM_8, RET];
        assert_eq!(steps(&code), [HALF, Jump(0x4010), Address(Some(0x4010)), Other, Access(0x4020), Other]);
    }

    #[test]
    fn a_register_that_changes_has_no_address_any_more() {
        let copy = 0xaa00_03e8; // mov x8, x0
        assert_eq!(steps(&[PAGE_IN_8, copy, LOAD_FROM_8, RET]), [HALF, Other, Other, Other]);
    }

    #[test]
    fn a_call_keeps_only_some_registers() {
        let (page_in_19, load_from_19) = (0x9000_0013, 0xf940_1261);
        let code = [PAGE_IN_8, page_in_19, CALL, LOAD_FROM_8, load_from_19, RET];
        assert_eq!(steps(&code), [HALF, HALF, Jump(0x4008), Other, Access(0x4020), Other]);
    }

    #[test]
    fn after_a_call_that_never_returns_there_can_be_something_else() {
        // Whoever jumps there knows what the registers have.
        let code = [PAGE_IN_8, SKIP_3, NOP, CALL, LOAD_FROM_8, RET];
        assert_eq!(steps(&code)[4], Access(0x4020));
        // Unless only the code after the call does.
        let again = 0xb5ff_ffe1; // cbnz x1 to the instruction before
        let code = [CALL, PAGE_IN_8, LOAD_FROM_8, again, RET];
        assert_eq!(steps(&code), [Jump(0x4000), HALF, Access(0x4020), Jump(0x4008), Other]);
    }

    #[test]
    fn what_nobody_seems_to_reach_comes_from_a_table_of_jumps() {
        let jump = 0xd61f_0120; // br x9
        assert_eq!(steps(&[PAGE_IN_8, jump, LOAD_FROM_8, RET]), [HALF, Other, Access(0x4020), Other]);
    }

    #[test]
    fn a_pointer_of_the_loader_has_an_address_too() {
        // adrp x8, PAGE; ldr x8, [x8, #0x100]; ldr x9, [x8, #8]
        let own = [PAGE_IN_8, 0xf940_8108, 0xf940_0509, RET];
        assert_eq!(steps(&own), [HALF, POINTER, Access(0x5008), Other]);
        // The same with the other pointer: nobody knows where that library will be.
        let of_others = [0x9000_000a, 0xf940_854a, 0xf940_054b, RET];
        assert_eq!(steps(&of_others), [HALF, POINTER, Other, Other]);
        // ldr x8, 0x4100, which takes one instruction, and a `nop` instead of the other.
        let near = [NOP, 0x5800_07e8, 0xf940_0509, RET];
        assert_eq!(steps(&near), [HALF, POINTER, Access(0x5008), Other]);
    }

    #[test]
    fn a_register_knows_whether_its_address_was_used() {
        // adrp x8, PAGE; add x8, x8, #0x10; ldr x1, [x8, #0x20]; ret
        let code: Vec<_> = [PAGE_IN_8, 0x9100_4108, LOAD_FROM_8, RET].iter().flat_map(|it| it.to_le_bytes()).collect();
        let numbers = Numbers::default();
        let flow = Flow::new(&code, START, &|_| None, &numbers);
        let values: Vec<_> = flow.instructions().map(|it| it.registers.get(8)).collect();
        let address = |is_used| Value::Address { address: 0x4010, is_used };
        assert_eq!(values, [Value::Own, Value::Page { address: START, by: 0 }, address(false), address(true)]);
    }
    /// `str x8, [sp, #0x10]`, and `ldr x8` from there.
    const SAVE_8: u32 = 0xf900_0be8;
    const RESTORE_8: u32 = 0xf940_0be8;

    #[test]
    fn half_of_an_address_can_wait_in_the_stack() {
        let clear = 0xd280_0008; // mov x8, #0
        let code = [PAGE_IN_8, SAVE_8, clear, RESTORE_8, LOAD_FROM_8, RET];
        assert_eq!(steps(&code), [HALF, Copy, Other, Copy, Access(0x4020), Other]);
        // Until something else goes to the same place.
        let code = [PAGE_IN_8, SAVE_8, clear, SAVE_8, RESTORE_8, LOAD_FROM_8, RET];
        assert_eq!(steps(&code), [HALF, Copy, Other, Other, Other, Other, Other]);
    }

    #[test]
    fn half_of_an_address_can_go_to_another_register() {
        // `mov x19, x8`, and then `ldr x9, [x19, #0x20]` once the first one is lost.
        let code = [PAGE_IN_8, 0xaa08_03f3, CALL, 0xf940_1269, RET];
        assert_eq!(steps(&code), [HALF, Copy, Jump(0x4008), Access(0x4020), Other]);
    }

    #[test]
    fn half_of_an_address_that_never_ends_is_noticed() {
        let unfinished = |code: &[u32]| {
            let code: Vec<_> = code.iter().flat_map(|it| it.to_le_bytes()).collect();
            Flow::new(&code, START, &|_| None, &Numbers::default()).unfinished()
        };
        assert_eq!(unfinished(&[PAGE_IN_8, LOAD_FROM_8, RET]), None);
        assert_eq!(unfinished(&[PAGE_IN_8, SAVE_8, RESTORE_8, LOAD_FROM_8, RET]), None);
        assert_eq!(unfinished(&[NOP, PAGE_IN_8, RET]), Some(0x4004));
        // `mov x9, x8`, and then who knows.
        assert_eq!(unfinished(&[PAGE_IN_8, 0xaa08_03e9, RET]), Some(0x4000));
    }
    #[test]
    fn two_halves_that_meet_are_one() {
        let unfinished = |second: u32| {
            // A loop: `cbz w0` goes out of it, after the second half `b` goes back to the load.
            let code = [PAGE_IN_8, LOAD_FROM_8, 0x3400_0060, second, 0x17ff_fffd, RET];
            let code: Vec<_> = code.iter().flat_map(|it| it.to_le_bytes()).collect();
            Flow::new(&code, START, &|_| None, &Numbers::default()).unfinished()
        };
        assert_eq!(unfinished(PAGE_IN_8), None);
        // The next page: what is loaded the second time is something else.
        assert_eq!(unfinished(0xb000_0008), Some(0x400c));
    }

    #[test]
    fn nothing_runs_after_a_trap() {
        // `brk #1`. What comes next is for somebody that we do not know.
        assert_eq!(steps(&[PAGE_IN_8, 0xd420_0020, LOAD_FROM_8, RET]), [HALF, Other, Other, Other]);
    }

    #[test]
    fn a_jump_to_whatever_comes_after_the_function_leaves_it() {
        assert_eq!(steps(&[SKIP_3, PAGE_IN_8, LOAD_FROM_8])[1..], [HALF, Access(0x4020)]);
    }
}
