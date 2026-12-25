//! Which source an object file comes from, for debuggers.
//!
//! What a debugger wants to know stays in the object files. The program only says where those are, and which source
//! each one was made from. The first entry of what the compiler wrote for debuggers says which. It is DWARF: an entry
//! is a list of values, and its shape, in another section, says what each value is and in which form.
//!
//! Source: the standard of [DWARF 4](https://dwarfstd.org/dwarf4std.html), sections 7.5 and 7.6.

use object::read::Bytes;
use object::{U16, U32};

use crate::{ENDIAN, LittleEndian, Reason};

/// The kind of the first entry, and the only two of its values that say where the source is: its name, and the folder
/// that the name starts from.
const COMPILE_UNIT: u64 = 0x11;
const NAME: u64 = 0x03;
const FOLDER: u64 = 0x1b;

/// Two forms of a text: in the entry itself, or in a section for all of them.
const STRING: u64 = 0x08;
const STRP: u64 = 0x0e;

/// The path of the source of a file with these sections. Nothing if the file says nothing for debuggers.
pub(crate) fn read<'a>(section: impl Fn(&str) -> &'a [u8]) -> Option<Result<Vec<u8>, Reason>> {
    let [entries, shapes, texts] = ["__debug_info", "__debug_abbrev", "__debug_str"].map(|it| Bytes(section(it)));
    let path = path(entries, shapes, texts).ok_or_else(|| "we do not understand what it says for debuggers".into());
    (!entries.is_empty()).then_some(path)
}

fn path(mut entry: Bytes, mut shape: Bytes, texts: Bytes) -> Option<Vec<u8>> {
    let size = entry.read::<U32<LittleEndian>>().ok()?.get(ENDIAN);
    let version = entry.read::<U16<LittleEndian>>().ok()?.get(ENDIAN);
    let shapes = entry.read::<U32<LittleEndian>>().ok()?.get(ENDIAN);
    // The next version starts in another way, and a size that is too big means that everything has 64 bits.
    if !(2..=4).contains(&version) || size as usize > entry.len() + 6 {
        return None;
    }
    // The size of an address.
    entry.skip(1).ok()?;
    shape.skip(shapes as usize).ok()?;
    find(&mut shape, entry.read_uleb128().ok()?)?;
    let (mut folder, mut name) = (None, None);
    while folder.is_none() || name.is_none() {
        let (what, form) = value(&mut shape)?;
        let text = match form {
            STRING => Some(entry.read_string().ok()?),
            STRP => {
                let place = entry.read::<U32<LittleEndian>>().ok()?.get(ENDIAN);
                Some(texts.read_string_at(place as usize).ok()?)
            }
            _ => {
                entry.skip(size_of_form(form)?).ok()?;
                None
            }
        };
        match what {
            NAME => name = text,
            FOLDER => folder = text,
            _ => {}
        }
    }
    let (folder, name) = (folder?, name?);
    Some(if name.starts_with(b"/") { name.to_vec() } else { [folder, b"/", name].concat() })
}

/// Goes to the values of the shape with this number, if it is the one of what a compiler made at once.
fn find(shapes: &mut Bytes, wanted: u64) -> Option<()> {
    loop {
        // After the last one there is a zero.
        let number = shapes.read_uleb128().ok().filter(|it| *it != 0)?;
        let kind = shapes.read_uleb128().ok()?;
        // Whether other entries are inside.
        shapes.skip(1).ok()?;
        if number == wanted {
            return (kind == COMPILE_UNIT).then_some(());
        }
        while value(shapes)? != (0, 0) {}
    }
}

/// What the next value of a shape is, and in which form.
fn value(shape: &mut Bytes) -> Option<(u64, u64)> {
    Some((shape.read_uleb128().ok()?, shape.read_uleb128().ok()?))
}

/// How many bytes a value takes. Only the forms that rustc and clang use before those two texts.
fn size_of_form(form: u64) -> Option<usize> {
    match form {
        // A mark that is there or not.
        0x19 => Some(0),
        0x0b | 0x0c => Some(1),
        0x05 => Some(2),
        // A number, or a place in another section.
        0x06 | 0x17 => Some(4),
        // An address.
        0x01 | 0x07 => Some(8),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a compiler writes: the values of each shape, and an entry of the last one.
    fn sections(version: u16, shapes: &[&[u8]], entry: &[u8]) -> [Vec<u8>; 3] {
        let mut content = [&version.to_le_bytes()[..], &[0, 0, 0, 0, 8, shapes.len() as u8], entry].concat();
        content.splice(0..0, (content.len() as u32).to_le_bytes());
        let shapes = (1..).zip(shapes).flat_map(|(number, it)| [&[number, 0x11, 1][..], it, &[0, 0]].concat());
        [content, shapes.chain([0]).collect(), b"\0/one\0two/three\0/four\0".to_vec()]
    }

    fn source(sections: &[Vec<u8>; 3]) -> Option<Result<String, Reason>> {
        let path = read(|name| match name {
            "__debug_info" => &sections[0],
            "__debug_abbrev" => &sections[1],
            _ => &sections[2],
        });
        path.map(|it| it.map(|it| String::from_utf8(it).unwrap()))
    }

    /// As rustc says it: who made it, the language, the name, a place of the table of lines, and the folder.
    const RUST: &[u8] = &[0x25, 0x0e, 0x13, 0x05, 0x03, 0x0e, 0x10, 0x17, 0x1b, 0x0e];

    fn rust(name: u8, folder: u8) -> Vec<u8> {
        [[0; 4], [0x1c, 0, name, 0], [0, 0, 9, 9], [9, 9, folder, 0], [0; 4]].concat()
    }

    #[test]
    fn the_source_is_where_the_compiler_was() {
        assert_eq!(source(&sections(4, &[RUST], &rust(6, 1))), Some(Ok("/one/two/three".into())));
        assert_eq!(source(&sections(4, &[RUST], &rust(16, 1))), Some(Ok("/four".into())), "it says all of it");
        // An assembler has the texts in the entry, after two addresses.
        let shape = [0x10, 6, 0x11, 1, 0x12, 1, 0x03, 8, 0x1b, 8];
        let entry = [&[7; 20][..], b"a.S\0/src\0"].concat();
        assert_eq!(source(&sections(2, &[RUST, &shape], &entry)), Some(Ok("/src/a.S".into())));
    }

    #[test]
    fn a_file_without_anything_for_debuggers_has_no_source() {
        assert_eq!(read(|_| &[]), None);
    }

    #[test]
    fn whatever_is_not_the_usual_is_not_understood() {
        let good = sections(4, &[RUST], &rust(6, 1));
        let mut other_kind = good.clone();
        other_kind[1][1] = 0x3c;
        let mut too_long = good.clone();
        too_long[0][..4].fill(0xff);
        for (sections, why) in [
            (sections(5, &[RUST], &rust(6, 1)), "the version"),
            (sections(4, &[&[0x25, 0x0e, 0x03, 0x0e]], &[0; 20]), "there is no folder"),
            (sections(4, &[&[0x03, 0x05, 0x1b, 0x0e]], &[0; 20]), "the name is a number"),
            (sections(4, &[&[0x25, 0x21, 0x03, 0x0e, 0x1b, 0x0e]], &rust(6, 1)), "a form that we do not know"),
            (sections(4, &[RUST], &rust(100, 1)), "the name is nowhere"),
            (sections(4, &[], &rust(6, 1)), "there are no shapes"),
            (other_kind, "it is another kind of entry"),
            (too_long, "it has 64 bits"),
        ] {
            assert!(source(&sections).unwrap().is_err(), "{why}");
        }
    }
}
