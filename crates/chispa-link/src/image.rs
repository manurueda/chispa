//! What came out of the linker, to check that it is what we wanted.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use object::LittleEndian;
use object::macho::{self, MachHeader64, Nlist64, Section64, SectionType};
use object::read::StringTable;
use object::read::macho::{MachHeader, Nlist, Section, Segment, SymbolTable};

use crate::Reason;

const ENDIAN: LittleEndian = LittleEndian;

/// What a program or a library of the system's loader wants from others, what it has for them, and what it does by
/// itself.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Image<'a> {
    pub imports: Vec<Import<'a>>,
    /// The libraries that the system loads with it, as it calls them.
    pub libraries: Vec<&'a str>,
    /// The names of what is in it, but for those that only one object file knew.
    pub defined: Vec<Definition<'a>>,
    /// How many functions the system calls when it loads it.
    pub starts: usize,
}

/// A name that is defined in it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Definition<'a> {
    pub name: &'a str,
    pub address: u64,
    /// Whether other images can find it.
    pub is_exported: bool,
    /// Whether it is what the system needs to give each thread its own.
    pub is_of_thread: bool,
}

/// A name that is defined in another image.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Import<'a> {
    pub name: &'a str,
    /// The library that it has to come from, as it calls itself. Nothing if it can come from any image.
    pub from: Option<&'a str>,
}

impl<'a> Image<'a> {
    pub fn read(file: &'a [u8]) -> Result<Self, Reason> {
        Self::parse(file).map_err(|error| format!("what the linker wrote makes no sense: {error}"))
    }

    fn parse(file: &'a [u8]) -> object::Result<Self> {
        let header = MachHeader64::<LittleEndian>::parse(file, 0)?;
        let (mut image, mut table, mut kinds) = (Self::default(), SymbolTable::default(), Vec::new());
        let mut commands = header.load_commands(ENDIAN, file, 0)?;
        while let Some(command) = commands.next()? {
            if let Some(library) = command.dylib()? {
                image.libraries.push(text(command.string(ENDIAN, library.dylib.name)?));
            } else if let Some(it) = command.symtab()? {
                table = it.symbols::<MachHeader64<_>, _>(ENDIAN, file)?;
            } else if let Some((segment, sections)) = command.segment_64()? {
                for section in segment.sections(ENDIAN, sections)? {
                    kinds.push(section.section_type(ENDIAN));
                    image.starts = image.starts.saturating_add(called_at_start(section));
                }
            }
        }
        for symbol in table.iter() {
            image.learn(symbol, table.strings(), &kinds)?;
        }
        Ok(image)
    }

    /// Adds what a symbol says, once the libraries are known. `kinds` are those of all the sections, in their order.
    fn learn(
        &mut self,
        symbol: &Nlist64<LittleEndian>,
        names: StringTable<'a>,
        kinds: &[SectionType],
    ) -> object::Result<()> {
        // The linker leaves this mark on what the object files hid, or the list of what to export left out.
        let (is_exported, was_hidden) = (symbol.n_type().is_ext(), symbol.n_type().contains(macho::N_PEXT));
        if symbol.is_stab() || !(is_exported || was_hidden) {
            return Ok(());
        }
        let name = text(symbol.name(ENDIAN, names)?);
        if symbol.is_undefined() {
            let library = symbol.library_ordinal(ENDIAN).index().map(|it| usize::from(it) - 1);
            let from = library.and_then(|it| self.libraries.get(it).copied());
            self.imports.push(Import { name, from });
        } else {
            // The first section is number one, and zero is for what is in none.
            let kind = usize::from(symbol.n_sect()).checked_sub(1).and_then(|it| kinds.get(it));
            let is_of_thread = kind == Some(&macho::S_THREAD_LOCAL_VARIABLES);
            self.defined.push(Definition { name, address: symbol.n_value(ENDIAN), is_exported, is_of_thread });
        }
        Ok(())
    }
}

/// How many functions the system calls because of this section, when it loads the image.
fn called_at_start(section: &Section64<LittleEndian>) -> usize {
    // The newer format has offsets of half the size.
    let each = match section.section_type(ENDIAN) {
        macho::S_MOD_INIT_FUNC_POINTERS => size_of::<u64>(),
        macho::S_INIT_FUNC_OFFSETS => size_of::<u32>(),
        _ => return 0,
    };
    section.size(ENDIAN) as usize / each
}

/// The start of a file of the linker. It says what the rest is, and the rest can be large.
pub(crate) fn start(file: &Path) -> io::Result<Vec<u8>> {
    let mut start = Vec::new();
    File::open(file)?.take(1 << 16).read_to_end(&mut start)?;
    Ok(start)
}

/// What the linker calls a program, which is another thing if it does something else. Debuggers use it for the same.
pub(crate) fn mark(program: &Path) -> io::Result<[u8; 16]> {
    let start = start(program)?;
    let mark = MachHeader64::<LittleEndian>::parse(&*start, 0).and_then(|it| it.uuid(ENDIAN, &*start, 0));
    mark.ok().flatten().ok_or_else(|| io::Error::other(format!("{} has no mark", program.display())))
}

/// Nothing if it is not text. No name that we look for is like that.
fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap_or_default()
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::fs;

    use super::*;
    use crate::linker::CC;
    use crate::testing::{damage_ends, object, run, starts};

    #[test]
    fn it_says_what_it_has_and_where_the_rest_comes_from() {
        let dir = tempfile::tempdir().unwrap();
        let code = "int twice(int); int asked(void); __attribute__((constructor)) static void start(void) {} \
             static int only(void) { return asked(); } _Thread_local int each = 1; \
             __attribute__((visibility(\"hidden\"))) int mine(void) { return only() + each; } \
             int main(void) { return twice(1) + mine(); }";
        object(dir.path(), "main", code);
        object(dir.path(), "twice", "int twice(int n) { return 2 * n; }");
        run(dir.path(), CC, &["-dynamiclib", "twice.o", "-o", "libtwice.dylib", "-install_name", "@rpath/a"]);
        for fixups in ["-Wl,-fixup_chains", "-Wl,-no_fixup_chains"] {
            let args = ["main.o", "libtwice.dylib", "-Wl,-U,_asked", fixups, "-o", "main"];
            run(dir.path(), CC, &args);
            let file = fs::read(dir.path().join("main")).unwrap();
            let image = Image::read(&file).unwrap();
            assert_eq!(image.starts, 1, "{fixups}");
            let from = |name: &str| image.imports.iter().find(|it| it.name == name).unwrap().from;
            assert_eq!(from("_twice"), Some("@rpath/a"));
            assert_eq!(from("_asked"), None);
            let defined = |name: &str| image.defined.iter().find(|it| it.name == name).unwrap();
            assert!(defined("_main").is_exported && !defined("_mine").is_exported);
            assert!(defined("_each").is_of_thread && !defined("_main").is_of_thread);
            assert!(image.defined.iter().all(|it| it.name != "_only"), "nobody else can want it");
            let start = defined("__mh_execute_header").address;
            assert!((start..start + 0x8000).contains(&defined("_main").address));
            assert_eq!(image.libraries, ["@rpath/a", "/usr/lib/libSystem.B.dylib"]);
        }
    }

    #[test]
    fn a_damaged_image_is_read_or_there_is_a_reason() {
        let dir = tempfile::tempdir().unwrap();
        let code = "int puts(const char *); __attribute__((constructor)) static void start(void) {} \
             int main(void) { return puts(\"\"); }";
        object(dir.path(), "main", code);
        run(dir.path(), CC, &["main.o", "-o", "main"]);
        let whole = fs::read(dir.path().join("main")).unwrap();
        assert_eq!(Image::read(&whole).unwrap().starts, 1);
        let program = dir.path().join("main");
        damage_ends(&[whole], move |file| {
            _ = Image::read(file);
            fs::write(&program, file).unwrap();
            _ = mark(&program);
        });
    }

    #[test]
    fn more_functions_than_there_can_be_are_as_many_as_there_can_be() {
        for (size, count, expected) in [(16, 2, 4), (u64::MAX, 9, usize::MAX)] {
            assert_eq!(Image::read(&starts(macho::MH_EXECUTE, size, count)).unwrap().starts, expected);
        }
    }

    #[test]
    fn its_mark_goes_with_what_it_does() {
        let dir = tempfile::tempdir().unwrap();
        let program = |name: &str, code: &str| {
            object(dir.path(), name, code);
            run(dir.path(), CC, &[&format!("{name}.o"), "-o", name]);
            dir.path().join(name)
        };
        let [one, two] = [1, 2].map(|it| program(&format!("a{it}"), &format!("int main(void) {{ return {it}; }}")));
        let before = mark(&one).unwrap();
        assert_ne!(before, mark(&two).unwrap());
        run(dir.path(), "/usr/bin/strip", &["-S", "a1"]);
        assert_eq!(before, mark(&one).unwrap(), "rustc does this to a program after linking it");
        assert!(mark(&dir.path().join("a1.c")).is_err() && mark(&dir.path().join("none")).is_err());
        assert!(mark(&dir.path().join("a1.o")).is_err(), "it does not have any");
    }

    #[test]
    fn what_is_not_an_image_is_refused() {
        assert!(Image::read(b"").is_err());
        assert!(Image::read(b"#!/bin/sh\nexit 1\n").is_err());
    }
}
