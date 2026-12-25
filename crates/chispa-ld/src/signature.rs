//! The signature, and the identifier of a program.
//!
//! An Apple processor runs nothing without a signature, but it can be one of nobody: only the hash of each page of the
//! file, so that the system sees whether somebody changed it. Apple's linker leaves the same kind.
//!
//! The identifier is made of those hashes. They stand for every byte of the program, so another program has another
//! one, and the same program always has the same. Reports of a crash and debuggers go by it.

use object::macho::{
    self, CsBlobIndex, CsCodeDirectoryV0, CsCodeDirectoryV1, CsCodeDirectoryV2, CsCodeDirectoryV3, CsCodeDirectoryV4,
    CsSuperBlob,
};
use object::{BigEndian, U32, U64, bytes_of};
use sha2::{Digest, Sha256};

/// How many bytes each hash is for.
const PAGE: usize = 4096;

/// The size of a hash.
const HASH: usize = 32;

/// How much there is before the name of the program: the list of parts, with only one, and the start of that one.
const LIST: usize = size_of::<CsSuperBlob>() + size_of::<CsBlobIndex>();
const NAME: usize = size_of::<CsCodeDirectoryV0>()
    + size_of::<CsCodeDirectoryV1>()
    + size_of::<CsCodeDirectoryV2>()
    + size_of::<CsCodeDirectoryV3>()
    + size_of::<CsCodeDirectoryV4>();

/// How much the signature of a file takes.
pub(crate) fn size(file: usize, name: &str) -> usize {
    hashes(name) + file.div_ceil(PAGE) * HASH
}

/// Where the hashes start.
fn hashes(name: &str) -> usize {
    (LIST + NAME + name.len() + 1).next_multiple_of(16)
}

/// Gives a file its identifier, which goes where the commands say, and signs it. The code in it has a size.
pub(crate) fn sign(file: &mut Vec<u8>, identifier: usize, name: &str, code: u32) {
    let limit = file.len();
    let mut pages: Vec<_> = file.chunks(PAGE).map(Sha256::digest).collect();
    // While all of them are taken, the place of the identifier is still zero.
    let all = pages.iter().fold(Sha256::new(), |all, it| all.chain_update(it)).chain_update(name);
    file[identifier..][..16].copy_from_slice(&unique(&all.finalize()));
    // The commands before it always fit in the first page.
    pages[0] = Sha256::digest(&file[..PAGE.min(limit)]);

    let (start, end) = (hashes(name), size(limit, name));
    file.extend(list(end));
    file.extend(directory(end - LIST, start - LIST, limit, code));
    file.extend(name.as_bytes());
    file.resize(limit + start, 0);
    pages.iter().for_each(|it| file.extend_from_slice(it));
}

/// The first bytes of a hash, with the marks of an identifier that was made from something.
fn unique(hash: &[u8]) -> [u8; 16] {
    let mut unique: [u8; 16] = std::array::from_fn(|at| hash[at]);
    unique[6] = unique[6] & 0x0f | 0x30;
    unique[8] = unique[8] & 0x3f | 0x80;
    unique
}

/// The list of parts of a signature with some bytes. There is only one.
fn list(size: usize) -> Vec<u8> {
    let list =
        CsSuperBlob { magic: word(macho::CSMAGIC_EMBEDDED_SIGNATURE as usize), length: word(size), count: word(1) };
    let part = CsBlobIndex { slot: U32::new(BigEndian, macho::CSSLOT_CODEDIRECTORY), offset: word(LIST) };
    [bytes_of(&list), bytes_of(&part)].concat()
}

/// The start of the part with the hashes: its size, where they are and what they are of.
fn directory(size: usize, hashes: usize, file: usize, code: u32) -> Vec<u8> {
    let zero = word(0);
    let start = CsCodeDirectoryV0 {
        magic: word(macho::CSMAGIC_CODEDIRECTORY as usize),
        length: word(size),
        version: U32::new(BigEndian, macho::CS_SUPPORTSEXECSEG),
        flags: U32::new(BigEndian, macho::CS_ADHOC | macho::CS_LINKER_SIGNED),
        hash_offset: word(hashes),
        ident_offset: word(NAME),
        n_special_slots: zero,
        n_code_slots: word(file.div_ceil(PAGE)),
        code_limit: word(file),
        hash_size: HASH as u8,
        hash_type: macho::CS_HASHTYPE_SHA256,
        platform: 0,
        page_size: PAGE.ilog2() as u8,
        spare2: zero,
    };
    let end = CsCodeDirectoryV4 {
        exec_seg_base: U64::new(BigEndian, 0),
        exec_seg_limit: U64::new(BigEndian, code.into()),
        exec_seg_flags: U64::new(BigEndian, macho::CS_EXECSEG_MAIN_BINARY),
    };
    // What newer versions added in the middle is not for us.
    let middle = size_of::<CsCodeDirectoryV1>() + size_of::<CsCodeDirectoryV2>() + size_of::<CsCodeDirectoryV3>();
    [bytes_of(&start), &vec![0; middle], bytes_of(&end)].concat()
}

/// A number, with the big end first as all of them are here.
fn word(number: usize) -> U32<BigEndian> {
    U32::new(BigEndian, number as u32)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const PLACE: usize = 40;

    fn signed(file: &[u8], name: &str) -> Vec<u8> {
        let mut file = file.to_vec();
        let size = size(file.len(), name);
        let before = file.len();
        sign(&mut file, PLACE, name, 100);
        assert_eq!(file.len(), before + size);
        file
    }

    #[test]
    fn any_byte_and_the_name_change_the_identifier() {
        let file = vec![0; 2 * PAGE + 100];
        let unique = |file: &[u8], name: &str| signed(file, name)[PLACE..PLACE + 16].to_vec();
        assert_eq!(unique(&file, "a"), unique(&file, "a"), "the same is always the same");
        let mut all = HashSet::from([unique(&file, "a"), unique(&file, "b")]);
        let places: Vec<_> = (0..file.len()).step_by(61).filter(|it| !(PLACE..PLACE + 16).contains(it)).collect();
        for place in &places {
            let mut other = file.clone();
            other[*place] = 1;
            all.insert(unique(&other, "a"));
        }
        assert_eq!(all.len(), places.len() + 2);
    }

    #[test]
    fn each_page_has_its_hash() {
        let file: Vec<_> = (0..PAGE * 2 + 5).map(|it| it as u8).collect();
        let signed = signed(&file, "program");
        let start = file.len() + hashes("program");
        for (at, page) in signed[..file.len()].chunks(PAGE).enumerate() {
            assert_eq!(signed[start + at * HASH..][..HASH], Sha256::digest(page)[..], "page {at}");
        }
    }
}
