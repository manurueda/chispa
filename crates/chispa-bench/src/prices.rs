//! What people pay for an answer: how long they wait for it and until stock Rust has said the same, and what it takes
//! of the processors, of the memory and of the disk.

use std::collections::BTreeMap;
use std::fmt;

use crate::results::Sample;
use crate::stats::{self, Spread};
use crate::summary::{Against, Case, Counts, Row, Verdict};
use crate::words::{bytes, seconds};

/// Something that people pay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Price {
    /// The wait until the command ends.
    Answer,
    /// The wait until stock Rust has said the last word. Whoever uses it pays the same for both.
    Certainty,
    /// Processor time of the machine until everything is quiet, without that of the harness.
    Processor,
    /// The most memory that everything together had.
    Memory,
    /// How much more there is on the disk than before the first step.
    Disk,
}

impl Price {
    /// All of them, what people notice first.
    pub const ALL: [Self; 5] = [Self::Answer, Self::Certainty, Self::Processor, Self::Memory, Self::Disk];

    /// An amount of it, for people.
    pub fn say(self, amount: f64) -> String {
        match self {
            Self::Answer | Self::Certainty | Self::Processor => seconds(amount),
            Self::Memory | Self::Disk => bytes(amount),
        }
    }

    /// What the samples of one setup in one block say. Each one that waits counts. Those who build at once share the
    /// rest.
    fn of(self, samples: &[&Sample]) -> Vec<f64> {
        let highest = |of: fn(&Sample) -> Option<f64>| samples.iter().filter_map(|it| of(it)).reduce(f64::max);
        match self {
            Self::Answer => samples.iter().map(|it| it.latency_s).collect(),
            Self::Certainty => samples.iter().map(|it| it.confirmed_s.unwrap_or(it.latency_s)).collect(),
            Self::Processor => samples.iter().map(|it| processor(it)).sum::<Option<f64>>().into_iter().collect(),
            Self::Memory => highest(|it| Some(it.peak_footprint_bytes? as f64)).into_iter().collect(),
            Self::Disk => highest(|it| Some(it.disk_delta_bytes? as f64)).into_iter().collect(),
        }
    }
}

impl fmt::Display for Price {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        out.write_str(match self {
            Self::Answer => "Wait until the answer",
            Self::Certainty => "Wait until stock Rust has confirmed it",
            Self::Processor => "Processor time of everything, until the machine is quiet",
            Self::Memory => "Memory of everything at its highest",
            Self::Disk => "More on the disk than before the first step",
        })
    }
}

fn processor(sample: &Sample) -> Option<f64> {
    Some(sample.machine_s? - sample.harness_cpu_s)
}

/// What a setup pays in a case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paid {
    /// In all the blocks that count.
    pub spread: Spread,
    /// How it compares with the baseline, which is compared with nobody.
    pub against: Option<Against>,
}

/// What each setup of a case pays, in the order of the scenario. Nothing if nobody knows.
pub fn paid(case: &Case, price: Price) -> Vec<Option<Paid>> {
    let header = &case.run.header;
    let all: Vec<_> = case.setups.iter().map(|row| in_blocks(row, price)).collect();
    let baseline = case.setups.iter().position(|it| it.setup.name == header.baseline);
    let is_noisy = case.setups.iter().any(|row| row.samples.iter().any(|(sample, _)| sample.noisy));
    let paid = |(row, ours): (&Row, &BTreeMap<usize, Vec<f64>>)| {
        let amounts: Vec<f64> = ours.values().flatten().copied().collect();
        let against = row.against.zip(baseline).map(|(waits, baseline)| {
            let both = ours.iter().filter_map(|(block, ours)| Some((ours.clone(), all[baseline].get(block)?.clone())));
            let is_trusted = waits.verdict != Verdict::Wrong;
            Against::of(&both.collect::<Vec<_>>(), is_trusted, is_noisy, header.seed)
        });
        Some(Paid { spread: stats::spread(&amounts)?, against })
    };
    case.setups.iter().zip(&all).map(paid).collect()
}

/// How long people wait for the last word with a setup, against its baseline, in each case where that setup answers
/// before stock Rust has said it.
pub fn confirmed<'a>(cases: &'a [Case], setup: &str, baseline: &str) -> Vec<(&'a str, Against)> {
    let with_it = cases.iter().filter(|case| case.run.header.baseline == baseline);
    let against = |case: &Case| {
        let at = case.setups.iter().position(|it| it.setup.name == setup && it.setup.confirm.is_some())?;
        paid(case, Price::Certainty)[at]?.against
    };
    with_it.filter_map(|case| Some((case.name.as_str(), against(case)?))).collect()
}

/// What a setup pays in each block, if everything that it did there counts.
fn in_blocks(row: &Row, price: Price) -> BTreeMap<usize, Vec<f64>> {
    let mut blocks: BTreeMap<usize, Vec<&(&Sample, Counts)>> = BTreeMap::new();
    row.samples.iter().for_each(|it| blocks.entry(it.0.block).or_default().push(it));
    blocks.retain(|_, samples| samples.iter().all(|(_, counts)| *counts == Counts::Yes));
    let of = |samples: Vec<&(&Sample, Counts)>| price.of(&samples.iter().map(|it| it.0).collect::<Vec<_>>());
    blocks.into_iter().map(|(block, samples)| (block, of(samples))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::{Ended, Run};
    use crate::summary::cases;
    use crate::summary::tests::run;

    /// Two at once in each block, of which only the last one knows what is on the disk.
    fn both_at_once() -> Run {
        let mut run = run(12, 0.5);
        let second: Vec<_> = run.samples.iter().map(|it| Sample { client: 1, ..it.clone() }).collect();
        run.samples.extend(second);
        for it in &mut run.samples {
            let is_ours = it.setup == "S1";
            it.latency_s = if is_ours { 1.0 } else { 2.0 } + it.client as f64;
            (it.clients, it.harness_cpu_s) = (2, 0.5);
            it.machine_s = Some(if is_ours { 20.5 } else { 10.5 });
            it.peak_footprint_bytes = Some(if it.client == 0 { 3 << 30 } else { 1 << 30 });
            it.disk_delta_bytes = (it.client == 1).then_some(if is_ours { 400 } else { 100 });
            it.confirmed_s = is_ours.then_some(it.latency_s + 5.0);
        }
        run
    }

    fn medians(run: &Run, price: Price) -> Vec<f64> {
        let cases = cases(std::slice::from_ref(run));
        paid(&cases[0], price).iter().map(|it| it.unwrap().spread.median).collect()
    }

    #[test]
    fn each_one_waits_and_all_together_pay_the_rest() {
        let run = both_at_once();
        assert_eq!(medians(&run, Price::Answer), [2.5, 1.5], "the middle of 2 and 3, and of 1 and 2");
        assert_eq!(medians(&run, Price::Certainty), [2.5, 6.5], "with stock Rust the answer is the last word");
        assert_eq!(medians(&run, Price::Processor), [20.0, 40.0], "without what the harness used");
        assert_eq!(medians(&run, Price::Memory), [3_221_225_472.0, 3_221_225_472.0]);
        assert_eq!(medians(&run, Price::Disk), [100.0, 400.0]);
    }

    #[test]
    fn each_price_is_compared_by_itself() {
        let run = both_at_once();
        let cases = cases(std::slice::from_ref(&run));
        let verdicts = Price::ALL.map(|price| {
            let [stock, ours] = paid(&cases[0], price)[..] else { panic!("two setups") };
            assert_eq!(stock.unwrap().against, None);
            ours.unwrap().against.unwrap().verdict
        });
        let more = Verdict::Slower;
        assert_eq!(verdicts, [Verdict::Faster, more, more, Verdict::NoDifference, more]);
    }

    #[test]
    fn a_block_in_which_something_does_not_count_does_not_count() {
        let mut run = both_at_once();
        let failed = run.samples.iter_mut().find(|it| it.block == 3 && it.setup == "S1").unwrap();
        (failed.ended, failed.exit, failed.correct) = (Ended::TimedOut, None, None);
        let cases = cases(std::slice::from_ref(&run));
        let against = paid(&cases[0], Price::Processor)[1].unwrap().against.unwrap();
        assert_eq!(against.ratio.unwrap().blocks, 11);
    }

    #[test]
    fn what_nobody_has_seen_has_no_price() {
        let mut run = run(12, 0.5);
        run.samples.iter_mut().for_each(|it| (it.machine_s, it.disk_delta_bytes) = (None, None));
        let cases = cases(std::slice::from_ref(&run));
        assert_eq!(paid(&cases[0], Price::Disk), [None, None]);
        assert_eq!(paid(&cases[0], Price::Processor), [None, None]);
    }
}
