//! The debug map, without which a debugger shows no lines and no variables.

use std::collections::HashSet;

use crate::Rule;
use crate::debug_map::{self, Object};
use crate::functions::Functions;
use crate::objects::Objects;
use crate::report::Report;
use crate::symbols::Symbols;

/// Each object file comes right after its source file, then what it has, and then an end.
///
/// Source: LLVM's debugger, which [looks for one next to the
/// other](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lldb/source/Plugins/SymbolFile/DWARF/SymbolFileDWARFDebugMap.cpp#L346).
pub const ORDER: Rule = "debug-map/order";

/// Each function and variable of the map is where the table of symbols says, and does not reach the next one.
///
/// Source: LLVM's debugger, which [takes addresses and sizes from
/// here](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lldb/source/Plugins/SymbolFile/DWARF/SymbolFileDWARFDebugMap.cpp#L332).
pub const SYMBOLS: Rule = "debug-map/symbols";

/// Each object file is where the map says, and was written at the same time. If not, debuggers ignore it. Not
/// checked if it is not there: it may be on another computer.
///
/// Source: LLVM's debugger, for
/// [files](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lldb/source/Plugins/SymbolFile/DWARF/SymbolFileDWARFDebugMap.cpp#L417)
/// and for [members of an
/// archive](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lldb/source/Plugins/ObjectContainer/BSD-Archive/ObjectContainerBSDArchive.cpp#L152).
pub const OBJECTS: Rule = "debug-map/objects";

pub(super) fn check(symbols: &Symbols, functions: Option<&Functions>, objects: &mut dyn Objects, report: &mut Report) {
    let map = match debug_map::read(symbols) {
        Ok(map) => map,
        Err(problem) => return report.extend(problem),
    };
    let own = symbols.all.iter().filter(|it| !it.flags.is_stab() && !it.is_from_others());
    let places: HashSet<_> = own.map(|it| (it.name, it.value)).collect();
    let names: HashSet<_> = places.iter().map(|it| it.0).collect();
    for Object { path, time, functions: own, variables } in &map {
        for (name, address) in own {
            let name = String::from_utf8_lossy(name);
            let end = functions.and_then(|it| it.at(address.start)).map_or(u64::MAX, |it| it.end);
            if !places.contains(&(name.as_bytes(), address.start)) {
                moved(&name, address.start, report);
            } else if address.end > end {
                let message =
                    format_args!("the debug map says that {name} ends at {:#x}, and it does at {end:#x}", address.end);
                report.broken(SYMBOLS, message);
            }
        }
        for (name, address) in variables {
            // Apple's linker does not write where the ones for others are.
            let is_there = address.map_or_else(|| names.contains(name), |it| places.contains(&(*name, it)));
            if !is_there {
                moved(&String::from_utf8_lossy(name), address.unwrap_or_default(), report);
            }
        }
        let (path, times) = (String::from_utf8_lossy(path), objects.times(path));
        if times.is_empty() {
            report.not_checked(OBJECTS, format_args!("the object file \"{path}\" is not there"));
        } else if *time != 0 && !times.contains(time) {
            let message =
                format_args!("{path} was written at {}, and the map says {time}: debuggers will ignore it", times[0]);
            report.broken(OBJECTS, message);
        }
    }
}

fn moved(name: &str, address: u64, report: &mut Report) {
    report.broken(SYMBOLS, format_args!("the debug map has {name} at {address:#x}, and the table of symbols does not"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{MACOS_11, MACOS_12, Sample, breaks};
    use crate::{Verdict, check};

    /// The size of an entry in the table of symbols, and where it has its kind and its value.
    const ENTRY: usize = 16;
    const KIND: usize = 4;
    const VALUE: usize = 8;

    /// Where the notes of the debug map are: after the first symbols of its own.
    fn notes(sample: &Sample) -> usize {
        let start = sample.symbol("_hidden");
        start + (0..).find(|it| sample.0[start + it * ENTRY + KIND] == SOURCE).unwrap() * ENTRY
    }

    /// Where the first note of a kind with a name is.
    fn note(sample: &Sample, kind: u8, name: &str) -> usize {
        let start = notes(sample);
        let is_it = |place: usize| {
            let at = start + place * ENTRY;
            sample.0[at + KIND] == kind && sample.name(at) == name.as_bytes()
        };
        start + (0..60).find(|it| is_it(*it)).expect("no such note") * ENTRY
    }

    const FUNCTION: u8 = 0x24;
    const STATIC: u8 = 0x26;
    const GLOBAL: u8 = 0x20;
    const SOURCE: u8 = 0x64;
    const START: u8 = 0x2e;

    struct Disk(&'static [u64]);

    impl Objects for Disk {
        fn times(&mut self, path: &[u8]) -> Vec<u64> {
            assert_eq!(path, b"everything.o");
            self.0.to_vec()
        }
    }

    #[test]
    fn an_object_file_that_changed_is_noticed() {
        let report = check(MACOS_11, &mut Disk(&[1_800_000_000]));
        assert_eq!(report.broken.iter().map(|it| it.rule).collect::<Vec<_>>(), [OBJECTS]);
        let message = "everything.o was written at 1800000000, and the map says 1798062341: debuggers will ignore it";
        assert_eq!(report.broken[0].message, message);
        // An archive can have another one with the same name.
        assert_eq!(check(MACOS_11, &mut Disk(&[1_800_000_000, 1_798_062_341])).verdict(), Verdict::Valid);
        // The other program does not say when.
        assert_eq!(check(MACOS_12, &mut Disk(&[1_800_000_000])).verdict(), Verdict::Valid);
    }

    #[test]
    fn an_object_file_that_is_not_there_is_not_checked() {
        for program in [MACOS_11, MACOS_12] {
            let report = check(program, &mut Disk(&[]));
            assert_eq!((report.verdict(), report.not_checked[0].rule), (Verdict::NotChecked, OBJECTS));
        }
    }

    #[test]
    fn a_function_that_moved_is_noticed() {
        for program in [MACOS_11, MACOS_12] {
            for (kind, name) in [(FUNCTION, "_add"), (STATIC, "_names")] {
                breaks(program, SYMBOLS, |it| {
                    let value = note(it, kind, name) + VALUE;
                    it.set(value, it.get(value) + 8);
                });
            }
            // As long as the two functions together.
            breaks(program, SYMBOLS, |it| {
                let size = note(it, FUNCTION, "_hidden") + ENTRY + VALUE;
                it.set(size, 0x18);
            });
            // Its name now is that of the object file.
            breaks(program, SYMBOLS, |it| {
                let (variable, object) = (note(it, GLOBAL, "_zeroed"), notes(it) + 3 * ENTRY);
                it.set(variable, it.get(object));
            });
        }
    }

    #[test]
    fn notes_out_of_order_are_noticed() {
        for program in [MACOS_11, MACOS_12] {
            // Something between the source file and its object file, an object file that does not end, and a
            // function without size.
            breaks(program, ORDER, |it| {
                let source = note(it, SOURCE, "everything.c");
                it.0[source + KIND] = START;
            });
            breaks(program, ORDER, |it| {
                let end = notes(it) + 50 * ENTRY;
                assert_eq!(it.0[end + KIND], SOURCE);
                it.0[end + KIND] = START;
            });
            breaks(program, ORDER, |it| {
                let size = note(it, FUNCTION, "_add") + ENTRY;
                it.0[size + KIND] = START;
            });
        }
    }

    #[test]
    fn a_note_that_we_do_not_know_is_not_ignored() {
        let mut sample = Sample::new(MACOS_12);
        let start = notes(&sample) + 4 * ENTRY;
        sample.0[start + KIND] = 0x32;
        assert_eq!((sample.broken(), sample.not_checked()), (vec![], vec![ORDER]));
    }
}
