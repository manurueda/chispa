//! Files that say something short about each of many names.
//!
//! There are tens of thousands of names, each of a hundred letters or more, and every link asks for some thousands of
//! them. So only a number that stands for each one is kept.
//!
//! A file is made by one process and believed by many others, for weeks. So it says by itself whether it is whole.

use std::hash::{DefaultHasher, Hasher};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The number that stands for a name. It is written in files, so whoever reads them has to count like this too
/// ([`method`]).
pub(crate) fn number(name: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(name.as_bytes());
    hasher.finish()
}

/// Something that changes if the standard library counts in another way some day.
pub(crate) fn method() -> String {
    format!("{:x}", number("how we count"))
}

/// A value for each name, sorted by the numbers of the names.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Table(Vec<(u64, u64)>);

impl Table {
    pub fn get(&self, name: &str) -> Option<u64> {
        let place = self.0.binary_search_by_key(&number(name), |(it, _)| *it).ok()?;
        Some(self.0[place].1)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The content of a file with all of it, and something else that is not about each name.
    pub fn write(&self, about: &impl Serialize) -> serde_json::Result<Vec<u8>> {
        let mut rest = serde_json::to_vec(about)?;
        rest.push(b'\n');
        rest.extend(self.0.iter().flat_map(|(number, value)| [number.to_le_bytes(), value.to_le_bytes()]).flatten());
        let mut file = blake3::hash(&rest).to_hex().as_bytes().to_vec();
        file.push(b'\n');
        file.extend(rest);
        Ok(file)
    }

    /// What was written in a file. Nothing if it is not as it was.
    pub fn read<T: DeserializeOwned>(file: &[u8]) -> Option<(T, Self)> {
        let line = |file: &[u8]| file.iter().position(|it| *it == b'\n');
        let (digest, rest) = file.split_at_checked(line(file)?)?;
        let rest = &rest[1..];
        if blake3::hash(rest).to_hex().as_bytes() != digest {
            return None;
        }
        let (about, pairs) = rest.split_at_checked(line(rest)?)?;
        let (pairs, []) = pairs[1..].as_chunks::<16>() else { return None };
        let half = |it: &[u8]| u64::from_le_bytes(it.try_into().unwrap_or_default());
        let pairs = pairs.iter().map(|it| (half(&it[..8]), half(&it[8..])));
        Some((serde_json::from_slice(about).ok()?, Self(pairs.collect())))
    }
}

/// From the numbers of the names. If one is there several times, its largest value is the one that counts.
impl FromIterator<(u64, u64)> for Table {
    fn from_iter<I: IntoIterator<Item = (u64, u64)>>(pairs: I) -> Self {
        let mut pairs: Vec<_> = pairs.into_iter().collect();
        pairs.sort_unstable_by(|a, b| b.cmp(a));
        pairs.dedup_by_key(|(number, _)| *number);
        pairs.reverse();
        Self(pairs)
    }
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    fn table() -> Table {
        ["one", "two", "three", "two"].into_iter().zip([1, 5, 3, 2]).map(|(name, it)| (number(name), it)).collect()
    }

    #[test]
    fn it_says_the_largest_value_of_each_name() {
        let table = table();
        assert_eq!(["one", "two", "three", "four"].map(|it| table.get(it)), [Some(1), Some(5), Some(3), None]);
        assert_eq!(table.len(), 3);
    }

    #[test]
    fn it_comes_back_from_a_file_as_it_was() {
        let file = table().write(&["about", "it"]).unwrap();
        assert_eq!(Table::read(&file), Some((["about".to_owned(), "it".to_owned()], table())));
    }

    #[test]
    fn a_damaged_file_says_nothing_or_what_it_can_whatever_its_hash() {
        read_damaged(&[table().write(&["about", "it"]).unwrap()], |file| {
            let after = file.iter().position(|it| *it == b'\n').map_or(file, |it| &file[it + 1..]);
            let sealed = [blake3::hash(after).to_hex().as_bytes(), b"\n", after].concat();
            if let Some((_, table)) = Table::read::<Vec<String>>(&sealed) {
                _ = (table.get("one"), table.len());
            }
        });
    }

    #[test]
    fn a_file_that_is_not_whole_says_nothing() {
        let file = table().write(&1).unwrap();
        assert!(Table::read::<u8>(&file).is_some());
        for at in 0..file.len() {
            assert!(Table::read::<u8>(&file[..at]).is_none(), "{at}");
            let mut other = file.clone();
            other[at] ^= 1;
            assert!(Table::read::<u8>(&other).is_none(), "{at}");
        }
    }
}
