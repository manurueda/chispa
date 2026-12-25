//! Programs for the tests, and ways to break them.

use object::LittleEndian;
use object::macho::{
    LC_ID_DYLIB, LC_LOAD_DYLINKER, LC_SEGMENT_64, LC_SYMTAB, LoadCommandType, MH_DYLIB, Nlist64, Section64,
    SegmentCommand64,
};

use crate::image::{Image, Section};
use crate::signature::Signature;
use crate::symbols::{Symbol, Symbols};
use crate::{Objects, Report, Rule};

/// The two small real programs of `tests/files`, whose README says what they have inside.
pub const MACOS_11: &[u8] = include_bytes!("../tests/files/macos-11");
pub const MACOS_12: &[u8] = include_bytes!("../tests/files/macos-12");

/// The only object file of both, with its time.
struct Object;

impl Objects for Object {
    fn times(&mut self, path: &[u8]) -> Vec<u64> {
        if path == b"everything.o" { vec![0x6b2c_4105] } else { Vec::new() }
    }
}

/// Checks a program, with its object file at hand.
pub fn check(program: &[u8]) -> Report {
    crate::check(program, &mut Object)
}

/// A copy of a program, to break it.
#[derive(Clone)]
pub struct Sample(pub Vec<u8>);

impl Sample {
    pub fn new(program: &[u8]) -> Self {
        Self(program.to_vec())
    }

    /// The newer one as a library. What was the path of the loader is its name now.
    pub fn library() -> Self {
        let mut sample = Self::new(MACOS_12);
        sample.set(12, MH_DYLIB.0);
        sample.set(sample.command(LC_LOAD_DYLINKER), LC_ID_DYLIB.0);
        sample
    }

    fn image(&self) -> Image<'_> {
        Image::read(&self.0).unwrap_or_else(|report| panic!("a sample that cannot be read: {report:?}"))
    }

    /// Where the first command of a kind is.
    pub fn command(&self, kind: LoadCommandType) -> usize {
        self.image().commands.iter().find(|it| it.cmd() == kind).expect("no such command").offset() as usize
    }

    /// Where the command of a segment is.
    pub fn segment(&self, name: &str) -> usize {
        let image = self.image();
        let mut segments = image.commands.iter().filter(|it| it.cmd() == LC_SEGMENT_64);
        let place = image.segments.iter().position(|it| it.name == name).expect("no such segment");
        segments.nth(place).unwrap().offset() as usize
    }

    /// Where the header of a section is.
    pub fn section(&self, segment: &str, name: &str) -> usize {
        let image = self.image();
        let of_segment = |it: &&Section| image.segments[it.segment].name == segment;
        let place = image.sections.iter().filter(of_segment).position(|it| it.name == name).expect("no such section");
        self.segment(segment)
            + size_of::<SegmentCommand64<LittleEndian>>()
            + place * size_of::<Section64<LittleEndian>>()
    }

    /// Where the content of a section is.
    pub fn section_content(&self, segment: &str, name: &str) -> usize {
        self.image().section(segment, name).expect("no such section").offset as usize
    }

    /// Where the entry of a symbol is in its table. The debug map has entries with the same names: not those.
    pub fn symbol(&self, name: &str) -> usize {
        let image = self.image();
        let is_it = |it: &Symbol| it.name == name.as_bytes() && !it.flags.is_stab();
        let place = Symbols::read(&image).all.iter().position(is_it).expect("no such symbol");
        self.get(self.command(LC_SYMTAB) + 8) as usize + place * size_of::<Nlist64<LittleEndian>>()
    }

    /// The name of the symbol whose entry is at a place of its table.
    pub fn name(&self, entry: usize) -> &[u8] {
        let name = &self.0[(self.get(self.command(LC_SYMTAB) + 16) + self.get(entry)) as usize..];
        &name[..name.iter().position(|it| *it == 0).unwrap()]
    }

    /// The names of the sections of a segment.
    pub fn sections_of(&self, segment: &str) -> Vec<String> {
        let image = self.image();
        let of_segment = |it: &&Section| image.segments[it.segment].name == segment;
        image.sections.iter().filter(of_segment).map(|it| it.name.to_string()).collect()
    }

    /// Reads four bytes.
    pub fn get(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.0[at..at + 4].try_into().unwrap())
    }

    /// Changes four bytes.
    pub fn set(&mut self, at: usize, value: u32) {
        self.0[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Adds a command after the others. There is room for 32 bytes.
    pub fn add(&mut self, command: &[u32]) {
        let (count, size) = (self.get(16), self.get(20));
        for (place, value) in command.iter().enumerate() {
            self.set(32 + size as usize + 4 * place, *value);
        }
        self.set(16, count + 1);
        self.set(20, size + 4 * command.len() as u32);
    }

    /// Changes one bit.
    pub fn flip(&mut self, at: usize) {
        self.0[at] ^= 1;
    }

    /// Signs it again, as whoever changes a program has to do. If it is too damaged for that, it stays as it is.
    pub fn sign(&mut self) {
        if let Some((place, hashes)) = self.hashes() {
            self.0[place..place + hashes.len()].copy_from_slice(&hashes);
        }
    }

    /// The hash of each page, and where all of them go in the file.
    fn hashes(&self) -> Option<(usize, Vec<u8>)> {
        let image = Image::read(&self.0).ok()?;
        let signature = Signature::read(&image).ok()?;
        let pages = self.0.get(..signature.start as usize)?.chunks(signature.page_size());
        let hashes = pages.filter_map(|it| signature.hash(it)).flatten().collect();
        let place = signature.hashes.code_hash(0).ok()?.as_ptr() as usize - self.0.as_ptr() as usize;
        Some((place, hashes))
    }

    /// The rules that it breaks, once signed again.
    pub fn broken(&self) -> Vec<Rule> {
        self.signed().broken.into_iter().map(|it| it.rule).collect()
    }

    /// The rules that could not be checked, once signed again.
    pub fn not_checked(&self) -> Vec<Rule> {
        self.signed().not_checked.into_iter().map(|it| it.rule).collect()
    }

    /// What there is to say of it, once signed again.
    fn signed(&self) -> Report {
        let mut signed = self.clone();
        signed.sign();
        check(&signed.0)
    }
}

/// Breaks a copy of a program and expects exactly one rule to complain.
#[track_caller]
pub fn breaks(program: &[u8], rule: Rule, damage: impl FnOnce(&mut Sample)) {
    let mut sample = Sample::new(program);
    damage(&mut sample);
    assert_ne!(sample.0, program, "nothing changed for {rule}");
    assert_eq!(sample.broken(), [rule], "{:?}", sample.signed());
}
