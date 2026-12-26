//! The signature that the linker gives to a program, which says nothing about who made it. Without one,
//! macOS does not run it on Apple silicon.
//!
//! It is one table with a hash of every page. Numbers go the other way round than in the rest of the file.
//!
//! Adapted from mr boxington: see the README and the LICENSE next to this file.

use std::collections::BTreeSet;
use std::io;
use std::ops::Range;

use crate::sys::sha256;

const EMBEDDED_SIGNATURE: u32 = 0xfade_0cc0;
const CODE_DIRECTORY: u32 = 0xfade_0c02;
/// The flag of a signature that a linker made.
const LINKER_SIGNED: u32 = 0x2_0000;
const SHA256: u8 = 2;
/// The versions that have nothing that we do not know.
const VERSIONS: std::ops::RangeInclusive<u32> = 0x2_0100..=0x2_0400;
/// What comes before the table: what it is, its size, how many there are in it, which one, and where it is.
const BEFORE: usize = 20;

pub(super) struct Signature {
    /// The table up to its first hash.
    header: Vec<u8>,
    hashes: Vec<[u8; 32]>,
    pub page_size: usize,
}

impl Signature {
    /// Understands the signature of a program that is `limit` bytes long without it. Nothing if it is not
    /// exactly what a linker writes, because then it is somebody's.
    pub fn read(signature: &[u8], limit: usize) -> Option<Self> {
        let start = number(signature, 16)? as usize;
        let table = signature.get(start..start.checked_add(number(signature, start.checked_add(4)?)? as usize)?)?;
        let version = number(table, 8)?;
        let (first, count) = (number(table, 16)? as usize, number(table, 28)? as usize);
        let bits = *table.get(39)?;
        let is_of_a_linker = number(signature, 0)? == EMBEDDED_SIGNATURE
            && number(signature, 8)? == 1
            && number(signature, 12)? == 0
            && number(table, 0)? == CODE_DIRECTORY
            && VERSIONS.contains(&version)
            && number(table, 12)? & LINKER_SIGNED != 0
            // Hashes of other things than pages.
            && number(table, 24)? == 0
            && number(table, 32)? as usize == limit
            && table.get(36..38)? == [32, SHA256]
            && (12..=16).contains(&bits)
            // Only some of the pages, or a program larger than these numbers.
            && number(table, 44)? == 0
            && (version < 0x2_0300 || table.get(56..64)? == [0; 8]);
        if !is_of_a_linker {
            return None;
        }
        let page_size = 1 << bits;
        // The hashes come after all that we have just read.
        if count != limit.div_ceil(page_size) || first < 48 {
            return None;
        }
        let hashes = table.get(first..first.checked_add(count.checked_mul(32)?)?)?;
        Some(Self { header: table[..first].into(), hashes: hashes.as_chunks().0.into(), page_size })
    }

    /// How long the signature of a program of this length is.
    pub fn size(&self, limit: usize) -> usize {
        (BEFORE + self.header.len() + limit.div_ceil(self.page_size) * 32).next_multiple_of(16)
    }

    /// Signs a program again, now that some of its pages have changed and it has another length.
    pub fn seal(
        &self,
        limit: usize,
        changed: &BTreeSet<usize>,
        read: impl Fn(Range<usize>) -> io::Result<Vec<u8>>,
    ) -> io::Result<Vec<u8>> {
        let mut table = self.header.clone();
        let count = limit.div_ceil(self.page_size);
        for page in 0..count {
            let hash = match self.hashes.get(page).filter(|_| !changed.contains(&page)) {
                Some(hash) => *hash,
                None => {
                    let start = page * self.page_size;
                    sha256(&read(start..limit.min(start + self.page_size))?)
                }
            };
            table.extend_from_slice(&hash);
        }
        let length = table.len();
        for (at, value) in [(4, length), (28, count), (32, limit)] {
            table[at..at + 4].copy_from_slice(&(value as u32).to_be_bytes());
        }
        let before = [EMBEDDED_SIGNATURE, (BEFORE + length) as u32, 1, 0, BEFORE as u32];
        let mut signature: Vec<u8> = before.iter().flat_map(|it| it.to_be_bytes()).collect();
        signature.extend_from_slice(&table);
        signature.resize(self.size(limit), 0);
        Ok(signature)
    }
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*bytes.get(at..)?.first_chunk()?))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    /// What a linker writes for a program of three small pages.
    #[test]
    fn a_damaged_signature_breaks_nothing() {
        const LIMIT: usize = 3 * 4096;
        let numbers = [CODE_DIRECTORY, 48 + 96, 0x2_0100, LINKER_SIGNED, 48, 40, 0, 3, LIMIT as u32, 0x2002_000c, 0, 0];
        let table = numbers.iter().flat_map(|it| it.to_be_bytes()).chain([7; 96]);
        let before = [EMBEDDED_SIGNATURE, 20 + 48 + 96, 1, 0, 20];
        let whole: Vec<u8> = before.iter().flat_map(|it| it.to_be_bytes()).chain(table).collect();
        assert!(Signature::read(&whole, LIMIT).is_some());
        read_damaged(&[whole], |bytes| {
            let Some(signature) = Signature::read(bytes, LIMIT) else { return };
            for limit in [LIMIT, LIMIT + 5000] {
                let sealed = signature.seal(limit, &[0].into(), |it| Ok(vec![1; it.len()])).unwrap();
                assert_eq!(sealed.len(), signature.size(limit));
            }
        });
    }
}
