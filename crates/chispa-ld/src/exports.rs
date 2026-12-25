//! The names that a program offers to others.
//!
//! The loader wants them as a tree: each branch has the letters that some names share, and at the end of a name is
//! where it leads. So it finds one without comparing it with all the others.

use crate::Reason;

/// Something that a program offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Export<'a> {
    pub name: &'a [u8],
    pub place: u32,
    pub is_of_thread: bool,
}

/// How many bytes say where a branch leads. A smaller number could do with fewer, but then the places of all the others
/// would depend on it.
const PLACE: usize = 4;

/// Some names that share their first letters.
struct Branch<'n, 'a> {
    names: &'n [Export<'a>],
    /// How many letters they share, that are in the tree already.
    depth: usize,
    /// Where the tree says that the branch is.
    from: Option<usize>,
}

/// The tree of some names. They come in order, and none of them twice.
pub(crate) fn tree(names: &[Export]) -> Result<Vec<u8>, Reason> {
    // Each byte of a place has 7 bits, and a name takes at most two branches besides its letters.
    let most: usize = names.iter().map(|it| it.name.len() + 32).sum();
    if most >> (7 * PLACE) != 0 {
        return Err("it offers too many names".into());
    }
    let mut tree = Vec::new();
    // Not a function that calls itself: somebody could write names that share one letter more each time.
    let mut waiting = vec![Branch { names, depth: 0, from: None }];
    while let Some(Branch { mut names, depth, from }) = waiting.pop() {
        if let Some(from) = from {
            let place = number(tree.len() as u64, PLACE);
            tree[from..from + PLACE].copy_from_slice(&place);
        }
        match names.split_first() {
            Some((first, others)) if first.name.len() == depth => {
                tree.extend(end(first));
                names = others;
            }
            _ => tree.push(0),
        }
        let count = tree.len();
        tree.push(0);
        while let Some(first) = names.first() {
            let letter = first.name[depth];
            let (own, others) = names.split_at(names.partition_point(|it| it.name[depth] <= letter));
            let shared = shared(first.name, own[own.len() - 1].name);
            tree.extend(&first.name[depth..shared]);
            tree.push(0);
            waiting.push(Branch { names: own, depth: shared, from: Some(tree.len()) });
            tree.extend([0; PLACE]);
            tree[count] += 1;
            names = others;
        }
    }
    Ok(tree)
}

/// What is at the end of a name: how long the rest is, what kind of thing it is, and where.
fn end(export: &Export) -> Vec<u8> {
    let place = number(export.place.into(), 0);
    [&[place.len() as u8 + 1, export.is_of_thread.into()][..], &place].concat()
}

/// How many letters two names share at the start.
fn shared(one: &[u8], other: &[u8]) -> usize {
    one.iter().zip(other).take_while(|(one, other)| one == other).count()
}

/// A number with 7 bits in each byte, and a mark in all but the last. It takes at least as many bytes as somebody says.
pub(crate) fn number(mut number: u64, size: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(size.max(5));
    loop {
        let byte = (number & 0x7f) as u8;
        number >>= 7;
        if number == 0 && bytes.len() + 1 >= size {
            bytes.push(byte);
            return bytes;
        }
        bytes.push(byte | 0x80);
    }
}

#[cfg(test)]
mod tests {
    use object::U32;
    use object::macho::{LC_DYLD_EXPORTS_TRIE, LinkeditDataCommand};
    use object::read::macho::ExportData;

    use super::*;
    use crate::ENDIAN;

    /// The names of a tree, as somebody else reads them.
    fn read(tree: &[u8]) -> Vec<(Vec<u8>, bool, u64)> {
        let command = LinkeditDataCommand {
            cmd: U32::new(ENDIAN, LC_DYLD_EXPORTS_TRIE),
            cmdsize: U32::new(ENDIAN, 16),
            dataoff: U32::new(ENDIAN, 0),
            datasize: U32::new(ENDIAN, tree.len() as u32),
        };
        let place = |it: &ExportData| match it {
            ExportData::Regular { address } => *address,
            _ => panic!("nobody wrote anything else"),
        };
        let exports = command.exports_trie(ENDIAN, tree).unwrap().map(Result::unwrap);
        let mut all: Vec<_> = exports.map(|it| (it.name().to_vec(), it.flags().0 == 1, place(it.data()))).collect();
        all.sort();
        all
    }

    fn exports<'a>(names: &[&'a str]) -> Vec<Export<'a>> {
        let mut all: Vec<_> = (0..)
            .zip(names)
            .map(|(at, it)| Export { name: it.as_bytes(), place: at * 1000, is_of_thread: at % 3 == 2 })
            .collect();
        all.sort();
        all
    }

    #[test]
    fn whoever_reads_the_tree_finds_the_same_names() {
        let long = "_".to_owned() + &"long".repeat(100);
        for names in [
            &["_main"][..],
            &[],
            &["_main", "__mh_execute_header", "_mainly", "_mai", "_a", "_b", "_", ""],
            &[&long, &long[..200], &long[..199], "_l"],
        ] {
            let exports = exports(names);
            let expected: Vec<_> =
                exports.iter().map(|it| (it.name.to_vec(), it.is_of_thread, u64::from(it.place))).collect();
            assert_eq!(read(&tree(&exports).unwrap()), expected, "{names:?}");
        }
    }

    #[test]
    fn many_names_that_share_more_and_more_fit_too() {
        let long = "x".repeat(20_000);
        let names: Vec<_> = (0..20_000).step_by(10).map(|it| &long[..it]).collect();
        let tree = tree(&exports(&names)).unwrap();
        assert!(tree.len() < 50_000, "{}", tree.len());
    }

    #[test]
    fn a_number_takes_the_room_that_it_should() {
        assert_eq!(number(0, 0), [0]);
        assert_eq!(number(0x7f, 0), [0x7f]);
        assert_eq!(number(0x80, 0), [0x80, 1]);
        assert_eq!(number(5, 4), [0x85, 0x80, 0x80, 0]);
        assert_eq!(number(0x0fff_ffff, 4), [0xff, 0xff, 0xff, 0x7f]);
    }
}
