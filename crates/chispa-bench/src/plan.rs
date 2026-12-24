//! In which order things are measured: in blocks, each with everything once, in random order.
//!
//! Heat, and whatever else drifts slowly, then falls on every setup alike.

use crate::random::Random;

/// Everything once.
#[derive(Debug, Clone, PartialEq)]
pub struct Block<T> {
    /// Its number, from 0. Warm-up blocks come first.
    pub number: usize,
    /// It is kept but does not count.
    pub warmup: bool,
    /// What to measure, in this order.
    pub cases: Vec<T>,
}

/// Plans all the blocks. Cases of one group, such as the setups of one edit, stay next to each other,
/// because they are the ones that will be compared.
pub fn blocks<T: Clone>(groups: &[Vec<T>], warmup: usize, blocks: usize, random: &mut Random) -> Vec<Block<T>> {
    let block = |number| {
        let mut groups = groups.to_vec();
        random.shuffle(&mut groups);
        groups.iter_mut().for_each(|cases| random.shuffle(cases));
        Block { number, warmup: number < warmup, cases: groups.concat() }
    };
    (0..warmup + blocks).map(block).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(seed: u64) -> Vec<Block<&'static str>> {
        blocks(&[vec!["1a", "1b", "1c"], vec!["2a", "2b", "2c"]], 1, 40, &mut Random::new(seed))
    }

    #[test]
    fn a_block_has_everything_once() {
        for (number, block) in plan(1).into_iter().enumerate() {
            assert_eq!((block.number, block.warmup), (number, number == 0));
            let mut cases = block.cases;
            cases.sort_unstable();
            assert_eq!(cases, ["1a", "1b", "1c", "2a", "2b", "2c"]);
        }
        assert_eq!(plan(1).len(), 41);
    }

    #[test]
    fn what_will_be_compared_stays_together() {
        assert!(plan(1).iter().all(|block| {
            let group =
                |range: std::ops::Range<usize>| block.cases[range].iter().map(|it| &it[..1]).collect::<Vec<_>>();
            let (first, second) = (group(0..3), group(3..6));
            first.iter().all(|it| it == &first[0]) && second.iter().all(|it| it == &second[0])
        }));
    }

    #[test]
    fn nobody_always_goes_first() {
        let first: std::collections::BTreeSet<_> = plan(1).iter().map(|block| block.cases[0]).collect();
        assert_eq!(first.len(), 6, "{first:?}");
        assert_eq!(plan(9), plan(9));
        assert_ne!(plan(9), plan(8));
    }
}
