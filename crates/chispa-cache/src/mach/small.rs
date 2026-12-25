//! A very small library, as Apple's linker writes them, for the tests that run on any system.

use super::*;

/// A library that gives macros to the compiler.
#[derive(Clone, Copy)]
pub(crate) struct Small<'a> {
    pub code: &'a [u8],
    /// The object that it was made of, and when that was made.
    pub object: (&'a str, u64),
    /// Where it was linked.
    pub place: &'a str,
    /// The byte that its name and its signature are full of.
    pub name: u8,
}

pub(crate) const SMALL: Small<'static> =
    Small { code: b"mov w0, #1; ret", object: ("/w/one/mac.o", 1), place: "/w/one/libmac.dylib", name: 1 };

impl Small<'_> {
    /// What comes out if somebody compiles the same again, later and in another directory.
    pub fn again(self) -> Self {
        Self { object: ("/w/two/mac.with.a.longer.name.o", 2), place: "/w/two/libmac.dylib", name: 2, ..self }
    }

    pub fn write(self) -> Vec<u8> {
        self.pieces().into_iter().flat_map(|(_, bytes)| bytes).collect()
    }

    /// The whole file in order, and whether each piece has something to do with what the library does.
    fn pieces(self) -> Vec<(bool, Vec<u8>)> {
        let place = padded(self.place, 8);
        let strings = padded(&format!("\0{}\0_{MACROS}1__", self.object.0), 16);
        let commands = 2 * 72 + 24 + place.len() + 2 * 24 + 80 + 16;
        let shared = HEADER_SIZE + commands + self.code.len();
        let symbols = shared + 8;
        let others = symbols + 2 * NLIST_SIZE;
        let names = others + 4;
        let signature = names + strings.len();
        let given = self.object.0.len() + 2;
        vec![
            (true, words(&[MAGIC_64 as usize, 0, 0, 6, 7, commands, 0, 0])),
            (true, [words(&[LC_SEGMENT_64 as usize, 72]), padded("__TEXT", 16)].concat()),
            (true, words(&[0, 0, shared, 0, 0, 0, shared, 0, 5, 5, 0, 0])),
            (true, [words(&[LC_SEGMENT_64 as usize, 72]), padded("__LINKEDIT", 16)].concat()),
            (false, words(&[shared, 0, signature + 32 - shared, 0, shared, 0, signature + 32 - shared, 0])),
            (true, words(&[1, 1, 0, 0])),
            (false, [words(&[LC_ID_DYLIB as usize, 24 + place.len(), 24, 1, 0, 0]), place].concat()),
            (true, words(&[LC_UUID as usize, 24])),
            (false, vec![self.name; 16]),
            (true, words(&[LC_SYMTAB as usize, 24])),
            (false, words(&[symbols, 2, names, strings.len()])),
            (true, words(&[LC_DYSYMTAB as usize, 80])),
            (false, words(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, others, 1, 0, 0, 0, 0])),
            (true, words(&[LC_CODE_SIGNATURE as usize, 16])),
            (false, words(&[signature, 32])),
            (true, self.code.to_vec()),
            // The list of what it gives, for whoever loads it.
            (true, b"exports.".to_vec()),
            (false, [symbol(1, N_OSO, self.object.1), symbol(given, GIVEN, 0), words(&[1])].concat()),
            (false, strings),
            (false, vec![self.name; 32]),
        ]
    }
}

fn words(numbers: &[usize]) -> Vec<u8> {
    numbers.iter().flat_map(|it| (*it as u32).to_le_bytes()).collect()
}

/// A text with at least one zero after it, up to a multiple of `size`.
fn padded(text: &str, size: usize) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.resize((text.len() + 1).next_multiple_of(size), 0);
    bytes
}

fn symbol(name: usize, kind: u8, value: u64) -> Vec<u8> {
    [words(&[name]), vec![kind, 1, 0, 0], value.to_le_bytes().to_vec()].concat()
}

/// A file with these bytes.
fn file(bytes: &[u8]) -> File {
    let file = tempfile::tempfile().unwrap();
    file.write_all_at(bytes, 0).unwrap();
    file
}

/// What is in the parts of a file that count when it runs.
pub(super) fn what_runs(file: &File) -> Vec<u8> {
    let parts = parts_that_run(file).unwrap().into_iter();
    parts.flat_map(|it| bytes(file, &(it.start as usize..it.end as usize)).unwrap()).collect()
}

/// The same for a file with these bytes.
fn runs(bytes: &[u8]) -> Vec<u8> {
    what_runs(&file(bytes))
}

#[test]
fn a_library_that_is_made_again_runs_the_same() {
    let (one, again) = (SMALL.write(), SMALL.again().write());
    assert_ne!(one, again);
    assert_eq!(runs(&one), runs(&again));
    let counts = SMALL.pieces().into_iter().filter(|(counts, _)| *counts).flat_map(|(_, bytes)| bytes);
    assert_eq!(runs(&one), counts.collect::<Vec<_>>());
}

/// If one of them stopped counting, two libraries that do something else would look the same.
#[test]
fn every_byte_of_what_a_library_does_counts() {
    let whole = SMALL.write();
    let same = runs(&whole);
    let counts = SMALL.pieces().into_iter().flat_map(|(counts, bytes)| vec![counts; bytes.len()]);
    for (at, counts) in counts.enumerate() {
        for bit in [1, 0x80] {
            let mut other = whole.clone();
            other[at] ^= bit;
            assert!(runs(&other) != same || !counts, "the byte {at} of {}", whole.len());
        }
    }
}

#[test]
fn a_small_library_is_one_of_macros() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("libmac.dylib");
    std::fs::write(&file, SMALL.write()).unwrap();
    assert!(has_macros(&file).unwrap());
    assert_eq!(own_name(&file).unwrap().as_deref(), Some(SMALL.place));
}

/// Anybody can have written the library. Here there would be 100 MB for a file of 100 KB.
#[test]
fn a_long_name_that_thousands_of_symbols_have_does_not_fill_the_memory() {
    let named = |times: usize| {
        let (mut library, name) = (SMALL.write(), padded(&"a".repeat(20_000), 16));
        let symtab = Program::read(&file(&library)).unwrap().unwrap().layout.symtab;
        let symbols = symbol(0, N_OSO, 0).repeat(times);
        let start = library.len();
        library[symtab + 8..symtab + 24].copy_from_slice(&words(&[start, times, start + symbols.len(), name.len()]));
        library.extend([symbols, name].concat());
        Program::read(&file(&library)).unwrap().unwrap().objects().map(|it| it.len())
    };
    assert_eq!(named(1).unwrap(), 1);
    assert!(named(5000).is_err());
}

/// A program that loads some libraries, or one for several kinds of processors where each kind loads its own.
pub(crate) fn loading(kinds: &[&[&str]]) -> Vec<u8> {
    let program = |libraries: &&[&str]| {
        let names = libraries.iter().map(|it| padded(it, 8));
        let command = |name: Vec<u8>| [words(&[0xc, 24 + name.len(), 24, 0, 0, 0]), name].concat();
        let commands: Vec<u8> = names.flat_map(command).collect();
        [words(&[MAGIC_64 as usize, 0, 0, 2, libraries.len(), commands.len(), 0, 0]), commands].concat()
    };
    if let [one] = kinds {
        return program(one);
    }
    let mut file: Vec<u8> = [0xcafe_babe, kinds.len() as u32].iter().flat_map(|it| it.to_be_bytes()).collect();
    let mut start = 4096;
    for kind in kinds {
        let size = program(kind).len() as u32;
        file.extend([0, 0, start, size, 12].iter().flat_map(|it: &u32| it.to_be_bytes()));
        start += size;
    }
    file.resize(4096, 0);
    file.extend(kinds.iter().flat_map(program));
    file
}

#[test]
fn what_a_program_loads_is_known_for_each_kind_of_processor() {
    let loads = |bytes: &[u8]| loads(&file(bytes));
    let all = |bytes: &[u8]| loads(bytes).unwrap().unwrap().into_iter().collect::<Vec<_>>();
    assert_eq!(all(&loading(&[&["/a", "@rpath/b"]])), ["/a", "@rpath/b"]);
    assert_eq!(all(&loading(&[&["/a"], &["/a", "/b"], &["/c"]])), ["/a", "/b", "/c"]);
    assert!(all(&SMALL.write()).is_empty());
    for other in [&b"#!/bin/sh\n"[..], b"", &[b' '; 100]] {
        assert_eq!(loads(other).unwrap(), None);
    }
    // One that has lost its end does not say that it loads less.
    let whole = loading(&[&["/a"], &["/b"]]);
    assert!(loads(&whole[..4096 + 10]).is_err());
    assert!(loads(&whole[..whole.len() - 1]).is_err());
}
