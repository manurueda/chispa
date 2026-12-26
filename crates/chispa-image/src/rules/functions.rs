//! The list of functions, which debuggers and crash reports use when there are no symbols.

use object::macho;

use crate::Rule;
use crate::functions::Functions;
use crate::image::{Image, Section};
use crate::jumps::Jump;
use crate::report::Report;
use crate::symbols::{Symbol, Symbols};

/// The list ends, and each of its functions starts in code.
///
/// Source:
/// [`FunctionStarts::valid`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/FunctionStarts.cpp#L41).
pub const LIST: Rule = "functions/list";

/// Every function with a name is in the list.
///
/// Source: LLVM's linker, which [adds each of
/// them](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/SyntheticSections.cpp#L1408).
pub const COMPLETE: Rule = "functions/complete";

/// Sections of code that only a linker writes.
const WRITTEN: [&str; 2] = ["__objc_stubs", "__stub_helper"];

/// Whether a section has functions, and not only the short jumps of the linker.
pub(super) fn has_functions(section: &Section) -> bool {
    section.is_code() && section.kind() == macho::S_REGULAR && !WRITTEN.contains(&section.name.as_ref())
}

pub(super) fn check(image: &Image, symbols: &Symbols, report: &mut Report) -> Option<Functions> {
    let functions = Functions::read(image).map_err(|problem| report.extend(problem)).ok()?;
    for symbol in symbols.all.iter().filter(|it| is_function(image, it)) {
        if !functions.starts_at(symbol.value) {
            let (name, address) = (symbol.display(), symbol.value);
            report.broken(COMPLETE, format_args!("{name}, at {address:#x}, is not in the list of functions"));
        }
    }
    Some(functions)
}

/// Whether a symbol is for a function of the program, and not for something that the linker wrote.
fn is_function(image: &Image, symbol: &Symbol) -> bool {
    let is_defined = !symbol.flags.is_stab() && symbol.flags.typ() == macho::N_SECT;
    let is_far_jump = || matches!(Jump::read(image, symbol.value), Some(Jump::Far(_)));
    is_defined && image.section_at(symbol.value).is_some_and(has_functions) && !is_far_jump()
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::samples::{MACOS_11, MACOS_12, Sample, breaks};

    /// The list: its first byte, and the one after the last function.
    fn list(sample: &Sample) -> (usize, usize) {
        let start = sample.get(sample.command(macho::LC_FUNCTION_STARTS) + 8) as usize;
        let length = sample.0[start..].iter().position(|it| *it == 0).unwrap();
        (start, start + length)
    }

    #[test]
    fn a_list_without_end_is_noticed() {
        breaks(MACOS_12, LIST, |it| {
            let (start, _) = list(it);
            let size = it.get(it.command(macho::LC_FUNCTION_STARTS) + 12) as usize;
            it.0[start + size - 1] = 4;
        });
    }

    #[test]
    fn a_function_outside_the_code_is_noticed() {
        for sample in [MACOS_11, MACOS_12] {
            breaks(sample, LIST, |it| {
                let (_, end) = list(it);
                it.0[end..end + 2].copy_from_slice(&[0xfc, 0x7f]);
            });
            breaks(sample, LIST, |it| {
                let (_, end) = list(it);
                it.0[end - 1] += 2;
            });
        }
    }

    #[test]
    fn a_function_missing_from_the_list_is_noticed() {
        for sample in [MACOS_11, MACOS_12] {
            // One step as long as the last two together, in the same two bytes.
            breaks(sample, COMPLETE, |it| {
                let (_, end) = list(it);
                let both = it.0[end - 2] + it.0[end - 1];
                it.0[end - 2..end].copy_from_slice(&[both | 0x80, both >> 7]);
            });
        }
    }

    #[test]
    fn a_jump_of_the_linker_can_be_missing_from_the_list() {
        // `_far_add` is the second one: as before, but with one byte less.
        let mut sample = Sample::new(MACOS_12);
        let (start, end) = list(&sample);
        assert_eq!(sample.0[start + 2..start + 4], [0x18, 0x0c]);
        sample.0[start + 2] = 0x24;
        sample.0.copy_within(start + 4..end + 1, start + 3);
        assert!(!sample.broken().contains(&COMPLETE), "{:?}", crate::samples::check(&sample.0));
    }

    #[test]
    fn without_a_list_it_says_so() {
        let mut sample = Sample::new(MACOS_12);
        let command = sample.command(macho::LC_FUNCTION_STARTS);
        sample.set(command, macho::LC_LINKER_OPTIMIZATION_HINT.0);
        assert!(sample.not_checked().contains(&LIST), "{:?}", crate::samples::check(&sample.0));
    }
}
