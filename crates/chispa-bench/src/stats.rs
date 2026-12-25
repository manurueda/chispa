//! What samples say, and what they do not.

use serde::{Deserialize, Serialize};

use crate::random::Random;

/// An effect smaller than this is not called a difference.
pub const SMALLEST_EFFECT: f64 = 0.05;
/// Fewer samples than this cannot tell a 95th percentile.
pub const SAMPLES_FOR_P95: usize = 100;
/// Fewer blocks than this cannot compare two medians.
pub const BLOCKS_TO_COMPARE: usize = 10;
const RESAMPLES: usize = 10_000;

/// The middle of some samples and how far they spread.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spread {
    /// A quarter of the samples are below.
    pub q1: f64,
    /// Half are below.
    pub median: f64,
    /// Three quarters are below.
    pub q3: f64,
}

/// How two setups compare: the median of one divided by the median of the other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ratio {
    /// Below 1, the first setup takes less.
    pub value: f64,
    /// Where the 95% interval begins.
    pub low: f64,
    /// Where it ends.
    pub high: f64,
    /// Blocks in which both have samples.
    pub blocks: usize,
}

impl Ratio {
    /// Whether it may be called a difference: the interval excludes 1 and the effect is not tiny.
    pub fn is_difference(&self) -> bool {
        let excludes_1 = self.low > 1.0 || self.high < 1.0;
        excludes_1 && (self.value - 1.0).abs() >= SMALLEST_EFFECT
    }
}

/// The value that a share of the samples stay below, interpolated between the two nearest.
pub fn quantile(samples: &[f64], share: f64) -> Option<f64> {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    quantile_of_sorted(&sorted, share)
}

fn quantile_of_sorted(sorted: &[f64], share: f64) -> Option<f64> {
    let position = sorted.len().checked_sub(1)? as f64 * share;
    let (below, above) = (sorted[position.floor() as usize], sorted[position.ceil() as usize]);
    Some(below + (above - below) * position.fract())
}

/// Median and quartiles.
pub fn spread(samples: &[f64]) -> Option<Spread> {
    let quartile = |share| quantile(samples, share);
    Some(Spread { q1: quartile(0.25)?, median: quartile(0.5)?, q3: quartile(0.75)? })
}

/// The 95th percentile, if there are enough samples to know it.
pub fn percentile_95(samples: &[f64]) -> Option<f64> {
    if samples.len() < SAMPLES_FOR_P95 { None } else { quantile(samples, 0.95) }
}

/// Divides the median of the first of each pair by that of the second. Each pair is a block.
///
/// Samples of one block share the state of the machine, so the interval comes from drawing whole
/// blocks again, never single samples.
pub fn ratio_of_medians(blocks: &[(Vec<f64>, Vec<f64>)], random: &mut Random) -> Option<Ratio> {
    ratio_from(blocks, RESAMPLES, random)
}

fn ratio_from(blocks: &[(Vec<f64>, Vec<f64>)], resamples: usize, random: &mut Random) -> Option<Ratio> {
    let blocks: Vec<_> = blocks.iter().filter(|(one, other)| !one.is_empty() && !other.is_empty()).collect();
    let (mut one, mut other) = (Vec::new(), Vec::new());
    let mut ratio_in = |drawn: &mut dyn Iterator<Item = &(Vec<f64>, Vec<f64>)>| {
        one.clear();
        other.clear();
        for block in drawn {
            one.extend_from_slice(&block.0);
            other.extend_from_slice(&block.1);
        }
        Some(quantile(&one, 0.5)? / quantile(&other, 0.5)?)
    };
    // Nothing is so many times as much as nothing.
    let value = ratio_in(&mut blocks.iter().copied()).filter(|it| it.is_finite())?;
    let mut drawn: Vec<f64> = (0..resamples)
        .filter_map(|_| ratio_in(&mut (0..blocks.len()).map(|_| blocks[random.below(blocks.len())])))
        .collect();
    drawn.sort_unstable_by(f64::total_cmp);
    let bound = |share| quantile_of_sorted(&drawn, share);
    Some(Ratio { value, low: bound(0.025)?, high: bound(0.975)?, blocks: blocks.len() })
}

/// Sums up ratios of different workloads. Seconds of different projects are never averaged.
pub fn geometric_mean(ratios: &[f64]) -> Option<f64> {
    if ratios.is_empty() {
        return None;
    }
    Some((ratios.iter().map(|ratio| ratio.ln()).sum::<f64>() / ratios.len() as f64).exp())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Around `middle`, up to `noise` above or below it.
    fn noisy(random: &mut Random, middle: f64, noise: f64) -> f64 {
        middle * (1.0 + noise * (random.below(2001) as f64 / 1000.0 - 1.0))
    }

    fn ratio(blocks: &[(Vec<f64>, Vec<f64>)]) -> Ratio {
        ratio_of_medians(blocks, &mut Random::new(1)).unwrap()
    }

    #[test]
    fn quartiles_are_interpolated() {
        assert_eq!(spread(&[4.0, 1.0, 3.0, 2.0]), Some(Spread { q1: 1.75, median: 2.5, q3: 3.25 }));
        assert_eq!(spread(&[5.0]), Some(Spread { q1: 5.0, median: 5.0, q3: 5.0 }));
        assert_eq!(spread(&[]), None);
    }

    #[test]
    fn a_95th_percentile_needs_a_hundred_samples() {
        let samples: Vec<f64> = (0..=100).map(f64::from).collect();
        assert_eq!(percentile_95(&samples), Some(95.0));
        assert_eq!(percentile_95(&samples[..99]), None);
    }

    #[test]
    fn twice_as_fast_is_a_difference() {
        let mut random = Random::new(3);
        let blocks: Vec<_> =
            (0..12).map(|_| (vec![noisy(&mut random, 1.0, 0.1)], vec![noisy(&mut random, 2.0, 0.1)])).collect();
        let ratio = ratio(&blocks);
        assert!((0.45..0.55).contains(&ratio.value), "{ratio:?}");
        assert!(ratio.low <= ratio.value && ratio.value <= ratio.high && ratio.high < 0.6, "{ratio:?}");
        assert_eq!(ratio.blocks, 12);
        assert!(ratio.is_difference());
    }

    #[test]
    fn a_certain_but_tiny_effect_is_not_a_difference() {
        let blocks = vec![(vec![1.03], vec![1.0]); 12];
        assert!(ratio(&blocks).low > 1.0);
        assert!(!ratio(&blocks).is_difference());
        assert!(!ratio(&vec![(vec![1.0], vec![1.03]); 12]).is_difference());
        assert!(ratio(&vec![(vec![1.0], vec![1.06]); 12]).is_difference());
    }

    #[test]
    fn a_machine_that_slows_down_slows_both() {
        let mut random = Random::new(5);
        let blocks: Vec<_> = (0..20)
            .map(|block| {
                let heat = 1.0 + f64::from(block) / 10.0;
                (vec![noisy(&mut random, heat, 0.02)], vec![noisy(&mut random, heat, 0.02)])
            })
            .collect();
        assert!(!ratio(&blocks).is_difference(), "{:?}", ratio(&blocks));
    }

    #[test]
    fn a_block_without_both_setups_compares_nothing() {
        let blocks = [(vec![1.0], vec![2.0]), (vec![], vec![9.0]), (vec![9.0], vec![])];
        assert_eq!((ratio(&blocks).value, ratio(&blocks).blocks), (0.5, 1));
        assert_eq!(ratio_of_medians(&blocks[1..], &mut Random::new(1)), None);
    }

    #[test]
    fn nobody_can_say_how_many_times_nothing_something_is() {
        for ours in [0.0, 1.0] {
            assert_eq!(ratio_of_medians(&vec![(vec![ours], vec![0.0]); 12], &mut Random::new(1)), None);
        }
    }

    /// The known answer: two setups that really are 1.25 times apart, measured 200 times over.
    #[test]
    fn the_interval_holds_the_truth_about_95_times_in_100() {
        let mut random = Random::new(11);
        let mut held = 0;
        for _ in 0..200 {
            let blocks: Vec<_> =
                (0..12).map(|_| (vec![noisy(&mut random, 1.25, 0.3)], vec![noisy(&mut random, 1.0, 0.3)])).collect();
            let ratio = ratio_from(&blocks, 500, &mut random).unwrap();
            held += u32::from(ratio.low <= 1.25 && 1.25 <= ratio.high);
        }
        assert!((180..=199).contains(&held), "{held} of 200");
    }

    #[test]
    fn workloads_are_summed_up_by_their_ratios() {
        assert!((geometric_mean(&[0.5, 2.0]).unwrap() - 1.0).abs() < 1e-12);
        assert!((geometric_mean(&[0.25, 1.0]).unwrap() - 0.5).abs() < 1e-12);
        assert_eq!(geometric_mean(&[]), None);
    }
}
