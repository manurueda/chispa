//! The parts of a program, which the file calls sections: what is of the same kind goes together.

use object::macho::{self, SectionFlags, SectionType};

/// Where a program starts in memory. What comes before is left alone, so that a wrong pointer stops it.
pub(crate) const BASE: u64 = 1 << 32;

/// What the system maps at once.
pub(crate) const PAGE: u32 = 0x4000;

/// One for each section that a program can have, in the order in which they are in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// Functions.
    Code,
    /// Jumps to functions of other images.
    Stubs,
    /// What each function has to clean up when it ends too soon.
    Cleanups,
    Texts,
    /// What nobody changes, not even the loader.
    Constants,
    /// How to leave each function, in short.
    Unwinding,
    /// How to leave the functions for which that is not enough.
    Frames,
    /// Constants with addresses, which the loader adjusts.
    Addresses,
    /// The functions that run before `main`.
    Starts,
    /// The addresses of things of other images.
    Slots,
    Variables,
    /// How each thread finds its own variables.
    ThreadVariables,
    /// What the variables of a new thread are at first. Those that are zero come right after the others.
    ThreadData,
    ThreadZeros,
    /// Variables that are zero at first take no room in the file. Those that several files know are apart.
    Common,
    Zeros,
}

/// What the system maps with the same permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Segment {
    Text,
    Constants,
    Data,
}

/// Where each part goes, and what the file says of it.
const DESCRIPTIONS: [(Part, Segment, &str, SectionType, u32); Part::COUNT] = {
    const CODE: u32 = macho::S_ATTR_PURE_INSTRUCTIONS.0 | macho::S_ATTR_SOME_INSTRUCTIONS.0;
    const FRAMES: u32 = macho::S_ATTR_NO_TOC.0 | macho::S_ATTR_STRIP_STATIC_SYMS.0 | macho::S_ATTR_LIVE_SUPPORT.0;
    [
        (Part::Code, Segment::Text, "__text", macho::S_REGULAR, CODE),
        (Part::Stubs, Segment::Text, "__stubs", macho::S_SYMBOL_STUBS, CODE),
        (Part::Cleanups, Segment::Text, "__gcc_except_tab", macho::S_REGULAR, 0),
        (Part::Texts, Segment::Text, "__cstring", macho::S_CSTRING_LITERALS, 0),
        (Part::Constants, Segment::Text, "__const", macho::S_REGULAR, 0),
        (Part::Unwinding, Segment::Text, "__unwind_info", macho::S_REGULAR, 0),
        (Part::Frames, Segment::Text, "__eh_frame", macho::S_COALESCED, FRAMES),
        (Part::Addresses, Segment::Constants, "__const", macho::S_REGULAR, 0),
        (Part::Starts, Segment::Constants, "__mod_init_func", macho::S_MOD_INIT_FUNC_POINTERS, 0),
        (Part::Slots, Segment::Constants, "__got", macho::S_NON_LAZY_SYMBOL_POINTERS, 0),
        (Part::Variables, Segment::Data, "__data", macho::S_REGULAR, 0),
        (Part::ThreadVariables, Segment::Data, "__thread_vars", macho::S_THREAD_LOCAL_VARIABLES, 0),
        (Part::ThreadData, Segment::Data, "__thread_data", macho::S_THREAD_LOCAL_REGULAR, 0),
        (Part::ThreadZeros, Segment::Data, "__thread_bss", macho::S_THREAD_LOCAL_ZEROFILL, 0),
        (Part::Common, Segment::Data, "__common", macho::S_ZEROFILL, 0),
        (Part::Zeros, Segment::Data, "__bss", macho::S_ZEROFILL, 0),
    ]
};

impl Part {
    pub const COUNT: usize = 16;

    /// All of them, in order.
    pub fn all() -> impl DoubleEndedIterator<Item = Self> + Clone {
        DESCRIPTIONS.iter().map(|it| it.0)
    }

    pub fn segment(self) -> Segment {
        DESCRIPTIONS[self as usize].1
    }

    pub fn name(self) -> &'static str {
        DESCRIPTIONS[self as usize].2
    }

    pub fn flags(self) -> SectionFlags {
        let (_, _, _, kind, attributes) = DESCRIPTIONS[self as usize];
        SectionFlags(attributes).with_type(kind)
    }

    /// Whether it takes memory and no room in the file.
    pub fn is_zeros(self) -> bool {
        matches!(self, Self::ThreadZeros | Self::Common | Self::Zeros)
    }

    /// Whether the loader can write an address there.
    pub fn takes_addresses(self) -> bool {
        self.segment() != Segment::Text && !self.is_zeros()
    }
}

impl Segment {
    pub const ALL: [Self; 3] = [Self::Text, Self::Constants, Self::Data];

    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "__TEXT",
            Self::Constants => "__DATA_CONST",
            Self::Data => "__DATA",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_has_its_own_description() {
        for (at, part) in Part::all().enumerate() {
            assert_eq!(part as usize, at, "{part:?}");
        }
        assert_eq!(Part::all().count(), Part::COUNT);
    }

    #[test]
    fn segments_come_one_after_another() {
        let segments: Vec<_> = Part::all().map(|it| it.segment() as usize).collect();
        assert!(segments.is_sorted());
        let zeros: Vec<_> = Part::all().map(Part::is_zeros).collect();
        assert!(zeros.is_sorted(), "what takes no room in the file is at the end");
    }
}
