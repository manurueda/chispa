//! What runs first.

use object::macho;

use crate::Rule;
use crate::fixups::Fixups;
use crate::functions::Functions;
use crate::image::{Image, Section};
use crate::jumps::is_stub;
use crate::report::Report;
use crate::start::{Initializer, initializers, main};

/// The program starts at one of its functions, or at a jump to one of another library.
///
/// Source:
/// [`MachOAnalyzer::validMain`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/common/MachOAnalyzer.cpp#L613).
pub const MAIN: Rule = "start/main";

/// What runs before that, or at the very end, is a function of the program too. Constructors of C++, for example. If
/// the program says it with distances, they are where nobody can write.
///
/// Source:
/// [`Image::validInitializers`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/Image.cpp#L524).
pub const INITIALIZERS: Rule = "start/initializers";

/// The loader can give each thread its own variables: what describes each one is whole, and says a place for its first
/// value that is not after those of all of them.
///
/// Source:
/// [`ThreadLocalVariables::initializeThunksFromDisk`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/libdyld/ThreadLocalVariables.cpp#L138),
/// which stops the program if not.
pub const THREADS: Rule = "start/threads";

/// The size of what describes one of those variables: who finds it, a key, and the place of its first value.
const THREAD_VARIABLE: usize = 24;

pub(super) fn check(image: &Image, functions: &Functions, fixups: &Fixups, report: &mut Report) {
    if let Some(main) = main(image).filter(|it| !functions.starts_at(*it) && !is_stub(image, *it)) {
        report.broken(MAIN, format_args!("the program starts at {main:#x}, and no function does"));
    }
    for section in image.sections.iter().filter(|it| it.kind() == macho::S_INIT_FUNC_OFFSETS) {
        let (name, segment) = (&section.name, &image.segments[section.segment]);
        if segment.protection.contains(macho::VM_PROT_WRITE) {
            let segment = &segment.name;
            report.broken(INITIALIZERS, format_args!("{name} is in {segment}, where the loader does not believe it"));
        }
    }
    for Initializer { section, address, function } in initializers(image, fixups) {
        if !function.is_some_and(|it| functions.starts_at(it)) {
            let name = &section.name;
            report.broken(INITIALIZERS, format_args!("what {name} has at {address:#x} is not for a function"));
        }
    }
    threads(image, report);
}

fn threads(image: &Image, report: &mut Report) {
    let of_kind =
        |kinds: &'static [macho::SectionType]| image.sections.iter().filter(move |it| kinds.contains(&it.kind()));
    // The loader takes all that is between the first and the last, in the order of the header.
    let mut values = of_kind(&[macho::S_THREAD_LOCAL_REGULAR, macho::S_THREAD_LOCAL_ZEROFILL]).map(|it| &it.address);
    let start = values.clone().next().map_or(0, |it| it.start);
    let size = values.next_back().map_or(0, |it| it.end.saturating_sub(start));
    for Section { name, address, .. } in of_kind(&[macho::S_THREAD_LOCAL_VARIABLES]) {
        let (variables, rest) = image.content_of(address).unwrap_or_default().as_chunks::<THREAD_VARIABLE>();
        if !rest.is_empty() {
            report.broken(THREADS, format_args!("{name} ends in the middle of what describes a variable"));
        }
        for variable in variables {
            let [_, _, value] = variable.as_chunks().0 else { continue };
            let value = u64::from_le_bytes(*value);
            if value > size {
                let message = format_args!("{name} has a first value at {value:#x}, and there are {size:#x} bytes");
                report.broken(THREADS, message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::samples::{MACOS_11, MACOS_12, Sample, breaks, check};

    /// Where the size of a section and its kind are, inside of its header.
    const SIZE: usize = 40;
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
    fn what_no_thread_can_get_is_noticed() {
        let variables = |it: &Sample| it.section_content("__DATA", "__thread_vars");
        for program in [MACOS_11, MACOS_12] {
            // The only first value has 4 bytes. One of size zero could be at the end.
            let mut sample = Sample::new(program);
            sample.set(variables(&sample) + 16, 4);
            assert_eq!(sample.broken(), [""; 0]);
            breaks(program, THREADS, |it| it.set(variables(it) + 16, 5));
            breaks(program, THREADS, |it| it.set(variables(it) + 20, 1));
            breaks(program, THREADS, |it| {
                let size = it.section("__DATA", "__thread_vars") + SIZE;
                it.set(size, it.get(size) - 1);
            });
        }
    }

    #[test]
    fn what_runs_first_can_be_written_as_distances() {
        let with_distances = |segment: &str, name: &str, count: usize, function: u32| {
            let mut sample = Sample::new(MACOS_12);
            let (header, content) = (sample.section(segment, name), sample.section_content(segment, name));
            sample.set(header + KIND, macho::S_INIT_FUNC_OFFSETS.0.into());
            sample.set(header + SIZE, count as u32 * 4);
            (0..count).for_each(|place| sample.set(content + place * 4, function));
            sample.broken()
        };
        assert_eq!(with_distances("__TEXT", "__cstring", 6, 0x81c), [""; 0]);
        assert_eq!(with_distances("__TEXT", "__cstring", 6, 0x81c + 4), [INITIALIZERS]);
        assert_eq!(with_distances("__DATA", "__data", 1, 0x81c), [INITIALIZERS], "anybody could change them there");
    }
}
