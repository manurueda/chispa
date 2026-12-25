//! A number for each name or content, so that looking for one of them does not read it again and again.
//!
//! Names of Rust have a hundred letters or more, most of them the same as in the next one, and a link asks for some
//! thousands. The hash of the standard library is made for names that an enemy chooses, and takes several times longer.
//! Here whoever finds the same number compares the names too, so a bad number costs time and nothing else.

use std::hash::{BuildHasherDefault, Hasher};

/// The number of some bytes.
pub(crate) fn number(bytes: &[u8]) -> u64 {
    // Any odd number with many bits will do. This one is the golden ratio.
    const MIX: u64 = 0x9e37_79b9_7f4a_7c15;
    let (words, rest) = bytes.as_chunks::<8>();
    let mut last = [0; 8];
    last[..rest.len()].copy_from_slice(rest);
    let add = |sum: u64, word: &[u8; 8]| (sum.rotate_left(23) ^ u64::from_le_bytes(*word)).wrapping_mul(MIX);
    let sum = words.iter().chain([&last]).fold(bytes.len() as u64, add);
    // A product has its best bits at the top, and maps look at the lowest ones too.
    sum ^ sum >> 32
}

/// A map from numbers that are mixed already.
pub(crate) type Map<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Same>>;

/// Takes a number as it is.
#[derive(Default)]
pub(crate) struct Same(u64);

impl Hasher for Same {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, _: &[u8]) {
        unreachable!("only numbers are keys");
    }

    fn write_u64(&mut self, number: u64) {
        self.0 = number;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn names_that_are_almost_the_same_have_other_numbers() {
        let name = |it: u32| format!("__RNvMs_NtCs1234_4core3fmt{it}9Formatter");
        let numbers: HashSet<_> = (0..100_000).map(|it| number(name(it).as_bytes())).collect();
        assert_eq!(numbers.len(), 100_000);
        // The lowest bits choose the place in a map.
        let low: HashSet<_> = numbers.iter().map(|it| it & 0xffff).collect();
        assert!(low.len() > 45_000, "{} of 65536 places, and by chance they would be 51000", low.len());
    }

    #[test]
    fn zeros_at_the_end_count() {
        let numbers: HashSet<_> = (0..40).map(|it| number(&vec![0; it])).collect();
        assert_eq!(numbers.len(), 40);
    }
}
