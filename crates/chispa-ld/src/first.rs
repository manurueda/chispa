//! What Apple's linker said of the system when it linked a program.
//!
//! It reads what the SDK says of every library of the system, which takes longer than all that we do. But the names
//! that a program takes from the system are the same after an edit, or nearly. So we take from the last program who has
//! each name, which versions it asks for, and everything else that is about the system and not about the program.
//!
//! The shared part says the same, because it is linked with the same words, and it uses most of those names.

use std::collections::BTreeMap;

use object::macho::{self, BuildToolVersion, MachHeader64, Nlist64};
use object::read::macho::{DyldChainedImport, LoadCommandVariant, MachHeader, Nlist};
use serde::{Deserialize, Serialize};

use crate::file::{lossy, unreadable};
use crate::{ENDIAN, LittleEndian, Reason};

/// What Apple's linker said of the system when it linked something.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct First {
    pub(crate) system: System,
    /// In the order in which the loader loads them.
    pub(crate) libraries: Vec<Library>,
    /// Which of the libraries has each name that somebody used.
    pub(crate) names: BTreeMap<String, usize>,
}

/// The system that a program is for.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct System {
    /// The oldest one where it runs, and the one that it knows.
    pub oldest: u32,
    pub known: u32,
    /// Who made it, with their versions.
    pub tools: Vec<(u32, u32)>,
    /// The version of its sources, which is nearly always none.
    pub source: Option<u64>,
}

/// A library of the system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Library {
    pub name: String,
    pub time: u32,
    pub current: u32,
    pub compatible: u32,
}

/// What every program that we know how to write says of itself, and what it says if it has variables for each thread.
pub(crate) const FLAGS: u32 = macho::MH_NOUNDEFS.0 | macho::MH_DYLDLINK.0 | macho::MH_TWOLEVEL.0 | macho::MH_PIE.0;
pub(crate) const THREADS: u32 = macho::MH_HAS_TLV_DESCRIPTORS.0;

impl First {
    /// Reads a whole program that Apple's linker made, or a shared part. If somebody has put a program in two parts in
    /// its place, the shared part that it loads is left out: `shared` is how their names start, and may be empty.
    ///
    /// A program also has to have nothing in its header and its commands that we do not know how to write. What a word
    /// of the command line does to its sections or its names nobody sees here, like `-sectcreate`, `-order_file` or
    /// `-exported_symbols_list`: whoever calls only lets those through that do nothing of that.
    pub fn read(program: &[u8], shared: &str) -> Result<Self, Reason> {
        let header = MachHeader64::<LittleEndian>::parse(program, 0).map_err(|_| "it is not a program")?;
        let (cpu, kind, flags) = (header.cputype(ENDIAN), header.filetype(ENDIAN), header.flags(ENDIAN));
        let is_known = matches!(kind, macho::MH_EXECUTE | macho::MH_DYLIB);
        if cpu != macho::CPU_TYPE_ARM64 || !is_known || header.cpusubtype.get(ENDIAN).0 != 0 {
            return Err("it is not a program for arm64".into());
        }
        if kind == macho::MH_EXECUTE && flags.0 & !THREADS != FLAGS {
            return Err(format!("we do not know how to write a program with the flags {flags:#x}"));
        }
        let mut found = Found { shared, ..Found::default() };
        let (mut replaceable, mut own) = (None, Vec::new());
        let mut commands = header.load_commands(ENDIAN, program, 0).map_err(unreadable)?;
        while let Some(command) = commands.next().map_err(unreadable)? {
            match command.variant().map_err(unreadable)? {
                LoadCommandVariant::Dylib(it) if command.cmd() == macho::LC_LOAD_DYLIB => {
                    let name = command.string(ENDIAN, it.dylib.name).map_err(unreadable)?;
                    found.libraries.push(Library {
                        name: std::str::from_utf8(name).map_err(unreadable)?.into(),
                        time: it.dylib.timestamp.get(ENDIAN),
                        current: it.dylib.current_version.get(ENDIAN).0,
                        compatible: it.dylib.compatibility_version.get(ENDIAN).0,
                    });
                }
                LoadCommandVariant::BuildVersion(it, tools) if it.platform.get(ENDIAN) == macho::PLATFORM_MACOS => {
                    found.system = Some((it.minos.get(ENDIAN).0, it.sdk.get(ENDIAN).0));
                    let tools = object::slice_from_bytes::<BuildToolVersion<_>>(tools, it.ntools.get(ENDIAN) as usize);
                    let (tools, _) = tools.map_err(|()| "its list of tools is not whole")?;
                    found.tools.extend(tools.iter().map(|it| (it.tool.get(ENDIAN).0, it.version.get(ENDIAN).0)));
                }
                LoadCommandVariant::SourceVersion(it) => found.source = Some(it.version.get(ENDIAN)),
                LoadCommandVariant::EntryPoint(it) if it.stacksize.get(ENDIAN) != 0 => {
                    return Err("it asks for a stack of another size".into());
                }
                LoadCommandVariant::Symtab(it) => {
                    let table = it.symbols::<MachHeader64<_>, _>(ENDIAN, program).map_err(unreadable)?;
                    for symbol in table.iter().filter(|it| !it.is_stab() && it.n_type().is_ext()) {
                        let name = symbol.name(ENDIAN, table.strings()).map_err(unreadable)?;
                        if symbol.is_undefined() {
                            found.names.push((name, *symbol));
                        } else {
                            own.push(name);
                        }
                    }
                }
                LoadCommandVariant::LinkeditData(it) if command.cmd() == macho::LC_DYLD_CHAINED_FIXUPS => {
                    let table = it.chained_fixups(ENDIAN, program).map_err(unreadable)?;
                    let imports = table.imports(ENDIAN).and_then(|it| it.collect::<Result<Vec<_>, _>>());
                    let imports = imports.map_err(unreadable)?.into_iter();
                    let is_replaceable = |it: &DyldChainedImport| it.dylib == macho::BIND_SPECIAL_DYLIB_WEAK_LOOKUP;
                    replaceable = Some(imports.filter(is_replaceable).map(|it| it.name).collect::<Vec<_>>());
                }
                _ if HARMLESS.contains(&command.cmd()) => {}
                _ => return Err(format!("we do not know how to write its command {:#x}", command.cmd())),
            }
        }
        // The flag alone says little: every shared part of Rust has it, because it brings names that others can
        // replace. What it asks for in that way is in the table for the loader.
        if replaceable.is_none() && flags.0 & macho::MH_BINDS_TO_WEAK.0 != 0 {
            return Err("other images can replace something that it uses, and it does not say what".into());
        }
        let is_known = |it: &&&[u8]| can_be_replaced(it) || own.contains(*it);
        if let Some(name) = replaceable.iter().flatten().find(|it| !is_known(it)) {
            return Err(format!("other images can replace {}, and we did not know", lossy(name)));
        }
        found.join()
    }

    /// Which of the libraries has a name, by its place in the list.
    pub(crate) fn library(&self, name: &str) -> Option<usize> {
        self.names.get(name).copied().filter(|it| *it < self.libraries.len())
    }

    /// Joins what a newer link said, of the same program or of its shared part. Each one uses names of the system that
    /// the other does not. If the system is not the same any more, only the newer one counts.
    pub fn add(&mut self, newer: Self) {
        if (&self.system, &self.libraries) == (&newer.system, &newer.libraries) {
            self.names.extend(newer.names);
        } else {
            *self = newer;
        }
    }
}

/// Whether any image can have another one of a name of the system, which the loader then gives to all of them. Apple's
/// linker asks for it in another way, which [`First::read`] sees. In the SDK of macOS 27 they are all of C++, like
/// `operator new`, but for one.
pub(crate) fn can_be_replaced(name: &[u8]) -> bool {
    name.starts_with(b"__Z") || name == b"__os_debug_log_redirect_func"
}

/// Whether a program that offers a name replaces the one of the system for all images. Those are the operators that
/// take memory and give it back, and what is of the standard library of C++. Apple's linker says so in the header.
pub(crate) fn replaces(name: &[u8]) -> bool {
    const STARTS: [&str; 10] =
        ["__Znw", "__Zna", "__Zdl", "__Zda", "__ZSt", "__ZNSt", "__ZNKSt", "__ZTISt", "__ZTSSt", "__ZTVSt"];
    STARTS.iter().any(|it| name.starts_with(it.as_bytes())) || name == b"__os_debug_log_redirect_func"
}

/// What is found in a program, before it is put together.
#[derive(Default)]
struct Found<'a> {
    shared: &'a str,
    system: Option<(u32, u32)>,
    tools: Vec<(u32, u32)>,
    source: Option<u64>,
    libraries: Vec<Library>,
    names: Vec<(&'a [u8], Nlist64<LittleEndian>)>,
}

impl Found<'_> {
    fn join(self) -> Result<First, Reason> {
        let (oldest, known) = self.system.ok_or("it does not say which system it is for")?;
        // The place of each library in the list without the shared part.
        let mut places = Vec::new();
        let mut libraries = Vec::new();
        for library in self.libraries {
            let is_shared = !self.shared.is_empty() && library.name.starts_with(self.shared);
            places.push((!is_shared).then_some(libraries.len()));
            libraries.extend((!is_shared).then_some(library));
        }
        let mut names = BTreeMap::new();
        for (name, symbol) in self.names {
            let desc = symbol.n_desc(ENDIAN).0;
            // Numbers after the last library mean that anybody can have it, as what a shared part wants of programs.
            let library = (desc >> 8 & 0xff).checked_sub(1).and_then(|it| *places.get(usize::from(it))?);
            // Without a name that is optional the program starts too, and ours would not.
            if let (Some(library), 0) = (library, desc & macho::N_WEAK_REF.0) {
                names.insert(std::str::from_utf8(name).map_err(unreadable)?.into(), library);
            }
        }
        Ok(First { system: System { oldest, known, tools: self.tools, source: self.source }, libraries, names })
    }
}

/// The commands that say nothing about the system: what they say is of the program itself, and we write our own.
const HARMLESS: [macho::LoadCommandType; 13] = [
    macho::LC_ID_DYLIB,
    macho::LC_SEGMENT_64,
    macho::LC_DYLD_CHAINED_FIXUPS,
    macho::LC_DYLD_EXPORTS_TRIE,
    macho::LC_DYLD_INFO_ONLY,
    macho::LC_DYSYMTAB,
    macho::LC_LOAD_DYLINKER,
    macho::LC_UUID,
    macho::LC_MAIN,
    macho::LC_RPATH,
    macho::LC_FUNCTION_STARTS,
    macho::LC_DATA_IN_CODE,
    macho::LC_CODE_SIGNATURE,
];
