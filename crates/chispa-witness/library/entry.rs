//! How we get into a program that somebody is about to start. The library needs this for what its program starts,
//! and `Witness::enter` for the first one.

/// The variable that the system reads to load us.
pub const INSERTED: &str = "DYLD_INSERT_LIBRARIES";

/// The variable that says which number the process has in the log, and after a colon, where the log is. The system
/// takes away the variables that start like this when it takes away the other one, so a program that we cannot see
/// never sees ours.
pub const LOG: &str = "DYLD_CHISPA_WITNESS";

/// The same for a compiler, whose macros are all that somebody wants to see. If another program gets it, such as the
/// one that chooses a compiler, it passes it on to those that it starts.
pub const LOG_OF_MACROS: &str = "DYLD_CHISPA_MACROS";

/// What is in the file of a program.
#[allow(clippy::large_enum_variant)] // Nobody can ask for memory where this is used.
pub enum Kind {
    /// The system lets us in.
    Open,
    /// It does not, or our library is not for that processor. Then the system would stop the program.
    Closed,
    /// A text for another program, which is this one. It ends with a zero.
    Script([u8; LONGEST_SCRIPT_LINE]),
}

/// The system does not read more than this of the first line of a script.
pub const LONGEST_SCRIPT_LINE: usize = 512;

/// Says what kind of program there is in a file. `read` fills as much as it can from a place of the file, and says
/// how much that is.
pub fn kind(read: &dyn Fn(u64, &mut [u8]) -> usize) -> Kind {
    let mut start = [0; 512];
    let size = read(0, &mut start);
    match start.get(..size).unwrap_or_default() {
        [b'#', b'!', line @ ..] => Kind::Script(interpreter(line)),
        [0xcf, 0xfa, 0xed, 0xfe, ..] => one_processor(read, 0),
        [0xca, 0xfe, 0xba, 0xbe, rest @ ..] => several_processors(read, rest),
        _ => Kind::Closed,
    }
}

fn interpreter(line: &[u8]) -> [u8; LONGEST_SCRIPT_LINE] {
    let mut path = [0; LONGEST_SCRIPT_LINE];
    let is_space = |it: &u8| matches!(it, b' ' | b'\t');
    let words = line.iter().skip_while(|it| is_space(it)).take_while(|it| !is_space(it) && !matches!(it, b'\n' | 0));
    for (to, from) in path.iter_mut().zip(words) {
        *to = *from;
    }
    path
}

/// The number of the processors that we know.
pub const ARM: u32 = 0x100_000c;
/// Programs of the system are for a variant of the processor that nobody else can use.
const ONLY_FOR_THE_SYSTEM: u32 = 2;

fn number(bytes: &[u8], at: usize) -> Option<[u8; 4]> {
    bytes.get(at..)?.first_chunk().copied()
}

/// A file with the same program for several processors.
fn several_processors(read: &dyn Fn(u64, &mut [u8]) -> usize, list: &[u8]) -> Kind {
    const SIZE_OF_EACH: usize = 20;
    let count = number(list, 0).map_or(0, u32::from_be_bytes) as usize;
    let mut ours = None;
    for one in list.get(4..).unwrap_or_default().as_chunks::<SIZE_OF_EACH>().0.iter().take(count) {
        let get = |at| number(one, at).map_or(0, u32::from_be_bytes);
        match (get(0), get(4) & 0xff_ffff) {
            (ARM, ONLY_FOR_THE_SYSTEM..) => return Kind::Closed,
            (ARM, _) => ours = Some(get(8)),
            _ => {}
        }
    }
    ours.map_or(Kind::Closed, |place| one_processor(read, u64::from(place)))
}

fn one_processor(read: &dyn Fn(u64, &mut [u8]) -> usize, start: u64) -> Kind {
    const SIZE_OF_HEADER: u64 = 32;
    const SIGNATURE: u32 = 0x1d;
    let mut part = Part { read, from: start, bytes: [0; _], size: 0 };
    let mut get = |at| part.number(start + at).map(u32::from_le_bytes);
    if get(4) != Some(ARM) || get(8).is_none_or(|it| it & 0xff_ffff >= ONLY_FOR_THE_SYSTEM) {
        return Kind::Closed;
    }
    let mut at = SIZE_OF_HEADER;
    for _ in 0..get(16).unwrap_or(0) {
        let (Some(kind), Some(size @ 8..)) = (get(at), get(at + 4)) else { return Kind::Closed };
        if kind == SIGNATURE {
            let is_open = get(at + 8).is_some_and(|it| lets_libraries_in(read, start + u64::from(it)));
            return if is_open { Kind::Open } else { Kind::Closed };
        }
        at += u64::from(size);
    }
    // The system does not start programs without a signature.
    Kind::Closed
}

/// A piece of a file, which moves when somebody asks for what comes later. It is small, because the stack of a thread
/// can be small too.
struct Part<'a> {
    read: &'a dyn Fn(u64, &mut [u8]) -> usize,
    from: u64,
    bytes: [u8; 4096],
    size: usize,
}

impl Part<'_> {
    fn number(&mut self, at: u64) -> Option<[u8; 4]> {
        let is_here = at >= self.from && at + 4 <= self.from + self.size as u64;
        if !is_here {
            self.from = at;
            self.size = (self.read)(at, &mut self.bytes);
        }
        number(self.bytes.get(..self.size)?, (at - self.from) as usize)
    }
}

/// Whether the signature of a program says nothing against the libraries of others.
fn lets_libraries_in(read: &dyn Fn(u64, &mut [u8]) -> usize, signature: u64) -> bool {
    const LIST: u32 = 0xfade_0cc0;
    const DIRECTORY: u32 = 0xfade_0c02;
    /// Variables like ours are taken away, only libraries of the same people are let in, or both.
    const AGAINST: u32 = 0x800 | 0x2000 | 0x1_0000;
    let mut start = [0; 512];
    let size = read(signature, &mut start);
    let start = start.get(..size).unwrap_or_default();
    let get = |at| number(start, at).map(u32::from_be_bytes);
    // The directory is always the first of the list.
    let Some(directory) = get(16).filter(|_| get(0) == Some(LIST)) else { return false };
    let directory = directory as usize;
    get(directory) == Some(DIRECTORY) && get(directory + 12).is_some_and(|it| it & AGAINST == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTEL: u32 = 0x100_0007;

    /// A program that only has what we look at.
    fn program(processor: u32, variant: u32, flags: u32) -> Vec<u8> {
        const FIRST: [u32; 2] = [0x19, 72];
        let header = [0xfeed_facf, processor, variant, 2, 2, 88, 0, 0];
        let rest = [0; FIRST[1] as usize / 4 - FIRST.len()];
        let signature = [0x1d, 16, 200, 100];
        let mut all: Vec<u8> =
            [&header[..], &FIRST, &rest, &signature].concat().iter().flat_map(|it| it.to_le_bytes()).collect();
        all.resize(200, 0);
        // A list with one thing, which is a directory, and where it is.
        let list = [0xfade_0cc0, 100, 1, 0, 24, 0, 0xfade_0c02, 76, 0x2_0400, flags];
        all.extend(list.iter().flat_map(|it: &u32| it.to_be_bytes()));
        all
    }

    /// The same program for several processors.
    fn several(all: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
        const EACH: usize = 1024;
        let mut list = vec![0xcafe_babe, all.len() as u32];
        for (place, (processor, variant, bytes)) in all.iter().enumerate() {
            list.extend([*processor, *variant, ((place + 1) * EACH) as u32, bytes.len() as u32, 10]);
        }
        let mut file: Vec<u8> = list.iter().flat_map(|it| it.to_be_bytes()).collect();
        for (_, _, bytes) in all {
            file.resize(file.len().next_multiple_of(EACH), 0);
            file.extend(bytes);
        }
        file
    }

    fn kind_of(file: &[u8]) -> Kind {
        kind(&|place, bytes| {
            let rest = file.get(place as usize..).unwrap_or_default();
            let size = rest.len().min(bytes.len());
            bytes[..size].copy_from_slice(&rest[..size]);
            size
        })
    }

    fn is_open(file: &[u8]) -> bool {
        matches!(kind_of(file), Kind::Open)
    }

    #[test]
    fn the_signature_says_whether_we_can_go_in() {
        const BY_THE_LINKER: u32 = 0x2_0002;
        for (flags, expected) in [(0, true), (BY_THE_LINKER, true), (0x800, false), (0x2000, false), (0x1_0000, false)]
        {
            assert_eq!(is_open(&program(ARM, 0, flags)), expected, "{flags:x}");
        }
    }

    #[test]
    fn a_program_for_another_processor_is_closed() {
        assert!(!is_open(&program(INTEL, 3, 0)));
        assert!(!is_open(&program(ARM, 2, 0)));
        assert!(!is_open(&program(ARM, 0x8000_0002, 0)));
    }

    #[test]
    fn a_program_for_several_processors_is_the_one_that_the_system_takes() {
        let (intel, arm, system) = (program(INTEL, 3, 0), program(ARM, 0, 0), program(ARM, 2, 0));
        assert!(is_open(&several(&[(INTEL, 3, intel.clone()), (ARM, 0, arm.clone())])));
        assert!(!is_open(&several(&[(ARM, 0, arm), (ARM, 0x8000_0002, system)])));
        assert!(!is_open(&several(&[(INTEL, 3, intel)])));
        assert!(!is_open(&several(&[(INTEL, 3, program(ARM, 0, 0)), (ARM, 0, program(ARM, 0, 0x800))])));
    }

    #[test]
    fn what_is_cut_or_makes_no_sense_is_closed() {
        let whole = program(ARM, 0, 0);
        for size in 0..whole.len() {
            assert!(!is_open(&whole[..size]), "{size}");
        }
        // A command without a size would go on for ever.
        let mut stuck = whole;
        stuck[36] = 0;
        assert!(!is_open(&stuck));
        assert!(!is_open(b"hello"));
    }

    #[test]
    fn a_script_says_who_runs_it() {
        for (script, expected) in [
            ("#!/bin/sh\necho", "/bin/sh"),
            ("#!/usr/bin/env bash\n", "/usr/bin/env"),
            ("#! \t/bin/sh -e", "/bin/sh"),
            ("#!", ""),
            ("#!\n/bin/sh", ""),
        ] {
            let Kind::Script(path) = kind_of(script.as_bytes()) else { panic!("{script}") };
            assert_eq!(path.split(|it| *it == 0).next().unwrap(), expected.as_bytes(), "{script}");
        }
    }
}
