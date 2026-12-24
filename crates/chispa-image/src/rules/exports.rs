//! The tree of names that other libraries can use.

use std::collections::HashMap;

use object::macho;

use super::header::needs;
use crate::Rule;
use crate::exports::{self, Export, Place};
use crate::image::Image;
use crate::report::Report;
use crate::symbols::{Symbol, Symbols};

/// The tree of names can be read whole: no branch ends outside, or comes back.
///
/// Source: [`ExportsTrie::valid`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/ExportsTrie.cpp#L251).
pub const TABLE: Rule = "exports/table";

/// Each name is for something inside the program, or inside a library that it loads. If each thread has its own, the
/// name says so.
///
/// Source: [`ExportsTrie::valid`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/ExportsTrie.cpp#L275)
/// for the place, and [what each name is for](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/ExportsTrie.cpp#L302).
pub const PLACE: Rule = "exports/place";

/// A name that is also in the table of symbols is for the same thing in both.
///
/// Source: LLVM's linker, which writes both [from the same list](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/SyntheticSections.cpp#L1321).
/// The loader reads one, and debuggers the other.
pub const SYMBOLS: Rule = "exports/symbols";

pub(super) fn check(image: &Image, symbols: &Symbols, report: &mut Report) {
    let exports = match exports::read(image) {
        Ok(exports) => exports,
        Err(problem) => return report.extend(problem),
    };
    let libraries = image.libraries().len() as u64;
    let is_for_others = |it: &&Symbol| !it.flags.is_stab() && it.flags.is_ext() && !it.is_from_others();
    let known: HashMap<_, _> = symbols.all.iter().filter(is_for_others).map(|it| (it.name, it.value)).collect();
    if exports.iter().any(|it| it.is_replaceable) {
        needs(image, macho::MH_WEAK_DEFINES, "other libraries can replace something of it", report);
    }
    for Export { name, place, is_of_thread, .. } in &exports {
        let known = known.get(&name[..]).copied();
        let name = String::from_utf8_lossy(name);
        let is_there =
            |address| image.section_at(address).is_some_and(|it| it.kind() == macho::S_THREAD_LOCAL_VARIABLES);
        match *place {
            Place::Library(library) if library > libraries => {
                report.broken(PLACE, format_args!("{name} comes from library {library}, and it loads {libraries}"));
            }
            Place::Address(address) if !image.has(address) => {
                report.broken(PLACE, format_args!("{name} is at {address:#x}, outside of the program"));
            }
            Place::Address(address) if is_there(address) != *is_of_thread => {
                let (is, says) = if *is_of_thread {
                    ("one thing", "one for each thread")
                } else {
                    ("one for each thread", "one thing")
                };
                report.broken(PLACE, format_args!("{name} is {is}, and says that it is {says}"));
            }
            Place::Address(address) | Place::Number(address) if known.is_some_and(|it| it != address) => {
                let known = known.unwrap_or_default();
                let message = format_args!("{name} is at {address:#x} for the loader, and at {known:#x} for debuggers");
                report.broken(SYMBOLS, message);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{MACOS_11, MACOS_12, Sample, breaks};

    /// Where the tree has the address of a symbol, and how many bytes it takes there.
    fn address(sample: &Sample, name: &str) -> (usize, usize) {
        address_with(sample, name, 0)
    }

    /// The same, for one with some flags.
    fn address_with(sample: &Sample, name: &str, flags: u8) -> (usize, usize) {
        let mut rest = sample.get(sample.symbol(name) + 8);
        let mut number = Vec::new();
        while rest > 0x7f {
            number.push(rest as u8 | 0x80);
            rest >>= 7;
        }
        number.push(rest as u8);
        // The size of what follows, the flags, the address, and no children.
        let node = [&[number.len() as u8 + 1, flags], &number[..], &[0]].concat();
        let start = sample.0.windows(node.len()).rposition(|it| it == node).expect("no such export");
        (start + 2, number.len())
    }

    #[test]
    fn a_damaged_tree_is_noticed() {
        for sample in [MACOS_11, MACOS_12] {
            // The size of what `_main` has, larger than what is left.
            breaks(sample, TABLE, |it| {
                let (main, _) = address(it, "_main");
                it.0[main - 2] = 0x7f;
            });
            // A flag that does not exist.
            breaks(sample, TABLE, |it| {
                let (main, _) = address(it, "_main");
                it.0[main - 1] = 0x40;
            });
            // More children than there are.
            breaks(sample, TABLE, |it| {
                let (main, size) = address(it, "_main");
                it.0[main + size] = 200;
            });
        }
    }

    #[test]
    fn an_address_outside_is_noticed() {
        for sample in [MACOS_11, MACOS_12] {
            breaks(sample, PLACE, |it| {
                let (counter, size) = address(it, "_counter");
                assert_eq!(size, 3);
                it.0[counter..counter + 3].copy_from_slice(&[0xff, 0xff, 0x7f]);
            });
        }
    }

    #[test]
    fn a_name_for_two_things_is_noticed() {
        for sample in [MACOS_11, MACOS_12] {
            breaks(sample, SYMBOLS, |it| {
                let (main, _) = address(it, "_main");
                it.0[main] ^= 4;
            });
        }
    }

    #[test]
    fn a_name_that_says_it_is_something_else_is_noticed() {
        // The variable of each thread is now like any other, and a function is one for each thread.
        for sample in [MACOS_11, MACOS_12] {
            for (name, flags) in [("_per_thread", 1), ("_add", 0)] {
                breaks(sample, PLACE, |it| {
                    let (start, _) = address_with(it, name, flags);
                    it.0[start - 1] ^= 1;
                });
            }
        }
    }

    #[test]
    fn a_name_that_debuggers_do_not_have_is_fine() {
        for sample in [MACOS_11, MACOS_12] {
            let mut sample = Sample::new(sample);
            let header = sample.symbol("__mh_execute_header");
            sample.set(header, 0);
            assert_eq!(sample.broken(), [""; 0]);
        }
    }

    #[test]
    fn a_name_of_a_library_that_is_not_loaded_is_noticed() {
        // The same name in library 9, and there is one.
        for sample in [MACOS_11, MACOS_12] {
            breaks(sample, PLACE, |it| {
                let (counter, size) = address(it, "_counter");
                assert_eq!(size, 3);
                // Its size, a flag that says so, the library, no other name for it there, and nothing after it.
                it.0[counter - 2..counter + 3].copy_from_slice(&[3, 8, 9, 0, 0]);
            });
        }
    }
}
