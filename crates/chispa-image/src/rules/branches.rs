//! Calls and jumps, and the short jumps that a linker writes when one cannot reach.

use object::macho;

use super::fixups::slot_problem;
use super::functions::has_functions;
use crate::Rule;
use crate::arm64::{Operation, decode, words};
use crate::fixups::Fixups;
use crate::functions::Functions;
use crate::image::{ENDIAN, Image};
use crate::jumps::{Jump, is_stub};
use crate::numbers::Numbers;
use crate::report::Report;
use crate::symbols::Symbols;
use crate::unwind::Unwind;

/// A call, or a jump out of a function, lands at the start of another one, or at a jump that the linker wrote.
/// One that has to go beyond 128 MB does not fit in its instruction, and lands anywhere.
///
/// Source: LLVM's linker, which [writes jumps](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/ConcatOutputSection.cpp#L112)
/// for [what is farther](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/Arch/ARM64.cpp#L334).
pub const TARGET: Rule = "branches/target";

/// A jump to something of another library goes through the pointer for that same symbol.
///
/// Source: Apple's [`mach-o/loader.h`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/EXTERNAL_HEADERS/mach-o/loader.h#L482)
/// for the symbol, and LLVM's linker for [the code](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/Arch/ARM64.cpp#L91).
pub const STUB: Rule = "branches/stub";

/// A jump to something too far away ends up where a branch could.
///
/// Source: LLVM's linker, for [its code](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/Arch/ARM64.cpp#L268).
pub const FAR: Rule = "branches/far";

pub(super) fn check(
    image: &Image,
    symbols: &Symbols,
    functions: &Functions,
    fixups: &Fixups,
    unwind: Option<&Unwind>,
    report: &mut Report,
) {
    let numbers = Numbers::read(image);
    let is_known = |it: u64| functions.starts_at(it) || is_stub(image, it) || is_message(image, it);
    let far = |address: u64, report: &mut Report| match Jump::read(image, address) {
        Some(Jump::Far(to)) if is_known(to) => true,
        Some(Jump::Far(to)) => {
            report.broken(FAR, format_args!("the jump at {address:#x} goes to {to:#x}, where no function starts"));
            true
        }
        _ => false,
    };
    for function in functions.iter().filter(|it| image.section_at(it.start).is_some_and(has_functions)) {
        far(function.start, report);
        let is_usual = unwind.and_then(|it| it.at(function.start)).is_some_and(|it| it.encoding.is_usual());
        let code = image.content(function.start, function.end - function.start).unwrap_or_default();
        for (place, word) in words(code).enumerate() {
            let address = function.start + place as u64 * 4;
            let (Operation::Jump { to } | Operation::Call { to }) = decode(word, address) else { continue };
            if function.contains(&to) || is_known(to) || numbers.has(address) || far(to, report) {
                continue;
            }
            let message = format!("the branch at {address:#x} goes to {to:#x}, where no function starts");
            if is_usual {
                report.broken(TARGET, message);
            } else {
                // Its author may jump there on purpose, or it is a number.
                report.not_checked(TARGET, format_args!("{message}, but that code was written by hand"));
            }
        }
    }
    stubs(image, symbols, fixups, report);
}

fn stubs(image: &Image, symbols: &Symbols, fixups: &Fixups, report: &mut Report) {
    for section in image.sections.iter().filter(|it| it.kind() == macho::S_SYMBOL_STUBS) {
        let entries = symbols.indirect.get(section.first_indirect as usize..).unwrap_or_default();
        for (place, entry) in entries.iter().enumerate().take(section.indirect_count() as usize) {
            let address = section.address.start + place as u64 * u64::from(section.stub_size);
            let Some(Jump::Through(slot)) = Jump::read(image, address) else {
                report.not_checked(
                    STUB,
                    format_args!("we do not understand the jump at {address:#x}, in {}", section.name),
                );
                continue;
            };
            if let Some(problem) = slot_problem(symbols, entry.get(ENDIAN), fixups.at(slot)) {
                let message =
                    format_args!("the jump at {address:#x} goes through the pointer at {slot:#x}, which {problem}");
                report.broken(STUB, message);
            }
        }
    }
}

/// Whether an address has a jump to send one message of Objective-C. They start with the name of the message.
fn is_message(image: &Image, address: u64) -> bool {
    let is_there = image.section_at(address).is_some_and(|it| it.name == "__objc_stubs");
    let word = image.content(address, 4).filter(|_| is_there).and_then(|it| it.try_into().ok());
    word.is_some_and(|it| matches!(decode(u32::from_le_bytes(it), address), Operation::Page { register: 1, .. }))
}

#[cfg(test)]
mod tests {
    use object::macho::{LC_DATA_IN_CODE, LC_FUNCTION_STARTS};

    use super::*;
    use crate::samples::{MACOS_11, MACOS_12, Sample, breaks};

    /// Changes an instruction of a function: which one, and how.
    fn change(sample: &mut Sample, function: &str, instruction: usize, damage: impl Fn(u32) -> u32) {
        // The first segment starts with the file, so the low part of an address is a place in it.
        let place = sample.get(sample.symbol(function) + 8) as usize + instruction * 4;
        sample.set(place, damage(sample.get(place)));
    }

    #[test]
    fn a_call_to_the_middle_of_a_function_is_noticed() {
        for program in [MACOS_11, MACOS_12] {
            // `main` calls `guarded`.
            breaks(program, TARGET, |it| change(it, "_main", 4, |it| it + 1));
            // `hello` calls `printf`, of another library.
            breaks(program, TARGET, |it| change(it, "_hello", 14, |it| it + 1));
            // To the end of the world, or as if it had no more bits.
            breaks(program, TARGET, |it| change(it, "_main", 4, |it| it ^ 0x0200_0000));
        }
    }

    #[test]
    fn a_jump_has_to_land_well_too() {
        // The last thing that `guarded` does is a call. As a jump, it is right too.
        let jump = |distance: u32| {
            let mut sample = Sample::new(MACOS_12);
            change(&mut sample, "_guarded", 25, |it| (it & !(1 << 31)) + distance);
            sample.broken()
        };
        assert_eq!(jump(0), [""; 0]);
        assert_eq!(jump(1), [TARGET]);
    }

    #[test]
    fn numbers_in_the_middle_of_code_are_not_instructions() {
        // Without the list that says where they are, nobody can tell, because that function was written by hand.
        let mut sample = Sample::new(MACOS_12);
        let command = sample.command(LC_DATA_IN_CODE);
        sample.set(command + 12, 0);
        assert_eq!((sample.broken(), sample.not_checked()), (vec![], vec![TARGET]));
    }

    #[test]
    fn a_jump_to_another_library_has_to_use_its_own_pointer() {
        for program in [MACOS_11, MACOS_12] {
            breaks(program, STUB, |it| {
                let second = it.section_content("__TEXT", "__stubs") + 12;
                it.set(second + 4, it.get(second + 4) + (1 << 10));
            });
        }
    }

    #[test]
    fn a_jump_that_we_do_not_understand_is_not_checked() {
        // `braa x16, x17` instead of `br x16`.
        let mut sample = Sample::new(MACOS_12);
        let first = sample.section_content("__TEXT", "__stubs");
        sample.set(first + 8, 0xd71f_0a11);
        assert_eq!((sample.broken(), sample.not_checked()), (vec![], vec![STUB]));
    }

    #[test]
    fn a_jump_to_something_far_away_has_to_get_there() {
        for program in [MACOS_11, MACOS_12] {
            breaks(program, FAR, |it| change(it, "_far_add", 1, |it| it + (4 << 10)));
        }
    }

    #[test]
    fn a_function_without_a_frame_has_to_jump_well_too() {
        // `add` ends in a jump to the second instruction of the next function.
        breaks(MACOS_12, TARGET, |it| change(it, "_add", 1, |_| 0x1400_0002));
    }

    #[test]
    fn a_wrong_jump_that_is_not_in_the_list_of_functions_is_noticed_once() {
        // LLVM's linker does not list them. Each byte of the list says how far the next function is, after two for
        // the first one. `far_add` is the second.
        let mut sample = Sample::new(MACOS_12);
        change(&mut sample, "_far_add", 1, |it| it + (4 << 10));
        let list = sample.get(sample.command(LC_FUNCTION_STARTS) + 8) as usize;
        let distances = sample.0[list + 2..list + 11].to_vec();
        sample.0[list + 2] = distances[0] + distances[1];
        sample.0[list + 3..list + 10].copy_from_slice(&distances[2..]);
        sample.0[list + 10] = 0;
        assert_eq!(
            sample.broken(),
            [crate::rules::unwind::FUNCTION, FAR],
            "it still has an entry of its own to unwind"
        );
    }
}
