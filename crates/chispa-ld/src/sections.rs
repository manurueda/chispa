//! What each section of an object file is for.
//!
//! Only what rustc and clang write for plain Rust and C is here. Anything else can be a trick of the linker or of the
//! loader, and then the file is not for us.

use object::macho::{self, Section64, SectionType};
use object::read::macho::Section as _;

use crate::part::Part;
use crate::{ENDIAN, LittleEndian};

/// What a linker does with a section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Use {
    /// It is in the program, in this part and cut like this.
    Program(Part, Cut),
    /// It says how to leave the functions: in short, and with all the details.
    Exits,
    Frames,
    /// No linker copies it: it is for debuggers or for rustc itself.
    Nothing,
}

/// Where the pieces of a section start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cut {
    /// At each name.
    Names,
    /// After the end of each text. Another text with the same letters can take its place.
    Texts,
    /// Numbers of this many bytes. Another one like it can take its place too.
    Numbers(u32),
    /// Things of this many bytes, and each one counts.
    Every(u32),
}

const PROGRAM: [(&str, &str, SectionType, Part, Cut); 15] = [
    ("__TEXT", "__text", macho::S_REGULAR, Part::Code, Cut::Names),
    ("__TEXT", "__const", macho::S_REGULAR, Part::Constants, Cut::Names),
    ("__TEXT", "__cstring", macho::S_CSTRING_LITERALS, Part::Texts, Cut::Texts),
    ("__TEXT", "__literal4", macho::S_4BYTE_LITERALS, Part::Constants, Cut::Numbers(4)),
    ("__TEXT", "__literal8", macho::S_8BYTE_LITERALS, Part::Constants, Cut::Numbers(8)),
    ("__TEXT", "__literal16", macho::S_16BYTE_LITERALS, Part::Constants, Cut::Numbers(16)),
    ("__TEXT", "__gcc_except_tab", macho::S_REGULAR, Part::Cleanups, Cut::Names),
    ("__DATA", "__const", macho::S_REGULAR, Part::Addresses, Cut::Names),
    ("__DATA", "__data", macho::S_REGULAR, Part::Variables, Cut::Names),
    ("__DATA", "__bss", macho::S_ZEROFILL, Part::Zeros, Cut::Names),
    ("__DATA", "__common", macho::S_ZEROFILL, Part::Common, Cut::Names),
    ("__DATA", "__thread_vars", macho::S_THREAD_LOCAL_VARIABLES, Part::ThreadVariables, Cut::Every(24)),
    ("__DATA", "__thread_data", macho::S_THREAD_LOCAL_REGULAR, Part::ThreadData, Cut::Names),
    ("__DATA", "__thread_bss", macho::S_THREAD_LOCAL_ZEROFILL, Part::ThreadZeros, Cut::Names),
    ("__DATA", "__mod_init_func", macho::S_MOD_INIT_FUNC_POINTERS, Part::Starts, Cut::Every(8)),
];

/// How to leave the functions, with everything that these two say of themselves: that the first one is for tools, and
/// that an entry of the second is alive when its function is.
const EXITS: (&[u8], &[u8], u32) = (b"__LD", b"__compact_unwind", macho::S_ATTR_DEBUG.0);
const FRAMES: (&[u8], &[u8], u32) = {
    let attributes = macho::S_ATTR_NO_TOC.0 | macho::S_ATTR_STRIP_STATIC_SYMS.0 | macho::S_ATTR_LIVE_SUPPORT.0;
    (b"__TEXT", b"__eh_frame", macho::S_COALESCED.0 as u32 | attributes)
};

/// What a section can say of itself without changing what we do with it: that it has code, and that nobody may take
/// anything out of it.
const ATTRIBUTES: u32 =
    macho::S_ATTR_PURE_INSTRUCTIONS.0 | macho::S_ATTR_SOME_INSTRUCTIONS.0 | macho::S_ATTR_NO_DEAD_STRIP.0;

impl Use {
    /// Nothing if we do not know it.
    pub fn of(section: &Section64<LittleEndian>) -> Option<Self> {
        let (segment, name) = (section.segment_name(), section.name());
        // The metadata of Rust are in one of these.
        if segment == b"__DWARF" || segment == b"__LLVM" {
            return Some(Self::Nothing);
        }
        let flags = section.flags.get(ENDIAN);
        match (segment, name, flags.0) {
            EXITS => return Some(Self::Exits),
            FRAMES => return Some(Self::Frames),
            _ => {}
        }
        let known = PROGRAM.iter().find(|it| (it.0.as_bytes(), it.1.as_bytes(), it.2) == (segment, name, flags.typ()));
        let attributes = flags.0 & macho::SECTION_ATTRIBUTES;
        known.filter(|_| attributes & !ATTRIBUTES == 0).map(|it| Self::Program(it.3, it.4))
    }
}

impl Cut {
    /// How round the address of each piece is, as a power of two, if that goes by its size and not by its section.
    pub fn power(self) -> Option<u8> {
        match self {
            Self::Names | Self::Texts => None,
            Self::Numbers(size) | Self::Every(size) => Some(size.trailing_zeros() as u8),
        }
    }

    /// Whether another piece with the same bytes can take the place of one of these.
    pub fn is_by_content(self) -> bool {
        matches!(self, Self::Texts | Self::Numbers(_))
    }
}

#[cfg(test)]
mod tests {
    use object::{U32, U64};

    use super::*;

    fn section(segment: &str, name: &str, flags: u32) -> Section64<LittleEndian> {
        let padded = |it: &str| std::array::from_fn(|at| it.as_bytes().get(at).copied().unwrap_or_default());
        let zero = U32::new(ENDIAN, 0);
        Section64 {
            sectname: padded(name),
            segname: padded(segment),
            addr: U64::new(ENDIAN, 0),
            size: U64::new(ENDIAN, 0),
            offset: zero,
            align: zero,
            reloff: zero,
            nreloc: zero,
            flags: U32::new(ENDIAN, macho::SectionFlags(flags)),
            reserved1: zero,
            reserved2: zero,
            reserved3: zero,
        }
    }

    #[test]
    fn a_section_is_known_by_its_name_and_its_kind() {
        assert_eq!(Use::of(&section("__TEXT", "__text", 0x8000_0400)), Some(Use::Program(Part::Code, Cut::Names)));
        assert_eq!(
            Use::of(&section("__TEXT", "__literal16", 0xe)),
            Some(Use::Program(Part::Constants, Cut::Numbers(16)))
        );
        assert_eq!(Use::of(&section("__DWARF", "__debug_info", 0x0200_0000)), Some(Use::Nothing));
        assert_eq!(Use::of(&section("__LD", "__compact_unwind", 0x0200_0000)), Some(Use::Exits));
        assert_eq!(Use::of(&section("__TEXT", "__eh_frame", 0x6800_000b)), Some(Use::Frames));
        for (segment, name, flags) in [
            ("__TEXT", "__text", 1),
            ("__DATA", "__text", 0),
            ("__DATA", "__interpose", 0xd),
            ("__DATA", "__mine", 0),
            ("__TEXT", "__eh_frame", 0),
            // An attribute that no compiler gives it.
            ("__TEXT", "__const", 0x4000_0000),
        ] {
            assert_eq!(Use::of(&section(segment, name, flags)), None, "{segment},{name} {flags:#x}");
        }
    }

    #[test]
    fn only_texts_and_numbers_can_take_the_place_of_others() {
        let by_content = PROGRAM.iter().filter(|it| it.4.is_by_content()).map(|it| it.1);
        assert_eq!(by_content.collect::<Vec<_>>(), ["__cstring", "__literal4", "__literal8", "__literal16"]);
    }
}
