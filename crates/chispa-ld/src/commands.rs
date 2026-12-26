//! The start of a program: a list of commands for the loader. And its end: the tables that they talk of.

use object::macho::{
    self, BuildToolVersion, BuildVersionCommand, Dylib, DylibCommand, DylinkerCommand, DysymtabCommand,
    EntryPointCommand, FileFlags, LcStr, LinkeditDataCommand, LoadCommandType, MachHeader64, RpathCommand, Section64,
    SegmentCommand64, SegmentFlags, SourceVersionCommand, SymtabCommand, Tool, UuidCommand, Version, VmProt,
};
use object::pod::Pod;
use object::{U32, U64, bytes_of};

use crate::alive::Alive;
use crate::content::Content;
use crate::exports;
use crate::files::{Files, Thing};
use crate::first::{FLAGS, Library, THREADS};
use crate::layout::{Layout, STUB, Span};
use crate::outside::Outside;
use crate::part::{BASE, PAGE, Part, Segment};
use crate::signature;
use crate::symbols::{self, Symbols};
use crate::{ENDIAN, LittleEndian, Program, Reason};

/// Where each table is in the file, and what is in them. Before anybody knows, everything is zero.
#[derive(Default)]
pub(crate) struct Tables {
    fixups: Span,
    exports: Span,
    starts: Span,
    /// Of code that is not code. There is none, and Apple's linker says so.
    data: Span,
    names: Span,
    indirect: Span,
    texts: Span,
    signature: Span,
    /// How many names of each kind there are.
    own: u32,
    offered: u32,
    taken: u32,
    /// Where the program starts.
    main: u32,
}

/// The commands of a program, with their header.
#[derive(Default)]
pub(crate) struct Commands {
    pub bytes: Vec<u8>,
    count: u32,
    /// Where the identifier goes.
    identifier: usize,
}

/// Puts the tables after a program and the commands before it, and signs it.
pub(crate) fn finish<'a>(
    program: &Program<'a>,
    (files, alive): (&Files<'a>, &Alive),
    outside: &Outside,
    layout: &Layout,
    Content { mut bytes, fixups }: Content,
) -> Result<Vec<u8>, Reason> {
    let symbols = Symbols::collect(program, (files, alive), outside, layout);
    let mut tables = Tables {
        own: symbols.own,
        offered: symbols.offered,
        taken: symbols.taken,
        main: match alive.main {
            Thing::Own(file, point) => layout.place(files, file, point),
            Thing::Outside(_) => return Err("another image has the start of the program".into()),
        },
        ..Tables::default()
    };
    tables.fixups = add(&mut bytes, &fixups.table(layout)?);
    tables.exports = add(&mut bytes, &exports::tree(&symbols.exports)?);
    tables.starts = add(&mut bytes, &symbols::starts(files, layout));
    tables.data = add(&mut bytes, &[]);
    tables.names = add(&mut bytes, &symbols.entries);
    tables.indirect = add(&mut bytes, &symbols.indirect);
    tables.texts = add(&mut bytes, &symbols.texts);
    bytes.resize(bytes.len().next_multiple_of(16), 0);
    tables.signature =
        Span { start: bytes.len() as u32, size: signature::size(bytes.len(), program.name) as u32, power: 0 };
    let commands = write(program, layout, &tables);
    bytes[..commands.bytes.len()].copy_from_slice(&commands.bytes);
    signature::sign(&mut bytes, commands.identifier, program.name, layout.segments[0].file);
    Ok(bytes)
}

/// Adds a table to a file. Its size is a multiple of 8, so that the next one is at a round place too.
fn add(bytes: &mut Vec<u8>, table: &[u8]) -> Span {
    let start = bytes.len() as u32;
    bytes.extend(table);
    bytes.resize(bytes.len().next_multiple_of(8), 0);
    Span { start, size: table.len() as u32, power: 0 }
}

/// All the commands, in the order of Apple's linker.
pub(crate) fn write(program: &Program, layout: &Layout, tables: &Tables) -> Commands {
    let mut all = Commands { bytes: vec![0; size_of::<MachHeader64<LittleEndian>>()], ..Commands::default() };
    all.segments(layout, tables);
    all.table(macho::LC_DYLD_CHAINED_FIXUPS, tables.fixups);
    all.table(macho::LC_DYLD_EXPORTS_TRIE, tables.exports);
    all.names(tables);
    all.with_text(
        DylinkerCommand { cmd: kind(macho::LC_LOAD_DYLINKER), cmdsize: word(0), name: text(12) },
        "/usr/lib/dyld",
    );
    all.identifier = all.bytes.len() + size_of::<UuidCommand<LittleEndian>>() - 16;
    all.add(&UuidCommand { cmd: kind(macho::LC_UUID), cmdsize: word(24), uuid: [0; 16] }, &[]);
    all.system(program);
    all.add(
        &EntryPointCommand {
            cmd: kind(macho::LC_MAIN),
            cmdsize: word(24),
            entryoff: long(tables.main.into()),
            stacksize: long(0),
        },
        &[],
    );
    // The loader takes any version of the shared part, because its name already says which one it is.
    let shared = program.shared.map(|it| Library { name: it.name.into(), time: 2, current: 0, compatible: 0 });
    for library in shared.iter().chain(&program.first.libraries) {
        all.library(library);
    }
    for (at, path) in program.run_paths.iter().enumerate() {
        // Newer loaders refuse a program that says one twice, and Apple's linker leaves the second one out.
        if !program.run_paths[..at].contains(path) {
            all.with_text(RpathCommand { cmd: kind(macho::LC_RPATH), cmdsize: word(0), path: text(12) }, path);
        }
    }
    all.table(macho::LC_FUNCTION_STARTS, tables.starts);
    all.table(macho::LC_DATA_IN_CODE, tables.data);
    all.table(macho::LC_CODE_SIGNATURE, tables.signature);
    all.header(layout);
    all
}

impl Commands {
    /// Adds a command, with what comes after its fixed part. That one says how much both take.
    fn add(&mut self, command: &impl Pod, rest: &[u8]) {
        self.bytes.extend(bytes_of(command));
        self.bytes.extend(rest);
        self.count += 1;
    }

    /// Adds a command that ends with a text. All of them have their size in the same place.
    fn with_text(&mut self, command: impl Pod, text: &str) {
        let start = self.bytes.len();
        self.add(&command, text.as_bytes());
        // There is at least one zero after the text.
        self.bytes.resize(start + (self.bytes.len() - start + 1).next_multiple_of(8), 0);
        let size = (self.bytes.len() - start) as u32;
        self.bytes[start + 4..start + 8].copy_from_slice(&size.to_le_bytes());
    }

    fn table(&mut self, command: LoadCommandType, table: Span) {
        let (dataoff, datasize) = (word(table.start), word(table.size));
        self.add(&LinkeditDataCommand { cmd: kind(command), cmdsize: word(16), dataoff, datasize }, &[]);
    }

    /// The segments: what nobody can touch, those of the program, and the tables.
    fn segments(&mut self, layout: &Layout, tables: &Tables) {
        self.segment("__PAGEZERO", (0, BASE), Span::default(), VmProt(0), &[]);
        for own in &layout.segments {
            let sections = layout.sections().filter(|it| it.segment() == own.segment);
            let sections: Vec<_> = sections.map(|it| section(layout, it)).collect();
            let allowed = match own.segment {
                Segment::Text => macho::VM_PROT_READ | macho::VM_PROT_EXECUTE,
                Segment::Constants | Segment::Data => macho::VM_PROT_READ | macho::VM_PROT_WRITE,
            };
            let file = Span { start: own.start, size: own.file, power: 0 };
            let memory = (BASE + u64::from(own.start), own.size.into());
            self.segment(own.segment.name(), memory, file, allowed, &sections);
        }
        let size = (tables.signature.start + tables.signature.size).saturating_sub(layout.size);
        let memory = (BASE + u64::from(layout.tables), size.next_multiple_of(PAGE).into());
        let file = Span { start: layout.size, size, power: 0 };
        self.segment("__LINKEDIT", memory, file, macho::VM_PROT_READ, &[]);
    }

    fn segment(
        &mut self,
        name: &str,
        memory: (u64, u64),
        file: Span,
        allowed: VmProt,
        sections: &[Section64<LittleEndian>],
    ) {
        // The loader adjusts it and then nobody can write there any more.
        let is_constant = name == Segment::Constants.name();
        let segment = SegmentCommand64 {
            cmd: kind(macho::LC_SEGMENT_64),
            cmdsize: word((size_of::<SegmentCommand64<LittleEndian>>() + size_of_val(sections)) as u32),
            segname: padded(name),
            vmaddr: long(memory.0),
            vmsize: long(memory.1),
            fileoff: long(file.start.into()),
            filesize: long(file.size.into()),
            maxprot: U32::new(ENDIAN, allowed),
            initprot: U32::new(ENDIAN, allowed),
            nsects: word(sections.len() as u32),
            flags: U32::new(ENDIAN, if is_constant { macho::SG_READ_ONLY } else { SegmentFlags(0) }),
        };
        self.add(&segment, object::bytes_of_slice(sections));
    }

    /// The two commands for the table of names.
    fn names(&mut self, tables: &Tables) {
        let count = tables.own + tables.offered + tables.taken;
        let symtab = SymtabCommand {
            cmd: kind(macho::LC_SYMTAB),
            cmdsize: word(24),
            symoff: word(tables.names.start),
            nsyms: word(count),
            stroff: word(tables.texts.start),
            strsize: word(tables.texts.size),
        };
        self.add(&symtab, &[]);
        let dysymtab = DysymtabCommand {
            cmd: kind(macho::LC_DYSYMTAB),
            cmdsize: word(size_of::<DysymtabCommand<LittleEndian>>() as u32),
            ilocalsym: word(0),
            nlocalsym: word(tables.own),
            iextdefsym: word(tables.own),
            nextdefsym: word(tables.offered),
            iundefsym: word(tables.own + tables.offered),
            nundefsym: word(tables.taken),
            tocoff: word(0),
            ntoc: word(0),
            modtaboff: word(0),
            nmodtab: word(0),
            extrefsymoff: word(0),
            nextrefsyms: word(0),
            indirectsymoff: word(tables.indirect.start),
            nindirectsyms: word(tables.indirect.size / 4),
            extreloff: word(0),
            nextrel: word(0),
            locreloff: word(0),
            nlocrel: word(0),
        };
        self.add(&dysymtab, &[]);
    }

    /// Which system the program is for, and who made it.
    fn system(&mut self, program: &Program) {
        let system = &program.first.system;
        let tools = system.tools.iter().map(|(tool, version)| BuildToolVersion::<LittleEndian> {
            tool: U32::new(ENDIAN, Tool(*tool)),
            version: U32::new(ENDIAN, Version(*version)),
        });
        let tools: Vec<_> = tools.collect();
        let tools = object::bytes_of_slice(&tools);
        let build = BuildVersionCommand {
            cmd: kind(macho::LC_BUILD_VERSION),
            cmdsize: word((size_of::<BuildVersionCommand<LittleEndian>>() + tools.len()) as u32),
            platform: U32::new(ENDIAN, macho::PLATFORM_MACOS),
            minos: U32::new(ENDIAN, Version(system.oldest)),
            sdk: U32::new(ENDIAN, Version(system.known)),
            ntools: word(system.tools.len() as u32),
        };
        self.add(&build, tools);
        if let Some(version) = system.source {
            let source =
                SourceVersionCommand { cmd: kind(macho::LC_SOURCE_VERSION), cmdsize: word(16), version: long(version) };
            self.add(&source, &[]);
        }
    }

    fn library(&mut self, library: &Library) {
        let dylib = Dylib {
            name: text(24),
            timestamp: word(library.time),
            current_version: U32::new(ENDIAN, Version(library.current)),
            compatibility_version: U32::new(ENDIAN, Version(library.compatible)),
        };
        self.with_text(DylibCommand { cmd: kind(macho::LC_LOAD_DYLIB), cmdsize: word(0), dylib }, &library.name);
    }

    /// Writes what is before the commands, now that they are there.
    fn header(&mut self, layout: &Layout) {
        let start = size_of::<MachHeader64<LittleEndian>>();
        let threads = if layout.has(Part::ThreadVariables) { THREADS } else { 0 };
        let header = MachHeader64::<LittleEndian> {
            magic: U32::new(object::BigEndian, macho::MH_CIGAM_64),
            cputype: U32::new(ENDIAN, macho::CPU_TYPE_ARM64),
            cpusubtype: U32::new(ENDIAN, macho::CPU_SUBTYPE_ARM64_ALL.into()),
            filetype: U32::new(ENDIAN, macho::MH_EXECUTE),
            ncmds: word(self.count),
            sizeofcmds: word((self.bytes.len() - start) as u32),
            flags: U32::new(ENDIAN, FileFlags(FLAGS | threads)),
            reserved: word(0),
        };
        self.bytes[..start].copy_from_slice(bytes_of(&header));
    }
}

/// What the commands say of a part of the program.
fn section(layout: &Layout, part: Part) -> Section64<LittleEndian> {
    let own = layout.parts[part as usize];
    // The slots and the stubs say where the names for them start in their list, and the stubs how big each one is.
    let (first, size) = match part {
        Part::Slots => (layout.parts[Part::Stubs as usize].size / STUB, 0),
        Part::Stubs => (0, STUB),
        _ => (0, 0),
    };
    Section64 {
        sectname: padded(part.name()),
        segname: padded(part.segment().name()),
        addr: long(BASE + u64::from(own.start)),
        size: long(own.size.into()),
        offset: word(if part.is_zeros() { 0 } else { own.start }),
        align: word(own.power.into()),
        reloff: word(0),
        nreloc: word(0),
        flags: U32::new(ENDIAN, part.flags()),
        reserved1: word(first),
        reserved2: word(size),
        reserved3: word(0),
    }
}

fn kind(command: LoadCommandType) -> U32<LittleEndian, LoadCommandType> {
    U32::new(ENDIAN, command)
}

fn word(number: u32) -> U32<LittleEndian> {
    U32::new(ENDIAN, number)
}

fn long(number: u64) -> U64<LittleEndian> {
    U64::new(ENDIAN, number)
}

/// Where the text of a command is: after its fixed part, which has this size.
fn text(offset: u32) -> LcStr<LittleEndian> {
    LcStr { offset: word(offset) }
}

/// A name with zeros after it.
fn padded(name: &str) -> [u8; 16] {
    std::array::from_fn(|at| name.as_bytes().get(at).copied().unwrap_or_default())
}
