//! What measuring costs by itself.

use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::measure::measure;
use crate::memory::Memory;
use crate::stats;

const TIMES: usize = 25;

/// Seconds that we add to each sample: how much longer a program that does nothing takes when we measure it.
pub fn seconds(stop: &AtomicBool) -> Result<f64, String> {
    let memory = Memory::watch(None);
    let nothing = || Command::new("true");
    let (mut with_us, mut without) = (Vec::new(), Vec::new());
    for _ in 0..TIMES {
        let (cost, _) = memory.peak_during(|| measure(nothing(), Duration::from_secs(60), stop));
        with_us.push(cost?.wall.as_secs_f64());
        let started = Instant::now();
        nothing().status().map_err(|error| format!("`true` cannot be started: {error}"))?;
        without.push(started.elapsed().as_secs_f64());
    }
    Ok(more(&with_us, &without))
}

/// How much more the first ones are, by their medians.
fn more(some: &[f64], others: &[f64]) -> f64 {
    let median = |times: &[f64]| stats::quantile(times, 0.5).unwrap_or(0.0);
    (median(some) - median(others)).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_slow_start_does_not_count_and_measuring_never_makes_anything_faster() {
        assert_eq!(more(&[3.0, 90.0, 2.0], &[1.0, 50.0, 1.0]), 2.0);
        assert_eq!(more(&[1.0], &[2.0]), 0.0);
    }

    #[test]
    fn it_can_be_measured() {
        assert!(seconds(&AtomicBool::new(false)).unwrap() >= 0.0);
    }
}
