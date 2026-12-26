//! What the samples of some runs say, and what they do not allow to say.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::random::Random;
use crate::results::{Ended, Run, Sample, SetupUsed};
use crate::stats::{self, BLOCKS_TO_COMPARE, Ratio, Spread};
use crate::words::several;

/// Everything that can be compared: one workload, one mode, one edit and one number of clients.
#[derive(Debug, Clone, PartialEq)]
pub struct Case<'a> {
    /// What to call it: its edit, its clients or its mode, and where if there is more than one run.
    pub name: String,
    /// The run that measured it.
    pub run: &'a Run,
    /// The edit, if there was one.
    pub edit: Option<&'a str>,
    /// How many clients built at once.
    pub clients: usize,
    /// What each setup did, in the order of the scenario.
    pub setups: Vec<Row<'a>>,
}

/// What one setup did in one case.
#[derive(Debug, Clone, PartialEq)]
pub struct Row<'a> {
    /// The setup.
    pub setup: &'a SetupUsed,
    /// Every sample, also those that do not count.
    pub samples: Vec<(&'a Sample, Counts)>,
    /// Seconds from the moment it was due until it ended.
    pub latency: Option<Spread>,
    /// The latency that 95 of 100 stay below, if there are enough samples to know it.
    pub p95: Option<f64>,
    /// Median of the processor time of each build, with what went on in the background.
    pub cpu_s: Option<f64>,
    /// Median of the memory at the highest moment of each build.
    pub peak_bytes: Option<f64>,
    /// Median of the first launch of what was built, and of the second.
    pub launches: [Option<f64>; 2],
    /// Builds that went well in a minute, all the clients together: the median of the blocks.
    pub per_minute: Option<f64>,
    /// How it compares with the baseline. The baseline itself is compared with nobody.
    pub against: Option<Against>,
}

/// Whether a sample counts, and if not why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Counts {
    /// It does.
    Yes,
    /// It was a warm-up.
    Warmup,
    /// The machine moved memory to the disk during its block.
    Swapped,
    /// It did not end well.
    Failed,
    /// It did something else than a clean build.
    Wrong,
}

/// One setup against the baseline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Against {
    /// Its median divided by that of the baseline, if both have samples that count in the same blocks.
    pub ratio: Option<Ratio>,
    /// What may be said.
    pub verdict: Verdict,
}

/// What may be said when two setups are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    /// It takes less time.
    Faster,
    /// It takes more time.
    Slower,
    /// There is no difference that these samples can show.
    NoDifference,
    /// Nothing: there are not enough blocks.
    TooFewBlocks,
    /// Nothing: the machine was not quiet.
    Noisy,
    /// Nothing: one of the two gave a wrong result, here or in another case.
    Wrong,
    /// Nothing: one of the two has no samples that count.
    NothingToCompare,
}

impl Verdict {
    /// Whether it is about the setups, and not about the samples.
    pub fn is_known(self) -> bool {
        matches!(self, Self::Faster | Self::Slower | Self::NoDifference)
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        out.write_str(match self {
            Self::Faster => "faster",
            Self::Slower => "slower",
            Self::NoDifference => "no difference shown",
            Self::TooFewBlocks => "too few blocks to tell",
            Self::Noisy => "the machine was not quiet",
            Self::Wrong => "wrong results",
            Self::NothingToCompare => "nothing to compare",
        })
    }
}

/// Puts the samples of some runs in order and compares them.
pub fn cases(runs: &[Run]) -> Vec<Case<'_>> {
    runs.iter().flat_map(|run| cases_of(run, &place(run, runs))).collect()
}

/// What tells a run from the others.
fn place(run: &Run, runs: &[Run]) -> String {
    let workload = |run: &Run| run.header.workload.split('@').next().unwrap_or_default().to_owned();
    let here = workload(run);
    match runs.iter().filter(|it| workload(it) == here).count() {
        _ if runs.len() == 1 => String::new(),
        1 => format!(" on {here}"),
        _ => format!(" on {here} in {}", run.header.run),
    }
}

fn cases_of<'a>(run: &'a Run, place: &str) -> Vec<Case<'a>> {
    // Several clients mix their edits, as in real work, and are compared by what they all wait.
    let edit_of = |sample: &Sample| {
        run.header.edits.iter().position(|edit| sample.arrival.is_none() && sample.edit.as_ref() == Some(&edit.name))
    };
    let wrong: BTreeSet<&str> =
        run.samples.iter().filter(|it| it.correct == Some(false)).map(|it| it.setup.as_str()).collect();
    let swapped: BTreeSet<usize> =
        run.samples.iter().filter(|it| it.swap_delta_bytes > Some(0)).map(|it| it.block).collect();
    let step_of = |sample: &Sample| run.header.steps.iter().position(|it| sample.step.as_ref() == Some(&it.name));
    let mut found: BTreeMap<_, Counted> = BTreeMap::new();
    for sample in &run.samples {
        let counts = Counts::of(sample, swapped.contains(&sample.block));
        let step = step_of(sample);
        // Those who build at once in a step have different edits, and are compared together too.
        let edit = edit_of(sample).filter(|_| step.is_none() || sample.clients == 1);
        found.entry((step, sample.clients, edit)).or_default().push((sample, counts));
    }
    let mut cases = Vec::new();
    for ((step, clients, edit), samples) in found {
        let of = |setup: &str| samples.iter().filter(|(it, _)| it.setup == setup).copied().collect::<Counted>();
        let baseline = of(&run.header.baseline);
        let mut setups: Vec<Row> = run.header.setups.iter().map(|setup| Row::new(setup, of(&setup.name))).collect();
        for row in setups.iter_mut().filter(|row| row.setup.name != run.header.baseline) {
            let trusted = !wrong.contains(row.setup.name.as_str()) && !wrong.contains(run.header.baseline.as_str());
            row.against = Some(Against::new(&row.samples, &baseline, trusted, run.header.seed));
        }
        let edit = edit.map(|edit| run.header.edits[edit].name.as_str());
        let crowd = samples.iter().any(|(it, _)| it.arrival.is_some()).then(|| several(clients, "client"));
        let step = step.map(|step| run.header.steps[step].name.clone());
        let name = step.or(crowd).or(edit.map(str::to_owned)).unwrap_or_else(|| run.header.mode.to_string()) + place;
        cases.push(Case { name, run, edit, clients, setups });
    }
    cases
}

impl Counts {
    fn of(sample: &Sample, swapped: bool) -> Self {
        // If a clean build fails too, failing is the right answer.
        let good = sample.ended == Ended::Exited && (sample.exit == Some(0) || sample.correct == Some(true));
        if sample.correct == Some(false) {
            Self::Wrong
        } else if sample.warmup {
            Self::Warmup
        } else if !good {
            Self::Failed
        } else if swapped {
            Self::Swapped
        } else {
            Self::Yes
        }
    }
}

/// Samples, and whether each one counts.
type Counted<'a> = Vec<(&'a Sample, Counts)>;

impl<'a> Row<'a> {
    fn new(setup: &'a SetupUsed, samples: Counted<'a>) -> Self {
        let good: Vec<&Sample> =
            samples.iter().filter(|(_, counts)| *counts == Counts::Yes).map(|(it, _)| *it).collect();
        let all = |of: fn(&Sample) -> Option<f64>| good.iter().filter_map(|it| of(it)).collect::<Vec<f64>>();
        let median = |of| stats::quantile(&all(of), 0.5);
        let latency = all(|it| Some(it.latency_s));
        Self {
            setup,
            latency: stats::spread(&latency),
            p95: stats::percentile_95(&latency),
            cpu_s: median(|it| Some(it.user_s + it.system_s + it.daemon_s.unwrap_or(0.0))),
            peak_bytes: median(|it| Some(it.peak_footprint_bytes? as f64)),
            launches: [median(|it| it.first_launch_s), median(|it| it.second_launch_s)],
            per_minute: per_minute(&samples),
            against: None,
            samples,
        }
    }
}

/// Counts what went well from the start of the case until the last build ended, in each block.
fn per_minute(samples: &Counted) -> Option<f64> {
    let mut blocks: BTreeMap<usize, (u32, f64)> = BTreeMap::new();
    let crowd = samples.iter().filter(|(it, _)| it.arrival.is_some());
    for (sample, counts) in crowd.filter(|(_, counts)| !matches!(counts, Counts::Warmup | Counts::Swapped)) {
        let (good, end) = blocks.entry(sample.block).or_default();
        *good += u32::from(*counts == Counts::Yes);
        *end = end.max(sample.started_s + sample.wall_s);
    }
    let rates: Vec<f64> = blocks.values().map(|(good, end)| f64::from(*good) * 60.0 / end).collect();
    stats::quantile(&rates, 0.5)
}

impl Against {
    fn new(samples: &Counted, baseline: &Counted, trusted: bool, seed: u64) -> Self {
        let mut blocks: BTreeMap<usize, (Vec<f64>, Vec<f64>)> = BTreeMap::new();
        for (sample, _) in samples.iter().filter(|(_, counts)| *counts == Counts::Yes) {
            blocks.entry(sample.block).or_default().0.push(sample.latency_s);
        }
        for (sample, _) in baseline.iter().filter(|(_, counts)| *counts == Counts::Yes) {
            blocks.entry(sample.block).or_default().1.push(sample.latency_s);
        }
        let blocks: Vec<_> = blocks.into_values().collect();
        let is_noisy = samples.iter().chain(baseline).any(|(sample, _)| sample.noisy);
        Self::of(&blocks, trusted, is_noisy, seed)
    }

    /// Compares what both have in each block, whatever that is.
    pub(crate) fn of(blocks: &[(Vec<f64>, Vec<f64>)], trusted: bool, is_noisy: bool, seed: u64) -> Self {
        let ratio = stats::ratio_of_medians(blocks, &mut Random::new(seed));
        let verdict = match ratio {
            _ if !trusted => Verdict::Wrong,
            None => Verdict::NothingToCompare,
            Some(_) if is_noisy => Verdict::Noisy,
            Some(ratio) if ratio.blocks < BLOCKS_TO_COMPARE => Verdict::TooFewBlocks,
            Some(ratio) if !ratio.is_difference() => Verdict::NoDifference,
            Some(ratio) if ratio.value < 1.0 => Verdict::Faster,
            Some(_) => Verdict::Slower,
        };
        Self { ratio, verdict }
    }
}

/// How a setup compares with a baseline in each case that has both, with the names of those cases.
pub fn compared<'a>(cases: &'a [Case], setup: &str, baseline: &str) -> Vec<(&'a str, Against)> {
    let with_it = cases.iter().filter(|case| case.run.header.baseline == baseline);
    let row = |case: &'a Case| case.setups.iter().find(|row| row.setup.name == setup);
    with_it.filter_map(|case| Some((case.name.as_str(), row(case)?.against?))).collect()
}

/// The geometric mean of what a setup takes against its baseline in all the cases that say something, and
/// how many those are. There is none if it was wrong once.
pub fn overall(compared: &[(&str, Against)]) -> Option<(f64, usize)> {
    if compared.iter().any(|(_, against)| against.verdict == Verdict::Wrong) {
        return None;
    }
    let known = compared.iter().filter(|(_, against)| against.verdict.is_known());
    let ratios: Vec<f64> = known.filter_map(|(_, against)| Some(against.ratio?.value)).collect();
    Some((stats::geometric_mean(&ratios)?, ratios.len()))
}

/// How long the clients of a run really waited between builds, if it had clients.
pub fn waits(run: &Run) -> Option<Spread> {
    let mut clients: BTreeMap<_, Vec<(f64, f64)>> = BTreeMap::new();
    for it in run.samples.iter().filter(|it| it.arrival.is_some()) {
        let client = (it.block, it.setup.as_str(), it.clients, it.client);
        clients.entry(client).or_default().push((it.started_s, it.started_s + it.wall_s));
    }
    let mut waits = Vec::new();
    for builds in clients.values_mut() {
        builds.sort_by(|one, other| one.0.total_cmp(&other.0));
        waits.extend(builds.windows(2).map(|two| two[1].0 - two[0].1));
    }
    stats::spread(&waits)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::results::tests::{header, sample};
    use crate::results::{EditUsed, Header};
    use crate::scenario::{Arrival, Mode, Step};

    /// Two setups in some blocks, where the second takes this many times as long as the first.
    pub(crate) fn run(blocks: usize, ratio: f64) -> Run {
        let mut random = Random::new(3);
        let mut time = |middle: f64| middle * (1.0 + 0.02 * (random.below(1001) as f64 / 1000.0 - 0.5));
        let samples =
            (0..blocks).flat_map(|block| [sample(block, "S0", time(2.0)), sample(block, "S1", time(2.0 * ratio))]);
        Run { samples: samples.collect(), header: header(), cut: false }
    }

    fn verdict(run: &Run) -> Verdict {
        cases(std::slice::from_ref(run))[0].setups[1].against.unwrap().verdict
    }

    #[test]
    fn setups_are_compared_with_the_baseline() {
        let run = run(12, 0.5);
        let cases = cases(std::slice::from_ref(&run));
        assert_eq!((cases.len(), cases[0].edit, cases[0].clients), (1, Some("E1"), 1));
        let [s0, s1] = &cases[0].setups[..] else { panic!("{:?}", cases[0].setups) };
        assert_eq!((s0.setup.name.as_str(), s0.against), ("S0", None));
        assert!((s0.latency.unwrap().median - 2.0).abs() < 0.1 && (s1.latency.unwrap().median - 1.0).abs() < 0.1);
        let against = s1.against.unwrap();
        assert!((against.ratio.unwrap().value - 0.5).abs() < 0.03);
        assert_eq!(against.verdict, Verdict::Faster);
        assert_eq!((s1.p95, s1.samples.len()), (None, 12));
    }

    #[test]
    fn it_only_says_what_the_samples_allow() {
        assert_eq!(verdict(&run(12, 1.5)), Verdict::Slower);
        assert_eq!(verdict(&run(12, 1.0)), Verdict::NoDifference);
        assert_eq!(verdict(&run(9, 0.5)), Verdict::TooFewBlocks);
        let mut noisy = run(12, 0.5);
        noisy.samples[5].noisy = true;
        assert_eq!(verdict(&noisy), Verdict::Noisy);
        let mut wrong = run(12, 0.5);
        wrong.samples[5].correct = Some(false);
        assert_eq!(verdict(&wrong), Verdict::Wrong);
        let mut dead = run(12, 0.5);
        dead.samples.iter_mut().filter(|it| it.setup == "S1").for_each(|it| (it.exit, it.correct) = (Some(101), None));
        assert_eq!(verdict(&dead), Verdict::NothingToCompare);
    }

    #[test]
    fn the_steps_of_a_life_are_cases_in_their_order_whatever_was_edited() {
        let mut run = run(12, 0.5);
        let step = |name: &str| Step { name: name.into(), worktrees: vec!["a".into()], edits: Vec::new() };
        run.header.steps = vec![step("to begin with"), step("after that")];
        run.header.mode = Mode::Life;
        let first = run.samples.clone().into_iter();
        let first = first.map(|it| Sample { step: Some("to begin with".into()), edit: None, ..it });
        let after = run.samples.iter().cloned().enumerate().map(|(number, it)| {
            // Two at once, each with its own edit.
            let edit = Some(if number % 4 < 2 { "E1" } else { "E2" }.to_owned());
            Sample { step: Some("after that".into()), edit, clients: 2, ..it }
        });
        run.samples = after.chain(first).collect();
        let runs = [run];
        let cases = cases(&runs);
        assert_eq!(cases.iter().map(|it| it.name.as_str()).collect::<Vec<_>>(), ["to begin with", "after that"]);
        assert!(cases.iter().all(|it| it.setups.iter().all(|row| row.samples.len() == 12)));
    }

    #[test]
    fn whoever_was_wrong_once_is_not_trusted_in_anything() {
        let two_edits = |wrong: &str| {
            let mut run = run(12, 0.5);
            run.header.edits.push(EditUsed { name: "E9".into(), back: false, varied: true });
            run.samples.extend(
                super::tests::run(12, 0.5).samples.into_iter().map(|it| Sample { edit: Some("E9".into()), ..it }),
            );
            run.samples.iter_mut().find(|it| it.setup == wrong).unwrap().correct = Some(false);
            cases(&[run]).iter().map(|case| case.setups[1].against.unwrap().verdict).collect::<Vec<_>>()
        };
        assert_eq!(two_edits("S1"), [Verdict::Wrong; 2]);
        assert_eq!(two_edits("S0"), [Verdict::Wrong; 2], "there is nothing right to compare with");
    }

    #[test]
    fn every_case_has_a_name_of_its_own() {
        let named = |runs: &[Run]| cases(runs).into_iter().map(|case| case.name).collect::<Vec<_>>();
        let one = run(1, 1.0);
        assert_eq!(named(std::slice::from_ref(&one)), ["E1"]);
        let mut other = one.clone();
        (other.header.workload, other.header.mode) = ("zed@4567".into(), Mode::Fresh);
        other.samples.iter_mut().for_each(|it| it.edit = None);
        assert_eq!(named(&[one.clone(), other.clone()]), ["E1 on tiny", "fresh worktree on zed"]);
        other.samples.iter_mut().for_each(|it| (it.clients, it.arrival) = (1, Some(Arrival::Open)));
        let more = other.samples.iter().map(|it| Sample { clients: 8, ..it.clone() }).collect::<Vec<_>>();
        other.samples.extend(more);
        assert_eq!(named(&[other]), ["1 client", "8 clients"]);
        let again = Run { header: Header { run: "0008".into(), ..one.header.clone() }, ..one.clone() };
        assert_eq!(named(&[one, again]), ["E1 on tiny in 0007", "E1 on tiny in 0008"]);
    }

    #[test]
    fn what_does_not_count_changes_nothing() {
        let mut run = run(12, 0.5);
        let spoilt = |change: fn(&mut Sample)| {
            let mut sample = sample(12, "S1", 100.0);
            change(&mut sample);
            sample
        };
        run.samples.extend([
            spoilt(|it| it.warmup = true),
            spoilt(|it| (it.exit, it.correct) = (Some(1), None)),
            spoilt(|it| (it.ended, it.exit, it.correct) = (Ended::TimedOut, None, None)),
            spoilt(|it| (it.block, it.swap_delta_bytes) = (13, Some(4096))),
        ]);
        // The memory was moved during this block, so nothing of it counts.
        run.samples.push(sample(13, "S0", 100.0));
        let cases = cases(std::slice::from_ref(&run));
        let [s0, s1] = &cases[0].setups[..] else { panic!() };
        assert!(s1.latency.unwrap().median < 1.1 && s0.latency.unwrap().median < 2.1);
        let why: Vec<Counts> = s1.samples[12..].iter().map(|(_, counts)| *counts).collect();
        use Counts::{Failed, Swapped, Warmup};
        assert_eq!(why, [Warmup, Failed, Failed, Swapped]);
        assert_eq!(s0.samples[12].1, Swapped);
        assert_eq!(s1.against.unwrap().ratio.unwrap().blocks, 12);
    }

    #[test]
    fn a_failure_that_a_clean_build_has_too_is_an_answer() {
        let mut run = run(12, 0.5);
        run.samples.iter_mut().for_each(|it| it.exit = Some(101));
        assert_eq!(verdict(&run), Verdict::Faster);
        run.samples.iter_mut().for_each(|it| it.correct = None);
        assert_eq!(verdict(&run), Verdict::NothingToCompare);
    }

    #[test]
    fn what_works_in_the_background_costs_too() {
        let mut run = run(12, 1.0);
        for sample in run.samples.iter_mut().filter(|it| it.setup == "S1") {
            (sample.user_s, sample.system_s, sample.daemon_s) = (1.0, 0.5, Some(3.0));
        }
        assert_eq!(cases(std::slice::from_ref(&run))[0].setups[1].cpu_s, Some(4.5));
    }

    #[test]
    fn edits_and_numbers_of_clients_are_different_cases() {
        let mut run = run(12, 0.5);
        for sample in &mut run.samples {
            sample.clients = if sample.block % 2 == 0 { 1 } else { 4 };
            sample.arrival = (sample.clients == 4).then_some(Arrival::Closed);
            sample.edit = Some(if sample.block % 3 == 0 { "E2" } else { "E1" }.into());
        }
        run.header.edits.push(EditUsed { name: "E2".into(), back: false, varied: false });
        let cases = cases(std::slice::from_ref(&run));
        // With several clients the edits are mixed, as in real work.
        let names: Vec<_> = cases.iter().map(|case| (case.edit, case.clients)).collect();
        assert_eq!(names, [(Some("E1"), 1), (Some("E2"), 1), (None, 4)]);
    }

    #[test]
    fn a_hundred_samples_tell_the_95th_percentile_and_the_throughput() {
        let mut run = run(1, 1.0);
        // Four clients build 25 times each, one build every second and a half, in a block.
        run.samples = (0..100)
            .map(|number| {
                let started_s = 1.5 * f64::from(number / 4);
                let sample = sample(0, "S0", 0.5 + 0.001 * f64::from(number));
                let arrival = Some(Arrival::Closed);
                Sample { clients: 4, client: number as usize % 4, arrival, started_s, ..sample }
            })
            .collect();
        let cases = cases(std::slice::from_ref(&run));
        let row = &cases[0].setups[0];
        assert!((row.p95.unwrap() - 0.594).abs() < 0.001, "{:?}", row.p95);
        // The last one starts at 36 s and ends 0.599 s after.
        assert!((row.per_minute.unwrap() - 100.0 * 60.0 / 36.599).abs() < 0.01, "{:?}", row.per_minute);
        assert!((waits(&run).unwrap().median - 0.952).abs() < 0.002, "{:?}", waits(&run));
    }

    #[test]
    fn all_the_cases_are_summed_up_unless_one_was_wrong() {
        let mut runs = [run(12, 0.5), run(12, 2.0)];
        let (mean, count) = overall(&compared(&cases(&runs), "S1", "S0")).unwrap();
        assert!((mean - 1.0).abs() < 0.03 && count == 2, "{mean}");
        assert_eq!(overall(&compared(&cases(&runs), "S0", "S0")), None);
        // What cannot be said of one case cannot be said of all of them together.
        runs[1].samples.truncate(6);
        assert_eq!(overall(&compared(&cases(&runs), "S1", "S0")).map(|(_, count)| count), Some(1));
        runs[1].samples[3].correct = Some(false);
        assert_eq!(overall(&compared(&cases(&runs), "S1", "S0")), None);
    }
}
