//! What runs first.

use crate::Rule;
use crate::fixups::Fixups;
use crate::functions::Functions;
use crate::image::Image;
use crate::jumps::is_stub;
use crate::report::Report;
use crate::start::{Initializer, initializers, main};

/// The program starts at one of its functions, or at a jump to one of another library.
///
/// Source: [`MachOAnalyzer::validMain`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/common/MachOAnalyzer.cpp#L613).
pub const MAIN: Rule = "start/main";

/// What runs before that, or at the very end, is a function of the program too. Constructors of C++, for example.
///
/// Source: [`Image::validInitializers`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/Image.cpp#L524).
pub const INITIALIZERS: Rule = "start/initializers";

pub(super) fn check(image: &Image, functions: &Functions, fixups: &Fixups, report: &mut Report) {
    if let Some(main) = main(image).filter(|it| !functions.starts_at(*it) && !is_stub(image, *it)) {
        report.broken(MAIN, format_args!("the program starts at {main:#x}, and no function does"));
    }
    for Initializer { section, address, function } in initializers(image, fixups) {
        if !function.is_some_and(|it| functions.starts_at(it)) {
            let name = &section.name;
            report.broken(INITIALIZERS, format_args!("what {name} has at {address:#x} is not for a function"));
        }
    }
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::samples::{MACOS_11, MACOS_12, Sample, breaks, check};

    /// Where the kind of a section is, inside of its header.
    const KIND: usize = 64;

    #[test]
    fn a_program_that_starts_inside_a_function_is_noticed() {
        for program in [MACOS_11, MACOS_12] {
            breaks(program, MAIN, |it| {
                let main = it.command(macho::LC_MAIN) + 8;
                it.set(main, it.get(main) + 4);
            });
        }
        // At the names, which nobody can run.
        breaks(MACOS_12, MAIN, |it| it.set(it.command(macho::LC_MAIN) + 8, 0x8a4));
    }

    #[test]
    fn a_program_can_start_in_another_library() {
        let mut sample = Sample::new(MACOS_12);
        sample.set(sample.command(macho::LC_MAIN) + 8, 0x874 + 12);
        assert_eq!(sample.broken(), [""; 0]);
        breaks(MACOS_12, MAIN, |it| it.set(it.command(macho::LC_MAIN) + 8, 0x874 + 4));
    }

    /// Turns the constants into functions that run first. The first one was for something of another library.
    fn with_pointers(functions: &[u32]) -> Sample {
        let mut sample = Sample::new(MACOS_12);
        let header = sample.section("__DATA_CONST", "__const");
        sample.set(header + KIND, macho::S_MOD_INIT_FUNC_POINTERS.0.into());
        let last = sample.section_content("__DATA_CONST", "__const") + 24;
        for (place, function) in functions.iter().enumerate() {
            let pointer = last - place * 8;
            sample.set(pointer, *function);
            // Of the high part, only how far the next pointer is.
            sample.set(pointer + 4, sample.get(pointer + 4) & 0x7ff8_0000);
        }
        sample
    }

    #[test]
    fn what_runs_first_has_to_be_a_function() {
        let (hidden, add, main) = (0x720, 0x730, 0x81c);
        let good = with_pointers(&[hidden, add, main, add]);
        assert_eq!(good.broken(), [""; 0], "{:?}", check(&good.0));
        for function in [add + 4, 0x8a4] {
            assert_eq!(with_pointers(&[hidden, function, main, add]).broken(), [INITIALIZERS]);
        }
        assert_eq!(with_pointers(&[hidden, add, main]).broken(), [INITIALIZERS]);
    }

    #[test]
    fn what_runs_first_can_be_written_as_distances() {
        let mut sample = Sample::new(MACOS_12);
        let (header, content) = (sample.section("__DATA", "__data"), sample.section_content("__DATA", "__data"));
        sample.set(header + KIND, macho::S_INIT_FUNC_OFFSETS.0.into());
        assert_eq!(sample.broken(), [INITIALIZERS]);
        sample.set(content, 0x81c);
        assert_eq!(sample.broken(), [""; 0]);
    }
}
