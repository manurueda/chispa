//! What each object file has for the others, and what it wants from them.
//!
//! Only what rustc and clang write for plain Rust and C is known here: these sections, these commands and these kinds
//! of names. Anything else can be a trick of the linker or of the loader, and those see one image or another when a
//! program is cut in two. Then the whole file is refused.

use std::mem::offset_of;
use std::path::Path;

use object::LittleEndian;
use object::macho::{self, MachHeader64, SectionType};
use object::read::archive::{ArchiveFile, ArchiveMember};
use object::read::macho::{MachHeader, Nlist, Section, Segment};

use crate::Reason;

const ENDIAN: LittleEndian = LittleEndian;

/// One object file, by itself or inside of a library.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Member<'a> {
    pub defined: Vec<Defined<'a>>,
    /// The names that it uses and somebody else has to define.
    pub wanted: Vec<&'a str>,
    /// How many functions the system calls before `main`, only because this file is there.
    pub starts: usize,
    /// Whether it has data that the program can change.
    pub has_state: bool,
}

/// A name that any other file of the same image can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Defined<'a> {
    pub name: &'a str,
    /// Whether other images can see it.
    pub is_visible: bool,
    /// Whether it is one of several copies, and any of them will do.
    pub is_copy: bool,
    /// Whether it is something in this file. A name can also be only a number, or ask the linker for memory.
    pub is_here: bool,
}

/// The object files in a file: all those of a library, or itself.
pub(crate) fn read<'a>(path: &Path, file: &'a [u8]) -> Result<Vec<Member<'a>>, Reason> {
    let wrong = |what: &dyn std::fmt::Display| format!("{}: {what}", path.display());
    if !file.starts_with(&object::archive::MAGIC) {
        return Ok(vec![Member::read(file).map_err(|reason| wrong(&reason))?]);
    }
    let archive = ArchiveFile::parse(file).map_err(|error| wrong(&error))?;
    let member = |member: object::Result<ArchiveMember<'a>>| {
        let member = member.map_err(|error| wrong(&error))?;
        let content = member.data(file).map_err(|error| wrong(&error))?;
        let name = String::from_utf8_lossy(member.name());
        Member::read(content).map_err(|reason| wrong(&format_args!("{name}: {reason}")))
    };
    archive.members().map(member).collect()
}

/// Whether a debugger finds something in an object file, by the start of it. rustc leaves those where they are, and
/// deletes the others.
pub(crate) fn has_debug_info(file: &[u8]) -> bool {
    let sections = || {
        let header = MachHeader64::<LittleEndian>::parse(file, 0)?;
        let mut commands = header.load_commands(ENDIAN, file, 0)?;
        while let Some(command) = commands.next()? {
            if let Some((segment, sections)) = command.segment_64()? {
                return segment.sections(ENDIAN, sections);
            }
        }
        Ok(&[][..])
    };
    sections().is_ok_and(|it| it.iter().any(|it| it.name() == b"__debug_info"))
}

/// Lets other images use some names that an object file defines only for its own.
pub(crate) fn show(file: &mut [u8], names: &[String]) -> Result<(), Reason> {
    let marks = hidden(file, names).map_err(|error| format!("it makes no sense: {error}"))?;
    marks.into_iter().for_each(|it| file[it] &= !macho::N_PEXT.0);
    Ok(())
}

/// Where an object file says that it hides each of these names.
fn hidden(content: &[u8], names: &[String]) -> object::Result<Vec<usize>> {
    let header = MachHeader64::<LittleEndian>::parse(content, 0)?;
    let (mut marks, mut commands) = (Vec::new(), header.load_commands(ENDIAN, content, 0)?);
    while let Some(command) = commands.next()? {
        let Some(symtab) = command.symtab()? else { continue };
        let table = symtab.symbols::<MachHeader64<_>, _>(ENDIAN, content)?;
        for (at, symbol) in table.iter().enumerate() {
            let is_hidden = !symbol.is_stab() && symbol.n_type().is_pext();
            if is_hidden && names.iter().any(|it| symbol.name(ENDIAN, table.strings()) == Ok(it.as_bytes())) {
                let symbol = symtab.symoff.get(ENDIAN) as usize + at * size_of::<macho::Nlist64<LittleEndian>>();
                marks.push(symbol + offset_of!(macho::Nlist64<LittleEndian>, n_type));
            }
        }
    }
    Ok(marks)
}

impl<'a> Member<'a> {
    fn read(content: &'a [u8]) -> Result<Self, Reason> {
        let unreadable = |error: object::Error| format!("it makes no sense: {error}");
        let header = MachHeader64::<LittleEndian>::parse(content, 0).map_err(|_| "it is not an object file")?;
        if header.cputype(ENDIAN) != macho::CPU_TYPE_ARM64 || header.filetype(ENDIAN) != macho::MH_OBJECT {
            return Err("it is not an object file for arm64".into());
        }
        let mut member = Self::default();
        let mut commands = header.load_commands(ENDIAN, content, 0).map_err(unreadable)?;
        while let Some(command) = commands.next().map_err(unreadable)? {
            match command.cmd() {
                macho::LC_SEGMENT_64 => {
                    let Some((segment, sections)) = command.segment_64().map_err(unreadable)? else { continue };
                    for section in segment.sections(ENDIAN, sections).map_err(unreadable)? {
                        member.look_at(section)?;
                    }
                }
                macho::LC_SYMTAB => {
                    let Some(table) = command.symtab().map_err(unreadable)? else { continue };
                    let table = table.symbols::<MachHeader64<_>, _>(ENDIAN, content).map_err(unreadable)?;
                    for symbol in table.iter() {
                        if !symbol.is_stab() && symbol.n_type().is_ext() {
                            let name = symbol.name(ENDIAN, table.strings()).map_err(unreadable)?;
                            member.learn(std::str::from_utf8(name).map_err(|_| "a name is not text")?, symbol)?;
                        }
                    }
                }
                it if HARMLESS.contains(&it) => {}
                it => return Err(format!("we do not know what its command {} is for", it.0)),
            }
        }
        Ok(member)
    }

    fn look_at(&mut self, section: &macho::Section64<LittleEndian>) -> Result<(), Reason> {
        let (segment, name, kind) = (section.segment_name(), section.name(), section.section_type(ENDIAN));
        match segment {
            // The linker does not copy these. The metadata of Rust are in one of them.
            b"__DWARF" | b"__LLVM" => {}
            _ if SECTIONS.contains(&(segment, name, kind)) => {
                let size = section.size(ENDIAN);
                self.has_state |= segment == b"__DATA" && name != b"__const" && size > 0;
                if kind == macho::S_MOD_INIT_FUNC_POINTERS {
                    self.starts = self.starts.saturating_add(size as usize / size_of::<u64>());
                }
            }
            _ => {
                let [segment, name] = [segment, name].map(String::from_utf8_lossy);
                return Err(format!("we do not know what its section {segment},{name} is for"));
            }
        }
        Ok(())
    }

    fn learn(&mut self, name: &'a str, symbol: &macho::Nlist64<LittleEndian>) -> Result<(), Reason> {
        // Names that the linker makes up, about the image that they end up in.
        if ["section$", "segment$", "__mh_"].iter().any(|it| name.starts_with(it)) {
            return Err(format!("it looks at the image with {name}"));
        }
        let kind = symbol.n_type().typ();
        let is_marked = |mark: macho::SymbolDesc| symbol.n_desc(ENDIAN).0 & mark.0 != 0;
        let is_visible = !symbol.n_type().is_pext();
        let (is_here, is_copy) = match kind {
            macho::N_UNDF if symbol.n_value(ENDIAN) == 0 => {
                self.wanted.push(name);
                return Ok(());
            }
            // Memory that several files can ask for. These use the marks for something else.
            macho::N_UNDF => {
                self.has_state = true;
                (false, false)
            }
            macho::N_SECT if is_marked(macho::N_SYMBOL_RESOLVER) => {
                return Err(format!("{name} is chosen when the program starts"));
            }
            macho::N_SECT => (true, is_marked(macho::N_WEAK_DEF)),
            macho::N_ABS => (false, false),
            _ => return Err(format!("we do not know what kind of name {name} is")),
        };
        self.defined.push(Defined { name, is_visible, is_copy, is_here });
        Ok(())
    }
}

/// What rustc and clang write for Rust and C, and a linker puts together without looking at what it is.
const SECTIONS: [(&[u8], &[u8], SectionType); 18] = [
    (b"__TEXT", b"__text", macho::S_REGULAR),
    (b"__TEXT", b"__StaticInit", macho::S_REGULAR),
    (b"__TEXT", b"__const", macho::S_REGULAR),
    (b"__TEXT", b"__cstring", macho::S_CSTRING_LITERALS),
    (b"__TEXT", b"__literal4", macho::S_4BYTE_LITERALS),
    (b"__TEXT", b"__literal8", macho::S_8BYTE_LITERALS),
    (b"__TEXT", b"__literal16", macho::S_16BYTE_LITERALS),
    (b"__TEXT", b"__gcc_except_tab", macho::S_REGULAR),
    (b"__TEXT", b"__eh_frame", macho::S_COALESCED),
    (b"__DATA", b"__const", macho::S_REGULAR),
    (b"__DATA", b"__data", macho::S_REGULAR),
    (b"__DATA", b"__bss", macho::S_ZEROFILL),
    (b"__DATA", b"__common", macho::S_ZEROFILL),
    (b"__DATA", b"__thread_vars", macho::S_THREAD_LOCAL_VARIABLES),
    (b"__DATA", b"__thread_data", macho::S_THREAD_LOCAL_REGULAR),
    (b"__DATA", b"__thread_bss", macho::S_THREAD_LOCAL_ZEROFILL),
    (b"__DATA", b"__mod_init_func", macho::S_MOD_INIT_FUNC_POINTERS),
    (b"__LD", b"__compact_unwind", macho::S_REGULAR),
];

/// Commands that say something about the file, and ask for nothing.
const HARMLESS: [macho::LoadCommandType; 5] = [
    macho::LC_DYSYMTAB,
    macho::LC_BUILD_VERSION,
    macho::LC_VERSION_MIN_MACOSX,
    macho::LC_DATA_IN_CODE,
    macho::LC_LINKER_OPTIMIZATION_HINT,
];

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::fs;

    use chispa_vandal::read_damaged;

    use super::*;
    use crate::linker::CC;
    use crate::testing;

    fn object(code: &str) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        fs::read(testing::object(dir.path(), "a", code)).unwrap()
    }

    fn one<'a>(file: &'a [u8]) -> Member<'a> {
        let mut members = read(Path::new("a.o"), file).unwrap();
        assert_eq!(members.len(), 1);
        members.remove(0)
    }

    fn refused(code: &str) -> Reason {
        read(Path::new("a.o"), &object(code)).unwrap_err()
    }

    #[test]
    fn a_damaged_object_is_read_or_there_is_a_reason() {
        let code = "int other(void); __attribute__((constructor)) static void start(void) {} int state = 1; \
             __attribute__((visibility(\"hidden\"))) int hidden(void) { return other(); }";
        let dir = tempfile::tempdir().unwrap();
        let library = fs::read(testing::library(dir.path(), "two", &[code, "int other(void) { return 1; }"])).unwrap();
        assert_eq!(read(Path::new("libtwo.rlib"), &library).unwrap().len(), 2);
        read_damaged(&[object(code), library], |file| {
            _ = read(Path::new("a.o"), file);
            _ = has_debug_info(file);
            _ = show(&mut file.to_vec(), &["_hidden".into(), "_other".into()]);
        });
    }

    #[test]
    fn more_functions_than_there_can_be_are_as_many_as_there_can_be() {
        assert_eq!(one(&testing::starts(macho::MH_OBJECT, 16, 2)).starts, 4);
        assert_eq!(one(&testing::starts(macho::MH_OBJECT, u64::MAX, 9)).starts, usize::MAX);
    }

    #[test]
    fn names_are_defined_or_wanted() {
        let object = object(
            "extern int other(void); \
             int visible(void) { return other(); } \
             int state = 1; \
             static int mine(void) { return 2; } \
             __attribute__((visibility(\"hidden\"))) int hidden(void) { return mine(); } \
             __attribute__((weak)) int weak(void) { return 3; } \
             __attribute__((common)) int common; \
             __attribute__((common, aligned(8))) long aligned;",
        );
        let mut member = one(&object);
        member.defined.sort();
        let expected = [
            ("_aligned", true, false, false),
            ("_common", true, false, false),
            ("_hidden", false, false, true),
            ("_state", true, false, true),
            ("_visible", true, false, true),
            ("_weak", true, true, true),
        ];
        let defined = |(name, is_visible, is_copy, is_here)| Defined { name, is_visible, is_copy, is_here };
        assert_eq!(member.defined, expected.map(defined));
        assert_eq!(member.wanted, ["_other"]);
        assert!(member.has_state && member.starts == 0);
    }

    #[test]
    fn what_starts_by_itself_is_counted() {
        let object =
            object("__attribute__((constructor)) void a(void) {} __attribute__((constructor)) void b(void) {}");
        assert_eq!(one(&object).starts, 2);
    }

    #[test]
    fn code_alone_has_no_state() {
        assert!(!one(&object("int twice(int n) { return 2 * n; } const char *const TEXT = \"a\";")).has_state);
        assert!(one(&object("static int calls; int count(void) { return ++calls; }")).has_state);
        assert!(one(&object("static _Thread_local int calls; int count(void) { return ++calls; }")).has_state);
        assert!(one(&object("__attribute__((common)) int calls;")).has_state);
    }

    #[test]
    fn tricks_of_the_linker_and_the_loader_are_refused() {
        for (code, name) in [
            ("__attribute__((used, section(\"__DATA,__mine\"))) int mine = 1;", "__DATA,__mine"),
            ("__attribute__((used, section(\"__DATA,__interpose\"))) int mine = 1;", "__interpose"),
            ("__asm__(\".globl _pick\\n.symbol_resolver _pick\\n_pick: ret\");", "_pick"),
            (
                "__attribute__((used, section(\"__DATA,__mod_term_func,mod_term_funcs\"))) void (*end)(void);",
                "__DATA,__mod_term_func",
            ),
            (
                "extern int first __asm(\"section$start$__DATA$__mine\"); int get(void) { return first; }",
                "section$start",
            ),
            ("extern int _mh_execute_header; int *get(void) { return &_mh_execute_header; }", "__mh_execute_header"),
            // The file asks for a library that nobody sees in the command line.
            ("__asm__(\".linker_option \\\"-lz\\\"\");", "command 45"),
        ] {
            let reason = refused(code);
            assert!(reason.contains(name) && reason.contains("a.o"), "{reason}");
        }
    }

    #[test]
    fn a_library_has_the_members_that_were_put_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let members = ["int one(void) { return 1; }", "int one(void); int two(void) { return one() + 1; }"];
        let path = testing::library(dir.path(), "numbers", &members);
        let file = fs::read(&path).unwrap();
        let members = read(&path, &file).unwrap();
        let defined: Vec<_> = members.iter().flat_map(|it| &it.defined).map(|it| it.name).collect();
        assert_eq!(defined, ["_one", "_two"]);
        assert_eq!(members[1].wanted, ["_one"]);
        assert!(read(&path, &file[..file.len() / 2]).unwrap_err().contains("libnumbers.rlib"));
    }

    #[test]
    fn what_is_for_debuggers_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        testing::object(dir.path(), "a", "int a(void) { return 1; }");
        let has_some = || {
            let mut file = fs::read(dir.path().join("a.o")).unwrap();
            file.truncate(1 << 12);
            has_debug_info(&file)
        };
        assert!(has_some());
        testing::run(dir.path(), CC, &["-c", "a.c"]);
        assert!(!has_some());
        assert!(!has_debug_info(b"anything"));
    }

    #[test]
    fn a_hidden_name_can_be_shown() {
        let mut file = object(
            "__attribute__((visibility(\"hidden\"))) int one(void) { return 1; } \
             __attribute__((visibility(\"hidden\"))) int two(void) { return 2; }",
        );
        let before = file.clone();
        show(&mut file, &["_two".into(), "_three".into()]).unwrap();
        let visible: Vec<_> = one(&file).defined.iter().filter(|it| it.is_visible).map(|it| it.name).collect();
        assert_eq!(visible, ["_two"]);
        assert_eq!(before.iter().zip(&file).filter(|(a, b)| a != b).count(), 1, "nothing else changes");
        assert!(show(&mut [0; 100], &[]).is_err());
    }

    #[test]
    fn anything_else_is_not_an_object_file() {
        for file in [&b""[..], b"int main() {}", b"BC\xc0\xde", &[0; 100]] {
            assert!(read(Path::new("a.o"), file).unwrap_err().contains("a.o"));
        }
        let dir = tempfile::tempdir().unwrap();
        testing::object(dir.path(), "a", "int a(void) { return 1; }");
        for args in [&["-c", "a.c", "-arch", "x86_64", "-o", "b"][..], &["-dynamiclib", "a.o", "-o", "b"]] {
            testing::run(dir.path(), CC, args);
            let file = fs::read(dir.path().join("b")).unwrap();
            assert!(read(Path::new("b"), &file).unwrap_err().contains("not an object file for arm64"), "{args:?}");
        }
    }
}
