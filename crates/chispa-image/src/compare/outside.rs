//! What others see of two programs: where they start, what they offer and what they ask for.

use std::collections::BTreeSet;

use object::macho::{self, Dylib};
use object::read::macho::LoadCommandVariant;

use super::pairs::{Pairs, User};
use super::program::Program;
use super::{Comparison, Difference, IDENTIFIER, LIBRARIES, SYSTEM, TARGETS};
use crate::exports::Place;
use crate::fixups::Target;
use crate::image::{ENDIAN, Image};
use crate::rules::identifier;
use crate::start::{initializers, main};

pub(super) fn compare(pairs: &mut Pairs, notes: &mut Comparison) {
    let (one, other) = (pairs.first, pairs.second);
    let (first, second) = (libraries(&one.image), libraries(&other.image));
    let facts = |program: &Program, libraries: &[String]| -> BTreeSet<_> {
        offers(program).chain(libraries.iter().cloned()).collect()
    };
    let (all, other_all) = (facts(one, &first), facts(other, &second));
    notes.differ_in(LIBRARIES, &all, &other_all);
    notes.differ_in(SYSTEM, &asks(&one.image), &asks(&other.image));
    if all == other_all && first != second {
        notes.give_up(
            LIBRARIES,
            "they load the same libraries in another order, and what each one runs first may matter",
        );
    }
    for (name, one) in &one.exports {
        if let (Place::Address(one), Some(Place::Address(other))) =
            (&one.place, other.exports.get(name).map(|it| &it.place))
            && let Err(difference) = pairs.add(User::Name(name), Target::Own(*one), Target::Own(*other))
        {
            notes.differ(difference);
        }
    }
    if let Err(difference) = runs(pairs, notes) {
        notes.differ(difference);
    }
}

/// What it asks of the system.
fn asks(image: &Image) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for command in &image.commands {
        let (system, oldest, known) = match command.variant() {
            Ok(LoadCommandVariant::BuildVersion(it, _)) => (it.platform.get(ENDIAN), it.minos, it.sdk),
            Ok(LoadCommandVariant::VersionMin(it)) => (macho::PLATFORM_MACOS, it.version, it.sdk),
            Ok(LoadCommandVariant::EntryPoint(it)) if it.stacksize.get(ENDIAN) != 0 => {
                all.insert(format!("asks for a stack of {} bytes", it.stacksize.get(ENDIAN)));
                continue;
            }
            _ => continue,
        };
        let system = if system == macho::PLATFORM_MACOS { "macOS".into() } else { format!("system {}", system.0) };
        all.insert(format!("asks for {system} {} or later, and knows {}", oldest.get(ENDIAN), known.get(ENDIAN)));
    }
    let flags = image.header.flags.get(ENDIAN).0;
    let flags = (0..32).map(|it| 1 << it).filter(|it| flags & it != 0);
    all.extend(flags.map(|it| format!("has the flag {it:#x} in its header")));
    all
}

/// What it says of other files, in order.
fn libraries(image: &Image) -> Vec<String> {
    let mut all = Vec::new();
    for command in &image.commands {
        let (what, path) = match command.variant() {
            Ok(LoadCommandVariant::Dylib(it)) => {
                let what = match command.cmd() {
                    macho::LC_LOAD_WEAK_DYLIB => "loads if it is there",
                    macho::LC_REEXPORT_DYLIB => "loads and offers",
                    macho::LC_LOAD_UPWARD_DYLIB => "loads as part of",
                    macho::LC_LAZY_LOAD_DYLIB => "loads when it needs it",
                    _ => "loads",
                };
                (what, it.dylib.name)
            }
            Ok(LoadCommandVariant::IdDylib(it)) => ("is called", it.dylib.name),
            Ok(LoadCommandVariant::Rpath(it)) => ("looks for libraries in", it.path),
            _ => continue,
        };
        let Ok(path) = command.string(ENDIAN, path) else { continue };
        let path = String::from_utf8_lossy(path);
        all.push(format!("{what} {path}"));
        let versions = |it: &Dylib<_>| (it.compatibility_version.get(ENDIAN), it.current_version.get(ENDIAN));
        match command.variant() {
            Ok(LoadCommandVariant::Dylib(it)) => {
                let (oldest, known) = versions(&it.dylib);
                all.push(format!("needs {path} {oldest} or later, and knows {known}"));
            }
            Ok(LoadCommandVariant::IdDylib(it)) => {
                let (oldest, current) = versions(&it.dylib);
                all.push(format!("is version {current}, good for who needs {oldest}"));
            }
            _ => {}
        }
    }
    all
}

/// What it says of each name for others, but for where it is.
fn offers(program: &Program) -> impl Iterator<Item = String> {
    program.exports.iter().map(|(name, export)| {
        let name = String::from_utf8_lossy(name);
        let what = match export.place {
            Place::Address(_) => format!("offers {name} to others"),
            Place::Number(it) => format!("offers {name} to others as the number {it}"),
            Place::Library(place) => {
                let library = String::from_utf8_lossy(program.library_at(place).unwrap_or(b"another library"));
                format!("offers {name} of {library} to others")
            }
        };
        let what = if export.is_of_thread { what + ", one for each thread" } else { what };
        if export.is_replaceable { what + ", who can replace it" } else { what }
    })
}

/// Pairs what the system and the loader run.
fn runs(pairs: &mut Pairs, notes: &mut Comparison) -> Result<(), Difference> {
    let (one, other) = (pairs.first, pairs.second);
    let wrong = |message: String| Err(Difference { rule: TARGETS, message });
    match (main(&one.image), main(&other.image)) {
        (None, None) => {}
        (Some(one), Some(other)) => pairs.add(User::System, Target::Own(one), Target::Own(other))?,
        _ => return wrong("only one of the files is a program that can start".into()),
    }
    let (first, second) = (initializers(&one.image, &one.fixups), initializers(&other.image, &other.fixups));
    if first.len() != second.len() {
        return wrong(format!(
            "the loader runs {} functions of the first file, and {} of the second",
            first.len(),
            second.len()
        ));
    }
    for (one, other) in first.iter().zip(&second) {
        match (one.function, other.function) {
            (Some(one), Some(other)) => pairs.add(User::Loader, Target::Own(one), Target::Own(other))?,
            _ => notes.give_up(TARGETS, "the loader runs something of another library"),
        }
    }
    Ok(())
}

/// Two programs that turned out different need different identifiers.
pub(super) fn identifiers(pairs: &Pairs, notes: &mut Comparison) {
    let (one, other) = (identifier::read(&pairs.first.image), identifier::read(&pairs.second.image));
    if one.is_some() && one == other && !notes.different.is_empty() {
        let message = "they are not the same, and both have the same identifier".into();
        notes.differ(Difference { rule: IDENTIFIER, message });
    }
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::compare::tests::after;
    use crate::samples::{MACOS_11, MACOS_12, Sample};

    /// Changes some bytes for others of the same size, wherever they are for the first time after a place.
    fn replace(sample: &mut Sample, from: usize, old: &[u8], new: &[u8]) {
        let place = sample.0[from..].windows(old.len()).position(|it| it == old).expect("it is not there");
        sample.0[from + place..][..new.len()].copy_from_slice(new);
    }

    /// Where the tree of exported names is.
    fn exports(sample: &Sample) -> usize {
        sample.get(sample.command(macho::LC_DYLD_EXPORTS_TRIE) + 8) as usize
    }

    #[test]
    fn another_place_to_start_is_a_difference() {
        for program in [MACOS_11, MACOS_12] {
            let different = after(program, |it| {
                let start = it.command(macho::LC_MAIN) + 8;
                it.set(start, it.get(it.symbol("_add") + 8));
            });
            assert_eq!(
                different,
                [(TARGETS, "the program starts at _main in the first file, and _add in the second".into())]
            );
        }
    }

    #[test]
    fn another_library_is_a_difference() {
        let different = after(MACOS_12, |it| {
            let library = it.command(macho::LC_LOAD_DYLIB);
            replace(it, library, b"libSystem.B", b"libSystem.C");
        });
        let message = "the first file loads /usr/lib/libSystem.B.dylib, and the second does not";
        assert_eq!(different[0], (LIBRARIES, message.into()));
        assert!(
            different.contains(&(
                LIBRARIES,
                "the second file loads /usr/lib/libSystem.C.dylib, and the first does not".into()
            ))
        );
        // And what comes from there is not the same thing any more.
        let uses = "_hello+0x38 is for _printf of /usr/lib/libSystem.B.dylib in the first file, and _printf of /usr/lib/libSystem.C.dylib in the second";
        assert!(different.contains(&(TARGETS, uses.into())), "{different:?}");
    }

    #[test]
    fn a_name_that_is_not_offered_is_a_difference() {
        let different = after(MACOS_12, |it| {
            // `_far_add` is the only one that starts so.
            let tree = exports(it);
            replace(it, tree, b"far_add\0", b"far_adx\0");
        });
        let only = |which, name, other| format!("the {which} file offers {name} to others, and the {other} does not");
        assert_eq!(
            different,
            [(LIBRARIES, only("first", "_far_add", "second")), (LIBRARIES, only("second", "_far_adx", "first")),]
        );
    }

    #[test]
    fn a_name_that_others_cannot_replace_is_a_difference() {
        let different = after(MACOS_12, |it| {
            // The size of what follows, the flag, and the address.
            let place = it.get(it.symbol("_replaceable") + 8);
            let node = |flags| [3, flags, place as u8 | 0x80, (place >> 7) as u8];
            let tree = exports(it);
            replace(it, tree, &node(4), &node(0));
        });
        let first = "the first file offers _replaceable to others, who can replace it, and the second does not";
        let second = "the second file offers _replaceable to others, and the first does not";
        assert_eq!(different, [(LIBRARIES, first.into()), (LIBRARIES, second.into())]);
    }

    #[test]
    fn two_different_programs_with_the_same_identifier_are_noticed() {
        let mut sample = Sample::new(MACOS_12);
        let place = sample.get(sample.symbol("_add") + 8) as usize;
        sample.set(place, 0x4b00_0020);
        let different = crate::compare::compare(MACOS_12, &sample.0).different;
        let message = "they are not the same, and both have the same identifier";
        assert_eq!((different[1].rule, &*different[1].message), (IDENTIFIER, message));
    }

    fn only(which: &str, what: &str, not: &str) -> String {
        format!("the {which} file {what}, and the {not} does not")
    }

    #[test]
    fn asking_something_else_of_the_system_is_a_difference() {
        let different = after(MACOS_12, |it| it.set(it.command(macho::LC_MAIN) + 16, 0x10_0000));
        assert_eq!(different, [(SYSTEM, only("second", "asks for a stack of 1048576 bytes", "first"))]);
        let different = after(MACOS_12, |it| it.set(it.command(macho::LC_BUILD_VERSION) + 12, 0x000d_0102));
        let asks = |version: &str| format!("asks for macOS {version} or later, and knows 27.0.0");
        assert_eq!(
            different,
            [(SYSTEM, only("first", &asks("12.0.0"), "second")), (SYSTEM, only("second", &asks("13.1.2"), "first")),]
        );
        let different = after(MACOS_12, |it| it.set(24, it.get(24) ^ macho::MH_WEAK_DEFINES.0));
        assert_eq!(different, [(SYSTEM, only("first", "has the flag 0x8000 in its header", "second"))]);
    }

    #[test]
    fn another_version_of_a_library_is_a_difference() {
        let different = after(MACOS_12, |it| it.set(it.command(macho::LC_LOAD_DYLIB) + 20, 0x0002_0000));
        assert_eq!(different.len(), 2);
        assert_eq!(different[0].0, LIBRARIES);
        let (one, other) = (&different[0].1, &different[1].1);
        assert!(one.starts_with("the first file needs /usr/lib/libSystem.B.dylib 1.0.0 or later, and knows "), "{one}");
        assert!(
            other.starts_with("the second file needs /usr/lib/libSystem.B.dylib 2.0.0 or later, and knows "),
            "{other}"
        );
    }

    #[test]
    fn a_name_for_one_thing_or_for_one_of_each_thread_is_a_difference() {
        let different = after(MACOS_12, |it| {
            // What the tree says of `counter`, which is at 0x8000.
            let tree = exports(it);
            replace(it, tree, &[4, 0, 0x80, 0x80, 2], &[4, 1, 0x80, 0x80, 2]);
        });
        let offers = "offers _counter to others";
        let each = "offers _counter to others, one for each thread";
        assert_eq!(
            different,
            [(LIBRARIES, only("first", offers, "second")), (LIBRARIES, only("second", each, "first"))]
        );
    }

    #[test]
    fn a_name_that_others_find_somewhere_else_is_a_difference() {
        // `add`, which is at 0x730. For debuggers it is still there.
        let different = after(MACOS_12, |it| {
            let tree = exports(it);
            replace(it, tree, &[3, 0, 0xb0, 0x0e], &[3, 0, 0xb4, 0x0e]);
        });
        assert_eq!(different, [(TARGETS, "_add is _add in the first file, and _add+0x4 in the second".into())]);
    }

    #[test]
    fn something_of_another_library_that_runs_first_is_not_compared() {
        // The constants are now what runs first, and the first of them is for `printf`.
        let mut sample = Sample::new(MACOS_12);
        let constants = sample.section("__DATA_CONST", "__const");
        sample.set(constants + 64, macho::S_MOD_INIT_FUNC_POINTERS.0.into());
        let comparison = crate::compare::compare(&sample.0, &sample.0);
        assert_eq!(comparison.different, []);
        let messages: Vec<_> = comparison.not_compared.iter().map(|it| &*it.message).collect();
        assert_eq!(messages, ["the loader runs something of another library"]);
    }
}
