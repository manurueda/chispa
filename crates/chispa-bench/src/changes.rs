//! Finds where a series of results changes for good. A difference with yesterday is nearly always chance.
//!
//! It goes through the results as they came. With each one it looks for the place that best divides those since the
//! last change in two, so that each side stays close to its own middle. If they fit so much better in two than in one,
//! the second one is a new level.

use crate::stats::{SMALLEST_EFFECT, quantile};

/// How much better they have to fit. With this, chance alone says that something has changed less than once in ten
/// years of nights, and the tests try it.
const SURE: f64 = 12.0;

/// How far back something can have changed without anybody having seen it until now.
const RECENT: usize = 20;

/// A new level in a series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Change {
    /// The first result of the new level.
    pub at: usize,
    /// The result with which nobody could take it for chance any more.
    pub seen: usize,
    /// The middle of the results from the last change until this one.
    pub before: f64,
    /// The middle of those from there until it was seen.
    pub after: f64,
}

impl Change {
    /// Whether there is more of it now. All that we follow is better if there is less.
    pub fn is_worse(&self) -> bool {
        self.after > self.before
    }
}

/// All the changes, in their order. There have to be `few` results at least on each side. One is enough if chance has
/// nothing to do with them.
pub fn changes(results: &[f64], few: usize) -> Vec<Change> {
    let (mut start, mut changes) = (0, Vec::new());
    for seen in 0..results.len() {
        if let Some(at) = divide(&results[start..=seen], few) {
            let at = start + at;
            changes.push(Change { at, seen, before: middle(&results[start..at]), after: middle(&results[at..=seen]) });
            start = at;
        }
    }
    changes
}

/// Where the second level begins, if there are two.
fn divide(results: &[f64], few: usize) -> Option<usize> {
    let last = results.len().checked_sub(few)?;
    let apart = |at: &usize| distance(&results[..*at]) + distance(&results[*at..]);
    let at = (few.max(last.saturating_sub(RECENT))..=last).min_by(|one, other| apart(one).total_cmp(&apart(other)))?;
    let effect = middle(&results[at..]) / middle(&results[..at]) - 1.0;
    let gain = results.len() as f64 * (distance(results) / apart(&at)).ln();
    (effect.abs() >= SMALLEST_EFFECT && gain > SURE).then_some(at)
}

/// How far some results are from their middle, all together.
fn distance(results: &[f64]) -> f64 {
    let middle = middle(results);
    results.iter().map(|it| (it - middle).abs()).sum()
}

fn middle(results: &[f64]) -> f64 {
    quantile(results, 0.5).unwrap_or(f64::NAN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::Random;

    /// As many as a clock needs, and none that says that nothing changes.
    const FEW: usize = 4;

    /// Results around `level`, most of them near and some far away, as a machine that others use too gives them.
    fn noisy(random: &mut Random, level: f64, noise: f64) -> f64 {
        let even = |random: &mut Random| random.below(2001) as f64 / 1000.0 - 1.0;
        let bell = (0..6).map(|_| even(random)).sum::<f64>() / 2.0_f64.sqrt();
        let is_far = random.below(20) == 0;
        level * (1.0 + noise * bell * if is_far { 3.0 } else { 1.0 })
    }

    #[test]
    fn a_count_that_moves_has_changed_the_first_night() {
        let counts = [154.0, 154.0, 155.0, 154.0, 310.0, 311.0, 150.0];
        let found = changes(&counts, 1);
        assert_eq!(found[0], Change { at: 4, seen: 4, before: 154.0, after: 310.0 });
        assert_eq!(found[1], Change { at: 6, seen: 6, before: 310.5, after: 150.0 });
        assert_eq!((found[0].is_worse(), found[1].is_worse(), found.len()), (true, false, 2));
    }

    #[test]
    fn a_count_that_hardly_moves_has_not_changed_and_from_nothing_to_something_it_has() {
        assert_eq!(changes(&[1000.0, 1040.0, 1000.0, 1049.0], 1), []);
        assert_eq!(changes(&[0.0, 0.0, 2.0], 1)[0].at, 2);
        assert_eq!(changes(&[0.0; 5], 1), []);
        assert_eq!(changes(&[7.0], 1), []);
    }

    #[test]
    fn many_small_steps_are_seen_in_the_end() {
        let counts: Vec<f64> = (0..60).map(|night| 1000.0 + 4.0 * f64::from(night)).collect();
        assert!(!changes(&counts, 1).is_empty());
    }

    #[test]
    fn one_bad_night_is_not_a_change() {
        let mut times = vec![0.30, 0.31, 0.30, 0.29, 0.30, 0.31, 0.29, 0.30, 0.31, 0.30];
        times[6] = 0.60;
        assert_eq!(changes(&times, FEW), []);
    }

    /// The known answer: nothing ever changes.
    #[test]
    fn chance_alone_says_nothing_in_years() {
        for noise in [0.02, 0.05] {
            // Six years and a half, and in pieces, because a long series takes much longer.
            let found: usize = (0..20)
                .map(|seed| {
                    let mut random = Random::new(seed);
                    let nights: Vec<f64> = (0..120).map(|_| noisy(&mut random, 0.3, noise)).collect();
                    changes(&nights, FEW).len()
                })
                .sum();
            assert!(found <= 1, "{found} with {noise}");
        }
    }

    /// And here there is one, and where.
    #[test]
    fn a_tenth_more_is_seen_in_days_and_where_it_began() {
        for seed in 0..100 {
            let mut random = Random::new(seed);
            let level = |night| if night < 40 { 0.30 } else { 0.33 };
            let nights: Vec<f64> = (0..60).map(|night| noisy(&mut random, level(night), 0.02)).collect();
            let found = changes(&nights, FEW);
            assert!(
                found.iter().any(|it| it.at.abs_diff(40) <= 2 && it.seen <= 48 && it.is_worse()),
                "{seed}: {found:?}"
            );
        }
    }
}
