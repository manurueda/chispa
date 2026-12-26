//! The program and its libraries, as they are in memory.
//!
//! The system tells us about each one when it is ready and before any of its code runs. We look for the addresses
//! of functions of the system in its data, wherever they are: in the table that the linker makes for calls, and in
//! those that people write by hand, like the one of SQLite.

use core::ffi::{CStr, c_int, c_void};
use core::ops::Range;
use core::slice;

use super::call::{ours, replacement_of, take_the_place_of};
use super::log;
use super::names::Known;
use super::system::{self, system_libraries};

/// How a program or a library starts in memory.
#[repr(C)]
struct Header {
    magic: u32,
    processor: [u32; 2],
    kind: u32,
    commands: u32,
    size_of_commands: u32,
    flags: u32,
    reserved: u32,
}

/// After the header, how each part of it is described.
#[repr(C)]
struct Command {
    kind: u32,
    size: u32,
}

/// A part of the file that goes into memory.
#[repr(C)]
struct Segment {
    command: Command,
    name: [u8; 16],
    address: u64,
    size: u64,
    place: u64,
    size_in_file: u64,
    most: u32,
    access: u32,
    sections: u32,
    flags: u32,
}

#[repr(C)]
struct Section {
    name: [u8; 16],
    segment: [u8; 16],
    address: u64,
    size: u64,
    place: u32,
    alignment: u32,
    relocations: [u32; 2],
    flags: u32,
    /// In a table of addresses, where the list of what each one leads to starts.
    first_entry: u32,
    unused: [u32; 2],
}

#[repr(C)]
struct SymbolTable {
    command: Command,
    symbols: u32,
    count: u32,
    names: u32,
    size_of_names: u32,
}

#[repr(C)]
struct DynamicSymbolTable {
    command: Command,
    unused: [u32; 4],
    first_undefined: u32,
    undefined: u32,
    more: [u32; 6],
    /// Which symbol each entry of a table of addresses is.
    entries: u32,
    count_of_entries: u32,
}

#[repr(C)]
struct Symbol {
    name: u32,
    kind: u8,
    section: u8,
    more: u16,
    address: u64,
}

/// Where the program starts.
#[repr(C)]
struct Start {
    command: Command,
    place: u64,
}

/// The number that the linker gave it, which nothing else has.
#[repr(C)]
struct Numbered {
    command: Command,
    number: [u8; 16],
}

/// Something that has a name: another library, or a folder with others.
#[repr(C)]
struct Named {
    command: Command,
    /// Where the name starts, counting from the command.
    name: u32,
}

impl Command {
    /// The libraries that it needs. The system wants some more than others, and here that is the same.
    const LIBRARIES: &[u32] = &[0xc, 0x20, 0x8000_0018, 0x8000_001f, 0x8000_0023];
    /// The folders where it looks for some of them.
    const FOLDERS: &[u32] = &[0x8000_001c];
    const SEGMENT: u32 = 0x19;
    const SYMBOLS: u32 = 0x2;
    const DYNAMIC_SYMBOLS: u32 = 0xb;
    const NUMBER: u32 = 0x1b;
    const START: u32 = 0x8000_0028;
}

impl Segment {
    /// The system does not let anybody write there once it has put the addresses.
    const IS_CLOSED: u32 = 0x10;
    const CAN_BE_WRITTEN: u32 = 0x2;

    fn sections(&'static self) -> &'static [Section] {
        // SAFETY: they come right after it, and it says how many there are.
        unsafe { slice::from_raw_parts((&raw const *self).add(1).cast(), self.sections as usize) }
    }
}

impl Section {
    fn kind(&self) -> u32 {
        const KIND: u32 = 0xff;
        self.flags & KIND
    }

    /// Whether it is one of the tables that the linker makes with the addresses of functions of others.
    fn is_table(&self) -> bool {
        const TABLE: u32 = 6;
        const TABLE_FILLED_LATER: u32 = 7;
        matches!(self.kind(), TABLE | TABLE_FILLED_LATER)
    }

    /// Whether it starts full of zeros, and is not in the file.
    fn is_empty(&self) -> bool {
        const ZEROS: u32 = 1;
        const MANY_ZEROS: u32 = 0xc;
        const ZEROS_OF_THREADS: u32 = 0x12;
        matches!(self.kind(), ZEROS | MANY_ZEROS | ZEROS_OF_THREADS)
    }

    fn has_code(&self) -> bool {
        const CODE: u32 = 0x8000_0000 | 0x400;
        self.flags & CODE != 0
    }
}

impl Symbol {
    /// Whether it belongs to another library.
    fn is_undefined(&self) -> bool {
        const PLACE: u8 = 0xe;
        self.kind & PLACE == 0
    }

    /// Whether it is a function or a variable, and not something for debuggers.
    fn is_defined(&self) -> bool {
        const FOR_DEBUGGERS: u8 = 0xe0;
        const IN_A_SECTION: u8 = 0xe;
        self.kind & FOR_DEBUGGERS == 0 && self.kind & IN_A_SECTION == IN_A_SECTION
    }
}

/// What the processor does, one step at a time.
pub type Instruction = [u8; 4];

/// A program or a library in memory. All that it gives is good for as long as nobody takes it away.
#[derive(Clone, Copy)]
pub struct Image {
    header: &'static Header,
    /// How far it is from where it wanted to be.
    slide: usize,
}

impl Image {
    /// # Safety
    ///
    /// A program or a library starts at `header`, and `slide` is how far that is from where its file says.
    pub unsafe fn new(header: *const c_void, slide: isize) -> Self {
        // SAFETY: by the contract of this function.
        Self { header: unsafe { &*header.cast() }, slide: slide as usize }
    }

    /// The one that has this address inside.
    pub fn with(address: usize) -> Option<Self> {
        // SAFETY: it only looks at the address, and gives the start of an image or null.
        unsafe {
            let header = system::dyld_image_header_containing_address(address as *const c_void);
            let image = Self { header: header.cast::<Header>().as_ref()?, slide: 0 };
            let wanted = image.segment(b"__TEXT\0")?.address as usize;
            Some(Self { slide: (header as usize).wrapping_sub(wanted), ..image })
        }
    }

    /// The program itself.
    pub fn program() -> Option<Self> {
        // SAFETY: it only gives an address.
        Self::with(unsafe { system::_NSGetMachExecuteHeader() } as usize)
    }

    /// The names of the libraries that it needs, which can start in one of its folders.
    pub fn libraries(self) -> impl Iterator<Item = &'static CStr> {
        self.names(Command::LIBRARIES)
    }

    pub fn folders(self) -> impl Iterator<Item = &'static CStr> {
        self.names(Command::FOLDERS)
    }

    fn names(self, kinds: &'static [u32]) -> impl Iterator<Item = &'static CStr> {
        self.commands().filter(|it| kinds.contains(&it.kind)).map(|it| {
            let start = &raw const *it;
            // SAFETY: commands of those kinds are like that, and have a text of C inside.
            unsafe { CStr::from_ptr(start.byte_add((*start.cast::<Named>()).name as usize).cast()) }
        })
    }

    /// Whether it is one of those that the system has always in memory.
    pub fn is_of_the_system(self) -> bool {
        const IS_SHARED: u32 = 0x8000_0000;
        self.header.flags & IS_SHARED != 0
    }

    pub fn is_the_program(self) -> bool {
        const PROGRAM: u32 = 2;
        self.header.kind == PROGRAM
    }

    pub fn start(self) -> *const c_void {
        (&raw const *self.header).cast()
    }

    pub fn path(self) -> &'static CStr {
        // SAFETY: it only looks at the address, and gives a text of C or null.
        unsafe {
            let path = system::dyld_image_path_containing_address(self.start());
            if path.is_null() { c"" } else { CStr::from_ptr(path) }
        }
    }

    /// Where its code is.
    pub fn code(self) -> Range<usize> {
        self.segment(b"__TEXT\0").map_or(0..0, |it| self.range(it.address, it.size))
    }

    /// The number that says which one it is, if it has one, and where that is in its file.
    pub fn number(self) -> Option<(&'static [u8; 16], usize)> {
        // SAFETY: that is what that command is.
        let Numbered { number, .. } = unsafe { self.command(Command::NUMBER) }?;
        Some((number, number.as_ptr() as usize - self.start() as usize))
    }

    /// The parts of it that are code, and where each one is in its file.
    pub fn instructions(self) -> impl Iterator<Item = (&'static [Instruction], usize)> {
        self.segments().flat_map(Segment::sections).filter(|it| it.has_code()).map(move |it| {
            let range = self.range(it.address, it.size);
            // SAFETY: anybody can read it, and nobody changes it.
            let code = unsafe { slice::from_raw_parts(range.start as *const u8, range.len()) };
            (code.as_chunks().0, it.place as usize)
        })
    }

    /// Whether one of its parts has this name, which ends with a zero.
    pub fn has_section(self, name: &[u8]) -> bool {
        self.segments().flat_map(Segment::sections).any(|it| it.name.starts_with(name))
    }

    /// The name of the function that is at an address, if the names of its functions are still there.
    pub fn function_at(self, address: usize) -> Option<&'static CStr> {
        let symbols = Symbols::of(self)?;
        let wanted = address.wrapping_sub(self.slide) as u64;
        let before = symbols.all.iter().filter(|it| it.is_defined() && it.address <= wanted);
        symbols.name(before.max_by_key(|it| it.address)?)
    }

    /// Where the first instruction of the program is.
    pub fn first_instruction(self) -> Option<usize> {
        // SAFETY: that is what that command is.
        let start: &Start = unsafe { self.command(Command::START) }?;
        // It counts from the header.
        Some(self.code().start + start.place as usize)
    }

    /// Puts our functions in the place of those of the system, wherever it has their addresses. `data` hears of the
    /// variables of the system that it uses and that we do not know.
    pub fn take_over(self, data: &mut dyn FnMut(&[u8])) {
        let Some(symbols) = Symbols::of(self) else { return log::lose("does not say which functions it calls") };
        let system = system_libraries();
        if system.is_empty() {
            return log::lose("does not have the libraries of the system where they always are");
        }
        self.open_while(|| {
            let mut work = TakeOver { image: self, symbols, system, found: [0; 64], data };
            self.each_section(|section, words| {
                if section.is_table() {
                    work.fill(section, words)
                }
            });
            work.look_for_the_rest();
            self.each_section(|section, words| {
                if !section.is_table() {
                    work.replace(words)
                }
            });
        });
    }

    /// Puts something else in the place of a few functions, and only in the tables that the linker made. That is enough
    /// for whoever calls them, and it is much less than `take_over` for a library as large as a compiler.
    pub fn change_calls(self, changes: &[Change]) {
        let symbols = || Symbols::of(self);
        self.open_while(|| {
            self.each_section(|section, words| {
                if section.is_table() {
                    for (place, word) in words.iter_mut().enumerate() {
                        let is_filled = !self.code().contains(word);
                        let is_it = |it: &&Change| match is_filled {
                            true => it.from == *word,
                            false => symbols().is_some_and(|all| all.is_entry(section, place, it.name)),
                        };
                        *word = changes.iter().find(is_it).map_or(*word, |it| it.to);
                    }
                }
            });
        });
    }

    /// Does something with its data while anybody can write there.
    fn open_while(self, work: impl FnOnce()) {
        let closed = || self.data().filter(|it| it.flags & Segment::IS_CLOSED != 0);
        if !closed().all(|it| self.allow(it, READ | WRITE)) {
            return log::lose("does not let us change which functions it calls");
        }
        work();
        for segment in closed() {
            self.allow(segment, READ);
        }
    }

    fn allow(self, segment: &Segment, access: c_int) -> bool {
        let range = self.range(segment.address, segment.size);
        // SAFETY: it is all of a part that is data, and it goes back to how it was before the program starts.
        unsafe { system::mprotect(range.start as *mut c_void, range.len(), access) == 0 }
    }

    /// The parts that the system has written in.
    fn data(self) -> impl Iterator<Item = &'static Segment> {
        self.segments().filter(|it| it.access & Segment::CAN_BE_WRITTEN != 0)
    }

    /// Goes through its data, as if all of it were addresses.
    fn each_section(self, mut work: impl FnMut(&Section, &mut [usize])) {
        for section in self.data().flat_map(Segment::sections).filter(|it| !it.is_empty()) {
            let range = self.range(section.address, section.size);
            let start = range.start.next_multiple_of(size_of::<usize>());
            let count = range.end.saturating_sub(start) / size_of::<usize>();
            // SAFETY: it is data of a program that has not started, or of a library that nobody uses yet.
            work(section, unsafe { slice::from_raw_parts_mut(start as *mut usize, count) });
        }
    }

    fn range(self, address: u64, size: u64) -> Range<usize> {
        let start = (address as usize).wrapping_add(self.slide);
        start..start.wrapping_add(size as usize)
    }

    fn commands(self) -> impl Iterator<Item = &'static Command> {
        // SAFETY: the commands come right after the header.
        let mut next = unsafe { (&raw const *self.header).add(1).cast::<Command>() };
        (0..self.header.commands).map(move |_| {
            // SAFETY: there are as many as the header says, and each one says how long it is.
            unsafe {
                let command = &*next;
                next = next.byte_add(command.size as usize);
                command
            }
        })
    }

    /// The first command of a kind.
    ///
    /// # Safety
    ///
    /// Commands of that kind are like `T`.
    unsafe fn command<T>(self, kind: u32) -> Option<&'static T> {
        let command = self.commands().find(|it| it.kind == kind)?;
        // SAFETY: by the contract of this function.
        Some(unsafe { &*(&raw const *command).cast() })
    }

    fn segments(self) -> impl Iterator<Item = &'static Segment> {
        // SAFETY: that is what commands of that kind are.
        self.commands().filter(|it| it.kind == Command::SEGMENT).map(|it| unsafe { &*(&raw const *it).cast() })
    }

    fn segment(self, name: &[u8]) -> Option<&'static Segment> {
        self.segments().find(|it| it.name.starts_with(name))
    }

    /// Something from the last part of the file, where the names are.
    ///
    /// # Safety
    ///
    /// There are `count` of `T` in that place of the file.
    unsafe fn list<T>(self, place: u32, count: u32) -> Option<&'static [T]> {
        let last = self.segment(b"__LINKEDIT\0")?;
        let start = self.range(last.address, 0).start.wrapping_sub(last.place as usize).wrapping_add(place as usize);
        // SAFETY: by the contract of this function, and because that part is in memory as it is in the file.
        Some(unsafe { slice::from_raw_parts(start as *const T, count as usize) })
    }
}

const READ: c_int = 1;
const WRITE: c_int = 2;

/// A function of the system, and what goes in its place.
pub struct Change {
    name: &'static str,
    from: usize,
    to: usize,
}

impl Change {
    /// `place` is where the list of those that we watch says what goes there, which can be under another name.
    pub fn new(name: &'static str, from: *const c_void, place: usize) -> Self {
        Self { name, from: from as usize, to: ours(place, from as usize) }
    }
}

/// What a program or a library says about the names in it, and about those that it takes from others.
#[derive(Clone, Copy)]
struct Symbols {
    all: &'static [Symbol],
    first_undefined: usize,
    undefined: &'static [Symbol],
    entries: &'static [u32],
    names: &'static [u8],
}

impl Symbols {
    fn of(image: Image) -> Option<Self> {
        // SAFETY: those commands say what there is in each place.
        unsafe {
            let table: &SymbolTable = image.command(Command::SYMBOLS)?;
            let dynamic: &DynamicSymbolTable = image.command(Command::DYNAMIC_SYMBOLS)?;
            let all: &[Symbol] = image.list(table.symbols, table.count)?;
            let first_undefined = dynamic.first_undefined as usize;
            Some(Self {
                all,
                first_undefined,
                undefined: all.get(first_undefined..)?.get(..dynamic.undefined as usize)?,
                entries: image.list(dynamic.entries, dynamic.count_of_entries)?,
                names: image.list(table.names, table.size_of_names)?,
            })
        }
    }

    /// Whether an entry of a table is for the function of the system that has this name.
    fn is_entry(&self, table: &Section, place: usize, name: &str) -> bool {
        let entry = self.entries.get(table.first_entry as usize + place);
        let symbol = entry.and_then(|it| self.all.get(*it as usize)).filter(|it| it.is_undefined());
        symbol.and_then(|it| self.name(it)).is_some_and(|it| it.to_bytes() == name.as_bytes())
    }

    /// The name of one, as in C: the linker puts a line before.
    fn name(&self, symbol: &Symbol) -> Option<&'static CStr> {
        let name = CStr::from_bytes_until_nul(self.names.get(symbol.name as usize..)?).ok()?;
        if name.to_bytes().first() != Some(&b'_') {
            return Some(name);
        }
        CStr::from_bytes_with_nul(&name.to_bytes_with_nul()[1..]).ok()
    }
}

/// The work of `Image::take_over`.
struct TakeOver<'a> {
    image: Image,
    symbols: Symbols,
    system: Range<usize>,
    /// Which ones we have found in some table, as bits. If there are more, we look for them again.
    found: [u64; 64],
    data: &'a mut dyn FnMut(&[u8]),
}

impl TakeOver<'_> {
    /// Changes a table that the linker made with the addresses of functions of others.
    fn fill(&mut self, table: &Section, words: &mut [usize]) {
        let entries = self.symbols.entries.get(table.first_entry as usize..).unwrap_or_default();
        for (word, entry) in words.iter_mut().zip(entries) {
            // What is not a place in the list belongs to the program itself.
            let Some(symbol) = self.symbols.all.get(*entry as usize).filter(|it| it.is_undefined()) else { continue };
            // An older linker can leave there the address of what will fill it the first time that somebody calls.
            let is_filled = !self.image.code().contains(word);
            // What is of another library that does not come with the system stays as it is, but it is found all the
            // same. A program can take thousands of functions from one, and to look for each of them, whenever the
            // program starts, takes longer than the rest.
            let address = if is_filled { *word } else { self.look_for(symbol) };
            *word = self.replacement(symbol, address).unwrap_or(*word);
            self.has_found(*entry as usize);
        }
    }

    /// Those that are in no table are somewhere in the data of the program, and we need to know what to look for.
    fn look_for_the_rest(&mut self) {
        for (place, symbol) in self.symbols.undefined.iter().enumerate() {
            let is_found = self.found.get(place / 64).is_some_and(|it| it >> (place % 64) & 1 == 1);
            let is_harmless =
                || self.symbols.name(symbol).is_none_or(|it| crate::NAMES.find(it.to_bytes()) == Known::Harmless);
            if !is_found && !is_harmless() {
                self.replacement(symbol, self.look_for(symbol));
            }
        }
    }

    /// Changes the addresses that are anywhere else.
    fn replace(&self, words: &mut [usize]) {
        for word in words.iter_mut().filter(|it| self.system.contains(it)) {
            *word = replacement_of(*word).unwrap_or(*word);
        }
    }

    fn has_found(&mut self, entry: usize) {
        let place = entry.wrapping_sub(self.symbols.first_undefined);
        if let Some(bits) = self.found.get_mut(place / 64) {
            *bits |= 1 << (place % 64);
        }
    }

    fn look_for(&self, symbol: &Symbol) -> usize {
        // SAFETY: it is a text of C.
        self.symbols.name(symbol).map_or(0, |it| unsafe { system::dlsym(system::ANYWHERE, it.as_ptr()) } as usize)
    }

    /// What goes in the place of a function of the system. Nothing if it is not of the system, or if it can stay.
    fn replacement(&mut self, symbol: &Symbol, address: usize) -> Option<usize> {
        let name = self.symbols.name(symbol)?.to_bytes();
        if !self.system.contains(&address) {
            return None;
        }
        take_the_place_of(name, address, || {
            let is_code = is_code(address);
            if !is_code {
                (self.data)(name);
            }
            is_code
        })
    }
}

/// Whether there is code at an address of the system, and not a variable.
pub fn is_code(address: usize) -> bool {
    let Some(image) = Image::with(address) else { return false };
    let mut sections = image.segments().flat_map(Segment::sections);
    sections.any(|it| it.has_code() && image.range(it.address, it.size).contains(&address))
}
