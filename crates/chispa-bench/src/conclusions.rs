//! What follows from some runs, in sentences, and what forbids to conclude anything.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};

use crate::launch;
use crate::prices;
use crate::results::{EditUsed, Run};
use crate::scenario::Mode;
use crate::stats::BLOCKS_TO_COMPARE;
use crate::summary::{self, Against, Case, Counts, Verdict};
use crate::words::{several, times};

/// Sentences for a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conclusions {
    /// What spoils the runs or their results. It is said first.
    pub warnings: Vec<String>,
    /// How each setup compares with the baseline. If it answers before stock Rust has confirmed it, both waits are
    /// here.
    pub comparisons: Vec<String>,
}

impl Conclusions {
    /// Draws them from some runs and from their cases.
    pub fn of(runs: &[Run], cases: &[Case]) -> Self {
        let setups =
            runs.iter().flat_map(|run| run.header.setups.iter().map(move |setup| (setup, &run.header.baseline)));
        let pairs: BTreeSet<(&str, &str)> =
            setups.map(|(setup, baseline)| (setup.name.as_str(), baseline.as_str())).collect();
        let pairs = pairs.into_iter().filter(|(setup, baseline)| setup != baseline);
        Self {
            warnings: runs.iter().flat_map(|run| warnings(run, cases)).collect(),
            comparisons: pairs.flat_map(|(setup, baseline)| compare(setup, baseline, cases)).collect(),
        }
    }
}

impl fmt::Display for Conclusions {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        let warnings = self.warnings.iter().map(|warning| format!("warning: {warning}"));
        let lines: Vec<String> = warnings.chain(self.comparisons.iter().cloned()).collect();
        out.write_str(&lines.join("\n"))
    }
}

fn compare(setup: &str, baseline: &str, cases: &[Case]) -> Vec<String> {
    let both = format!("{setup} against {baseline}");
    let answered = summary::compared(cases, setup, baseline);
    let confirmed = prices::confirmed(cases, setup, baseline);
    if confirmed.is_empty() {
        return vec![say(&both, &answered)];
    }
    vec![
        say(&format!("{both}, until it answers"), &answered),
        say(&format!("{both}, until stock Rust has confirmed it"), &confirmed),
    ]
}

/// "S1 against S0. Faster: E1, E2. Slower: E9."
fn say(what: &str, compared: &[(&str, Against)]) -> String {
    let mut found: BTreeMap<Verdict, Vec<&str>> = BTreeMap::new();
    for (name, against) in compared {
        found.entry(against.verdict).or_default().push(name);
    }
    let mut text = format!("{what}.");
    if found.is_empty() {
        return text + " There is nothing to compare.";
    }
    for (verdict, names) in &found {
        let verdict = verdict.to_string();
        let (first, rest) = verdict.split_at(1);
        let _ = write!(text, " {}{rest}: {}.", first.to_uppercase(), names.join(", "));
    }
    if found.keys().all(|verdict| verdict.is_known() && *verdict != Verdict::Slower) {
        text += " Nothing got slower.";
    }
    if let Some((mean, count)) = summary::overall(compared).filter(|(_, count)| *count > 1) {
        let _ = write!(text, " Over the {count} cases it takes {} as long, by the geometric mean.", times(mean));
    }
    text
}

fn warnings(run: &Run, cases: &[Case]) -> Vec<String> {
    let header = &run.header;
    let mut found = Vec::new();
    for setup in &header.setups {
        let samples = || run.samples.iter().filter(|it| it.setup == setup.name);
        let wrong = samples().filter(|it| it.correct == Some(false)).count();
        if wrong > 0 {
            found.push(format!(
                "{} gave {}: stock Rust does something else. Its speed means nothing until that is solved.",
                setup.name,
                several(wrong, "wrong result"),
            ));
        }
        let rows = cases.iter().filter(|case| std::ptr::eq(case.run, run)).flat_map(|case| &case.setups);
        let counts =
            rows.filter(|row| row.setup.name == setup.name).flat_map(|row| &row.samples).map(|(_, counts)| counts);
        let failed = counts.filter(|counts| **counts == Counts::Failed).count();
        if failed > 0 {
            let builds = several(samples().filter(|it| !it.warmup).count(), "build");
            let they = if failed == 1 { "It does" } else { "They do" };
            found.push(format!("{} failed or took too long in {failed} of {builds}. {they} not count.", setup.name));
        }
        let linkers: BTreeSet<&str> = samples().filter_map(|it| it.linker.as_deref()).collect();
        for linker in linkers.into_iter().filter(|linker| !launch::is_apples(linker)) {
            found.push(format!("{} links with {linker}, which is not Apple's linker.", setup.name));
        }
    }
    if !header.checked {
        found.push("Nobody checked whether the results are right: the scenario does not say how.".into());
    }
    if !header.noise.is_empty() {
        found.push(format!("The machine was not quiet, so this supports no claim: {}.", header.noise.join("; ")));
    } else if run.samples.iter().any(|it| it.noisy) {
        found.push("Some samples are marked as noisy, so this supports no claim.".into());
    }
    let blocks: BTreeSet<usize> = run.samples.iter().filter(|it| !it.warmup).map(|it| it.block).collect();
    if blocks.len() < header.blocks {
        found.push(format!("It stopped early: it has {} of {} blocks.", blocks.len(), header.blocks));
    }
    if header.blocks < BLOCKS_TO_COMPARE {
        let planned = header.blocks;
        found.push(format!("It takes {BLOCKS_TO_COMPARE} blocks to compare medians, and {planned} were planned."));
    }
    if run.cut {
        found.push("The last line of the file was cut short, so that sample is not here.".into());
    }
    let swapped: BTreeSet<usize> =
        run.samples.iter().filter(|it| it.swap_delta_bytes > Some(0)).map(|it| it.block).collect();
    if !swapped.is_empty() {
        let blocks = several(swapped.len(), "block");
        found.push(format!("The machine moved memory to the disk in {blocks}. That does not count."));
    }
    // A life starts from an empty store.
    let same = |edit: &&EditUsed| header.mode != Mode::Life && !edit.varied && !edit.back;
    for edit in header.edits.iter().filter(same) {
        found.push(format!(
            "{} was the same change in every block, so whatever keeps old results had seen it from the second block on.",
            edit.name
        ));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::{Ended, Sample};
    use crate::summary::tests::run;

    fn of(runs: &[Run]) -> Conclusions {
        Conclusions::of(runs, &summary::cases(runs))
    }

    /// The same run with another edit that S1 changes by this ratio.
    fn with_e9(mut run: Run, ratio: f64) -> Run {
        run.header.edits.push(EditUsed { name: "E9".into(), back: false, varied: true });
        let more = summary::tests::run(12, ratio).samples;
        run.samples.extend(more.into_iter().map(|it| Sample { edit: Some("E9".into()), ..it }));
        run
    }

    #[test]
    fn it_says_which_edits_got_slower() {
        let both = of(&[with_e9(run(12, 0.5), 1.4)]);
        assert_eq!(both.warnings, [""; 0]);
        let [sentence] = &both.comparisons[..] else { panic!("{both:?}") };
        assert!(
            sentence.starts_with("S1 against S0. Faster: E1. Slower: E9. Over the 2 cases it takes "),
            "{sentence}"
        );
        assert_eq!(of(&[run(12, 0.5)]).comparisons, ["S1 against S0. Faster: E1. Nothing got slower."]);
        let same = "S1 against S0. No difference shown: E1. Nothing got slower.";
        assert_eq!(of(&[run(12, 1.0)]).comparisons, [same]);
    }

    #[test]
    fn whoever_answers_before_stock_rust_is_compared_twice() {
        let mut run = run(12, 0.5);
        run.header.setups[1].confirm = Some(vec!["chispa".into(), "wait".into()]);
        run.samples.iter_mut().filter(|it| it.setup == "S1").for_each(|it| it.confirmed_s = Some(4.0));
        let both = [
            "S1 against S0, until it answers. Faster: E1. Nothing got slower.",
            "S1 against S0, until stock Rust has confirmed it. Slower: E1.",
        ];
        assert_eq!(of(&[run]).comparisons, both);
    }

    #[test]
    fn what_is_not_known_is_not_said_to_be_fine() {
        let mut half = with_e9(run(12, 0.5), 0.5);
        half.samples.retain(|it| it.edit.as_deref() != Some("E9") || it.block < 3);
        assert_eq!(of(&[half]).comparisons, ["S1 against S0. Faster: E1. Too few blocks to tell: E9."]);
        assert_eq!(of(&[run(0, 1.0)]).comparisons, ["S1 against S0. There is nothing to compare."]);
    }

    #[test]
    fn a_wrong_result_leaves_nothing_else_to_say() {
        let mut wrong = with_e9(run(12, 0.5), 0.5);
        wrong.samples[5].correct = Some(false);
        let said = of(&[wrong]);
        assert!(said.warnings[0].starts_with("S1 gave 1 wrong result"), "{said:?}");
        assert_eq!(said.comparisons, ["S1 against S0. Wrong results: E1, E9."]);
    }

    #[test]
    fn a_machine_that_is_not_quiet_supports_no_claim() {
        let mut noisy = run(12, 0.5);
        noisy.header.noise = vec!["others use 9.0 of the 16 processors".into(), "the lid is closed".into()];
        noisy.samples.iter_mut().for_each(|it| it.noisy = true);
        let said = of(&[noisy]);
        assert!(said.warnings[0].contains("others use 9.0 of the 16 processors; the lid is closed"), "{said:?}");
        assert_eq!(said.comparisons, ["S1 against S0. The machine was not quiet: E1."]);
    }

    #[test]
    fn samples_can_be_noisy_without_a_known_reason() {
        let mut noisy = run(12, 0.5);
        noisy.samples[20].noisy = true;
        assert_eq!(of(&[noisy]).warnings, ["Some samples are marked as noisy, so this supports no claim."]);
    }

    #[test]
    fn whatever_is_missing_is_said() {
        let mut short = run(4, 0.5);
        short.cut = true;
        let warnings = of(&[short]).warnings;
        assert!(warnings[0].contains("4 of 10 blocks") && warnings[1].contains("last line"), "{warnings:?}");

        let warns = |change: fn(&mut Run), because: &str| {
            let mut run = run(12, 0.5);
            change(&mut run);
            let warnings = of(&[run]).warnings;
            assert!(warnings.len() == 1 && warnings[0].contains(because), "{because}: {warnings:?}");
        };
        warns(|run| run.header.checked = false, "Nobody checked");
        warns(|run| run.header.edits[0].varied = false, "the same change in every block");
        warns(|run| run.samples[4].swap_delta_bytes = Some(1), "1 block");
        warns(|run| run.header.blocks = 3, "3 were planned");
    }

    #[test]
    fn failures_are_not_passed_over() {
        let mut run = run(12, 0.5);
        (run.samples[1].exit, run.samples[1].correct) = (Some(101), None);
        (run.samples[3].ended, run.samples[3].exit, run.samples[3].correct) = (Ended::TimedOut, None, None);
        assert_eq!(of(&[run]).warnings, ["S1 failed or took too long in 2 of 12 builds. They do not count."]);
    }

    #[test]
    fn a_linker_that_is_not_the_one_of_apple_is_marked() {
        let mut run = run(12, 0.5);
        for sample in &mut run.samples {
            sample.linker = Some(if sample.setup == "S1" { "LLD 21.1" } else { "LD 27037.1" }.into());
        }
        assert_eq!(of(&[run]).warnings, ["S1 links with LLD 21.1, which is not Apple's linker."]);
    }

    #[test]
    fn it_can_be_read_in_a_terminal() {
        let mut run = run(12, 0.5);
        run.header.checked = false;
        assert_eq!(
            of(&[run]).to_string(),
            "warning: Nobody checked whether the results are right: the scenario does not say how.\n\
             S1 against S0. Faster: E1. Nothing got slower."
        );
    }
}
