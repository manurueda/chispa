//! The debug map: from which object file each function came, so that debuggers find there what they need.
//!
//! It is written in notes, which take turns in the table of symbols and count only by their order.

use std::ops::Range;

use object::macho;

use crate::report::{Report, broken, not_checked};
use crate::rules::debug_map::ORDER;
use crate::symbols::{Symbol, Symbols};

/// One object file, and what the program has of it.
pub(crate) struct Object<'a> {
    pub path: &'a [u8],
    /// When it was written, in seconds since 1970. Zero if the linker preferred not to say.
    pub time: u64,
    pub functions: Vec<(&'a [u8], Range<u64>)>,
    /// Without an address, only the table of symbols has it.
    pub variables: Vec<(&'a [u8], Option<u64>)>,
}

/// Reads the whole map. The report says why it could not.
pub(crate) fn read<'a>(symbols: &Symbols<'a>) -> Result<Vec<Object<'a>>, Report> {
    let mut objects: Vec<Object> = Vec::new();
    // Whether the last object file can have more, what the note before was, and the function that lacks its size.
    let (mut is_open, mut before, mut function) = (false, None, None::<&Symbol>);
    for note in &symbols.all {
        let Some(kind) = note.flags.stab() else { continue };
        let is_size = kind == macho::N_FUN && note.name.is_empty();
        if function.is_some() != is_size {
            let name = function.unwrap_or(note).display();
            return Err(wrong(format_args!("the function {name} has no size, or a size has no function")));
        }
        let object = objects.last_mut().filter(|_| is_open);
        match (kind, object) {
            // The last one is what `strip` leaves when it takes the map away.
            (macho::N_BNSYM | macho::N_ENSYM | macho::N_OPT, _) => {}
            (macho::N_SO, _) => is_open = !note.name.is_empty(),
            (macho::N_OSO, _) if is_open && before == Some(macho::N_SO) => {
                let (path, time) = (note.name, note.value);
                objects.push(Object { path, time, functions: Vec::new(), variables: Vec::new() });
            }
            (macho::N_OSO, _) => {
                let name = note.display();
                return Err(wrong(format_args!("no source file comes right before the object file {name}")));
            }
            (macho::N_FUN | macho::N_GSYM | macho::N_STSYM, None) => {
                return Err(wrong(format_args!("{} is not of any object file", note.display())));
            }
            (macho::N_FUN, Some(object)) => match function.take() {
                Some(it) => object.functions.push((it.name, it.value..it.value.saturating_add(note.value))),
                None => function = Some(note),
            },
            (macho::N_GSYM, Some(it)) => it.variables.push((note.name, Some(note.value).filter(|it| *it != 0))),
            (macho::N_STSYM, Some(it)) => it.variables.push((note.name, Some(note.value))),
            _ => return Err(not_checked(ORDER, format_args!("we do not know what the note {kind:?} is for"))),
        }
        before = Some(kind);
    }
    if is_open {
        return Err(wrong("the last object file does not end"));
    }
    Ok(objects)
}

fn wrong(problem: impl std::fmt::Display) -> Report {
    broken(ORDER, format_args!("the debug map makes no sense: {problem}"))
}
