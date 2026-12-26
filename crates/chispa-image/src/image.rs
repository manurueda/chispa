//! One arm64 program or library, as its own header describes it.
//!
//! Nothing here judges what it reads: that is for the rules. It only refuses what it cannot walk through.

use std::borrow::Cow;
use std::ops::Range;

use object::macho::{self, MachHeader64};
use object::read::macho::{
    FatArch, LoadCommandData, LoadCommandVariant, MachHeader, MachOFatFile32, MachOFatFile64, Section as _,
    Segment as _,
};
use object::{BigEndian, LittleEndian, U32};

use crate::arm64::{Operation, decode};
use crate::report::{Report, broken, not_checked};
use crate::rules::header::{ARCHITECTURE, COMMANDS, KIND, MAGIC};

/// Every number in an arm64 file is written this way, but for its signature and the header of universal files.
pub(crate) const ENDIAN: LittleEndian = LittleEndian;
/// The size of a page of memory on Apple silicon.
pub(crate) const PAGE: u64 = 0x4000;
/// How many sections a symbol can name: it does it with one byte. Real files have a few dozen.
const MOST: usize = 255;

type Command<'a> = LoadCommandData<'a, LittleEndian>;

/// The view that every rule shares.
pub(crate) struct Image<'a> {
    /// The part of the file for arm64. Every offset counts from here.
    pub bytes: &'a [u8],
    /// Where that part starts. Zero, unless the file is universal.
    pub start: u64,
    pub header: &'a MachHeader64<LittleEndian>,
    pub commands: Vec<Command<'a>>,
    pub segments: Vec<Segment<'a>>,
    /// Those of every segment, in order: a symbol names its section by its place here, from 1.
    pub sections: Vec<Section<'a>>,
}

/// A stretch of the file that the system maps with the same permissions.
pub(crate) struct Segment<'a> {
    pub name: Cow<'a, str>,
    pub address: Range<u64>,
    pub file: Range<u64>,
    pub protection: macho::VmProt,
    /// What the program could still ask for later.
    pub most: macho::VmProt,
    pub flags: macho::SegmentFlags,
}

/// A part of a segment with one kind of content.
pub(crate) struct Section<'a> {
    pub name: Cow<'a, str>,
    /// Its place among the segments.
    pub segment: usize,
    /// The name of the segment that it says it is in.
    pub owner: Cow<'a, str>,
    pub address: Range<u64>,
    /// It starts at a multiple of two to the power of this.
    pub alignment: u32,
    pub offset: u64,
    pub flags: macho::SectionFlags,
    /// Where its entries start in the table of indirect symbols, if it has any there.
    pub first_indirect: u32,
    pub stub_size: u32,
}

impl Section<'_> {
    /// Whether it holds instructions.
    pub fn is_code(&self) -> bool {
        self.flags.0 & (macho::S_ATTR_PURE_INSTRUCTIONS.0 | macho::S_ATTR_SOME_INSTRUCTIONS.0) != 0
    }

    /// Whether it takes memory but no room in the file.
    pub fn is_zeroed(&self) -> bool {
        matches!(self.kind(), macho::S_ZEROFILL | macho::S_GB_ZEROFILL | macho::S_THREAD_LOCAL_ZEROFILL)
    }

    pub fn kind(&self) -> macho::SectionType {
        self.flags.typ()
    }

    pub fn size(&self) -> u64 {
        self.address.end - self.address.start
    }

    /// How many entries of the table of indirect symbols are for this section.
    pub fn indirect_count(&self) -> u64 {
        let each = match self.kind() {
            macho::S_NON_LAZY_SYMBOL_POINTERS
            | macho::S_LAZY_SYMBOL_POINTERS
            | macho::S_LAZY_DYLIB_SYMBOL_POINTERS
            | macho::S_THREAD_LOCAL_VARIABLE_POINTERS => 8,
            macho::S_SYMBOL_STUBS => self.stub_size.into(),
            _ => return 0,
        };
        self.size().checked_div(each).unwrap_or(0)
    }
}

impl<'a> Image<'a> {
    /// Finds the part for arm64 and reads its commands. The report says why it could not.
    pub fn read(file: &'a [u8]) -> Result<Self, Report> {
        let slice = slice(file)?;
        let (start, bytes) = (slice.start as u64, &file[slice]);
        let header = MachHeader64::<LittleEndian>::parse(bytes, 0).ok().filter(|it| it.is_little_endian());
        let Some(header) = header else {
            return Err(broken(MAGIC, "the file does not start like a 64-bit Mach-O"));
        };
        let architecture = header.cputype(ENDIAN);
        if architecture != macho::CPU_TYPE_ARM64 {
            return Err(not_checked(ARCHITECTURE, format_args!("it is for {}, not for arm64", name(architecture))));
        }
        let variant = header.cpusubtype(ENDIAN).id();
        if !VARIANTS.contains(&variant) {
            let message = format_args!("it is for a variant of arm64 that we do not know, {}", variant.0);
            return Err(not_checked(ARCHITECTURE, message));
        }
        let kind = header.filetype(ENDIAN);
        if !matches!(kind, macho::MH_EXECUTE | macho::MH_DYLIB | macho::MH_BUNDLE) {
            return Err(not_checked(
                KIND,
                format_args!("it is neither a program nor a library: its type is {}", kind.0),
            ));
        }
        let mut image = Self { bytes, start, header, commands: Vec::new(), segments: Vec::new(), sections: Vec::new() };
        image.read_commands().map_err(|error| broken(COMMANDS, format_args!("the commands make no sense: {error}")))?;
        if image.sections.len().max(image.segments.len()) > MOST {
            return Err(not_checked(COMMANDS, format_args!("it has more than {MOST} segments or sections")));
        }
        Ok(image)
    }

    /// The address of its header. The loader counts from here in most tables.
    pub fn base(&self) -> u64 {
        self.segments.iter().find(|it| it.name == "__TEXT").map_or(0, |it| it.address.start)
    }

    /// The address of what is so far from its header. After the end of memory comes the start, as for the loader.
    pub fn address(&self, distance: impl Into<u64>) -> u64 {
        self.base().wrapping_add(distance.into())
    }

    /// Whether an address is in memory that the program can use, or right after: some mark the end of something.
    pub fn has(&self, address: u64) -> bool {
        let is_inside = |it: &Segment| it.address.start <= address && address <= it.address.end;
        self.segments.iter().any(|it| it.protection.0 != 0 && is_inside(it))
    }

    pub fn section(&self, segment: &str, name: &str) -> Option<&Section<'a>> {
        self.sections.iter().find(|it| it.name == name && self.segments[it.segment].name == segment)
    }

    /// The section that an address is in.
    pub fn section_at(&self, address: u64) -> Option<&Section<'a>> {
        self.sections.iter().find(|it| it.address.contains(&address))
    }

    /// Whether there is something at an address that can change at any time.
    pub fn is_variable(&self, address: u64) -> bool {
        let Some(section) = self.section_at(address) else { return false };
        let Segment { protection, flags, .. } = &self.segments[section.segment];
        protection.contains(macho::VM_PROT_WRITE) && !flags.contains(macho::SG_READ_ONLY)
    }

    /// What the file has for some addresses. `None` if it does not have all of it, as with zeroed memory.
    pub fn content(&self, address: u64, size: u64) -> Option<&'a [u8]> {
        let segment = self.segments.iter().find(|it| it.address.contains(&address))?;
        let start = segment.file.start.checked_add(address - segment.address.start)?;
        let end = start.checked_add(size).filter(|it| *it <= segment.file.end)?;
        self.bytes.get(usize::try_from(start).ok()?..usize::try_from(end).ok()?)
    }

    /// The same, for a range of them.
    pub fn content_of(&self, addresses: &Range<u64>) -> Option<&'a [u8]> {
        self.content(addresses.start, addresses.end - addresses.start)
    }

    /// The number of 32 bits at an address.
    pub fn word(&self, address: u64) -> Option<u32> {
        Some(u32::from_le_bytes(self.content(address, 4)?.try_into().ok()?))
    }

    /// What the instruction at an address does.
    pub fn instruction(&self, address: u64) -> Option<Operation> {
        Some(decode(self.word(address)?, address))
    }

    /// The path of each library it loads. Imports name them by their place here, from 1. The loader no longer knows
    /// those that wait until somebody uses them, so they have no place.
    pub fn libraries(&self) -> Vec<&'a [u8]> {
        let path = |it: &Command<'a>| match it.variant() {
            Ok(LoadCommandVariant::Dylib(library)) => it.string(ENDIAN, library.dylib.name).ok(),
            _ => None,
        };
        self.commands.iter().filter(|it| it.cmd() != macho::LC_LAZY_LOAD_DYLIB).filter_map(path).collect()
    }

    fn read_commands(&mut self) -> object::Result<()> {
        let mut commands = self.header.load_commands(ENDIAN, self.bytes, 0)?;
        while let Some(command) = commands.next()? {
            self.commands.push(command);
            let Some((segment, sections)) = command.segment_64()? else { continue };
            for section in segment.sections(ENDIAN, sections)? {
                self.sections.push(Section {
                    name: String::from_utf8_lossy(section.name()),
                    segment: self.segments.len(),
                    owner: String::from_utf8_lossy(section.segment_name()),
                    address: range(section.addr(ENDIAN), section.size(ENDIAN)),
                    alignment: section.align(ENDIAN),
                    offset: section.offset(ENDIAN).into(),
                    flags: section.flags(ENDIAN),
                    first_indirect: section.reserved1(ENDIAN),
                    stub_size: section.reserved2(ENDIAN),
                });
            }
            self.segments.push(Segment {
                name: String::from_utf8_lossy(segment.name()),
                address: range(segment.vmaddr(ENDIAN), segment.vmsize(ENDIAN)),
                file: range(segment.fileoff(ENDIAN), segment.filesize(ENDIAN)),
                protection: segment.initprot(ENDIAN),
                most: segment.maxprot(ENDIAN),
                flags: segment.flags(ENDIAN),
            });
        }
        Ok(())
    }
}

/// Where something starts and ends. One that would pass the end of the address space stops there, and the
/// rules on segments complain.
fn range(start: u64, size: u64) -> Range<u64> {
    start..start.saturating_add(size)
}

/// The variants of arm64 that we know, from the best to the worst if there are several. Only the system's own
/// programs are for arm64e.
const VARIANTS: [macho::CpuSubtypeId; 3] =
    [macho::CPU_SUBTYPE_ARM64_ALL, macho::CPU_SUBTYPE_ARM64_V8, macho::CPU_SUBTYPE_ARM64E];

/// The part of a file for arm64: all of it, unless the file is universal.
fn slice(file: &[u8]) -> Result<Range<usize>, Report> {
    let magic = object::from_bytes::<U32<BigEndian>>(file).map_or(0, |(it, _)| it.get(BigEndian));
    let parts = match magic {
        macho::FAT_MAGIC => parts(MachOFatFile32::parse(file).map(|it| it.arches())),
        macho::FAT_MAGIC_64 => parts(MachOFatFile64::parse(file).map(|it| it.arches())),
        _ => return Ok(0..file.len()),
    }?;
    let rank = |it: &&Part| VARIANTS.iter().position(|known| *known == it.variant).unwrap_or(VARIANTS.len());
    let Some(part) = parts.iter().filter(|it| it.cpu == macho::CPU_TYPE_ARM64).min_by_key(rank) else {
        let all: Vec<_> = parts.iter().map(|it| name(it.cpu)).collect();
        return Err(not_checked(ARCHITECTURE, format_args!("it has code for {}, and none for arm64", all.join(", "))));
    };
    let inside = usize::try_from(part.offset).ok().zip(usize::try_from(part.size).ok());
    inside
        .and_then(|(start, size)| Some(start..start.checked_add(size)?))
        .filter(|it| file.get(it.clone()).is_some())
        .ok_or_else(|| broken(MAGIC, "the part for arm64 goes past the end of the file"))
}

struct Part {
    cpu: macho::CpuType,
    variant: macho::CpuSubtypeId,
    offset: u64,
    size: u64,
}

fn parts<A: FatArch>(arches: object::Result<&[A]>) -> Result<Vec<Part>, Report> {
    let arches =
        arches.map_err(|error| broken(MAGIC, format_args!("the list of architectures makes no sense: {error}")))?;
    let part = |it: &A| Part {
        cpu: it.cputype(),
        variant: it.cpusubtype().id(),
        offset: it.offset().into(),
        size: it.size().into(),
    };
    Ok(arches.iter().map(part).collect())
}

fn name(cpu: macho::CpuType) -> String {
    match cpu {
        macho::CPU_TYPE_ARM64 => "arm64".into(),
        macho::CPU_TYPE_X86_64 => "x86_64".into(),
        other => format!("processor {}", other.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{MACOS_12, Sample};

    #[test]
    fn after_the_end_of_memory_comes_the_start() {
        let mut sample = Sample::new(MACOS_12);
        let address = sample.segment("__TEXT") + 24;
        sample.0[address..address + 8].copy_from_slice(&(u64::MAX - 0xf).to_le_bytes());
        assert_eq!(Image::read(&sample.0).unwrap().address(0x10_u32), 0);
    }
}
