//! The drawings of the report. A tooltip says what each mark is, and the tables have the same numbers.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::ops::Range;

use super::escape;
use super::tables::ended;
use crate::results::Sample;
use crate::summary::{Case, Counts, Row, Verdict};
use crate::words::{seconds, times};

const WIDTH: f64 = 960.0;
/// Room for the numbers at the right end of each row.
const RIGHT: f64 = 96.0;
/// Room for the numbers of the axis.
const AXIS: f64 = 30.0;

/// Every sample of a case: one row for each setup, from left to right by time and from top to bottom by
/// block, so that a machine that gets slower is seen as a slope.
pub(super) fn strips(case: &Case) -> String {
    let most = case.setups.iter().map(|row| row.samples.len()).max().unwrap_or(0);
    // Enough for the marks not to hide each other.
    let band = (most as f64 * 0.3).clamp(28.0, 84.0);
    let row_height = band + 20.0;
    let left = left_margin(case.setups.iter().map(|row| row.setup.name.as_str()));
    let end = longest(case);
    let x = |time: f64| left + (time / end).min(1.0) * (WIDTH - left - RIGHT);
    let height = row_height * case.setups.len() as f64 + AXIS;
    let mut plot = open(height, "Seconds that each build took, by setup");
    grid(&mut plot, &ticks(end), x, 4.0..height - AXIS, |time| tick_label(time, end));
    let _ = writeln!(plot, "<text class=\"note\" x=\"{WIDTH}\" y=\"{:.1}\">median</text>", height - AXIS + 18.0);
    let blocks = case.setups.iter().flat_map(|row| &row.samples).map(|(it, _)| it.block).max().unwrap_or(0);
    for (number, row) in case.setups.iter().enumerate() {
        let middle = row_height * (number as f64 + 0.5);
        let mark = |(sample, counts): &(&Sample, Counts)| {
            let y = middle + band * (sample.block as f64 / blocks.max(1) as f64 - 0.5);
            let shape = shape(*counts, x(sample.latency_s), y);
            format!("<g data-sample data-tip=\"{}\">{shape}</g>\n", escape(&tip(sample)))
        };
        // What is drawn last is what nobody can miss.
        let (wrong, rest): (Vec<_>, Vec<_>) = row.samples.iter().partition(|(_, counts)| *counts == Counts::Wrong);
        let _ = writeln!(plot, "<text x=\"0\" y=\"{:.1}\">{}</text>", middle + 4.0, escape(&row.setup.name));
        let (top, bottom) = (middle - band / 2.0 - 5.0, middle + band / 2.0 + 5.0);
        if let Some(spread) = row.latency {
            let (from, to) = (x(spread.q1), x(spread.q3));
            let (width, height) = ((to - from).max(1.0), bottom - top);
            let _ = writeln!(
                plot,
                "<rect class=\"quartiles\" x=\"{from:.1}\" y=\"{top:.1}\" width=\"{width:.1}\" height=\"{height:.1}\" rx=\"2\"/>"
            );
        }
        plot.extend(rest.into_iter().map(mark));
        if let Some(spread) = row.latency {
            let _ = writeln!(
                plot,
                "<line class=\"median\" x1=\"{at:.1}\" x2=\"{at:.1}\" y1=\"{top:.1}\" y2=\"{bottom:.1}\"/>\n\
                 <text class=\"value\" x=\"{WIDTH}\" y=\"{:.1}\">{}</text>",
                middle + 4.0,
                seconds(spread.median),
                at = x(spread.median),
            );
        }
        plot.extend(wrong.into_iter().map(mark));
    }
    plot + "</svg></div>\n"
}

fn tip(sample: &Sample) -> String {
    let mut tip = format!("{}\n{}, block {}", seconds(sample.latency_s), sample.setup, sample.block);
    if let Some(edit) = &sample.edit {
        let _ = write!(tip, ", {edit}");
    }
    if sample.clients > 1 {
        let _ = write!(tip, ", client {}, {} at once", sample.client, sample.clients);
    }
    let _ = write!(tip, "\nended {}", ended(sample));
    let notes = [(sample.warmup, "warm-up"), (sample.correct == Some(false), "WRONG"), (sample.noisy, "noisy")];
    for (_, note) in notes.iter().filter(|(is_so, _)| *is_so) {
        let _ = write!(tip, ", {note}");
    }
    tip
}

fn shape(counts: Counts, x: f64, y: f64) -> String {
    match counts {
        Counts::Yes => format!("<circle class=\"counts\" cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"4.5\"/>"),
        Counts::Warmup | Counts::Swapped => format!("<circle class=\"out\" cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"3.5\"/>"),
        Counts::Failed | Counts::Superseded => {
            format!("<path class=\"failed\" d=\"M{x:.1} {y:.1}m-4 -4l8 8m0 -8l-8 8\"/>")
        }
        Counts::Wrong => format!("<path class=\"wrong\" d=\"M{x:.1} {y:.1}m0 -6.5l6.5 6.5l-6.5 6.5l-6.5 -6.5z\"/>"),
    }
}

/// What the marks mean. Only those that there are.
pub(super) fn legend(cases: &[Case]) -> String {
    let samples = cases.iter().flat_map(|case| &case.setups).flat_map(|row| &row.samples);
    let there_are: BTreeSet<Counts> = samples.map(|(_, counts)| *counts).collect();
    let mean = |kinds: &[Counts], meaning: &str| {
        let is_there = kinds.iter().any(|kind| there_are.contains(kind));
        is_there.then(|| key("", &shape(kinds[0], 8.0, 8.0), meaning))
    };
    let median = "<rect class=\"quartiles\" x=\"1\" y=\"1\" width=\"14\" height=\"14\" rx=\"2\"/>\
                  <line class=\"median\" x1=\"8\" x2=\"8\" y1=\"1\" y2=\"15\"/>";
    let keys = [
        mean(&[Counts::Yes], "a sample that counts"),
        mean(&[Counts::Yes], "").map(|_| key("", median, "median and quartiles")),
        mean(&[Counts::Warmup, Counts::Swapped], "a warm-up, or a block with swap: it does not count"),
        mean(&[Counts::Failed, Counts::Superseded], "failed, took too long or nobody waited for it"),
        mean(&[Counts::Wrong], "a wrong result"),
        mean(&[Counts::Yes], "")
            .map(|_| "<span>In each row the first block is at the top and the last one at the bottom.</span>".into()),
    ];
    format!("<p class=\"legend\">{}</p>\n", keys.into_iter().flatten().collect::<String>())
}

fn key(class: &str, mark: &str, meaning: &str) -> String {
    let svg = format!("<svg class=\"{class}\" width=\"16\" height=\"16\" aria-hidden=\"true\">{mark}</svg>");
    format!("<span>{svg} {meaning}</span>")
}

/// How each setup compares with the baseline in each case, with its interval. The scale is logarithmic,
/// because half and double are equally far from the same.
pub(super) fn ratios(cases: &[Case]) -> String {
    let rows: Vec<(String, &Row)> = cases
        .iter()
        .flat_map(|case| case.setups.iter().map(|row| (format!("{}, {}", case.name, row.setup.name), row)))
        .filter(|(_, row)| row.against.is_some_and(|against| against.ratio.is_some()))
        .collect();
    if rows.len() < 2 {
        return String::new();
    }
    let bounds = rows.iter().filter_map(|(_, row)| row.against?.ratio).map(|ratio| (ratio.low, ratio.high));
    let (low, high) = bounds.fold((0.95, 1.05), |(low, high): (f64, f64), it| (low.min(it.0), high.max(it.1)));
    let (low, high) = (low / 1.03, high * 1.03);
    let left = left_margin(rows.iter().map(|(name, _)| name.as_str()));
    let x = |ratio: f64| left + (ratio / low).ln() / (high / low).ln() * (WIDTH - left - RIGHT);
    let (top, row_height) = (18.0, 26.0);
    let bottom = top + row_height * rows.len() as f64;
    let mut plot = open(bottom + AXIS, "Time of each setup divided by that of the baseline");
    grid(&mut plot, &ratio_ticks(low, high), x, top..bottom, |tick| format!("{tick}"));
    let _ = writeln!(
        plot,
        "<line class=\"same\" x1=\"{at:.1}\" x2=\"{at:.1}\" y1=\"{top}\" y2=\"{bottom:.1}\"/>\n\
         <text class=\"tick\" x=\"{at:.1}\" y=\"11\">the baseline</text>",
        at = x(1.0),
    );
    for (number, (name, row)) in rows.iter().enumerate() {
        let Some((ratio, verdict)) = row.against.and_then(|it| Some((it.ratio?, it.verdict))) else { continue };
        let y = top + row_height * (number as f64 + 0.5);
        let tip = format!("{}\n{name}\n{:.2} to {:.2}: {verdict}", times(ratio.value), ratio.low, ratio.high);
        let _ = writeln!(
            plot,
            "<text x=\"0\" y=\"{:.1}\">{}</text>\n<g class=\"{}\" data-tip=\"{}\">\
             <line x1=\"{:.1}\" x2=\"{:.1}\" y1=\"{y:.1}\" y2=\"{y:.1}\"/><circle cx=\"{:.1}\" cy=\"{y:.1}\" r=\"5\"/></g>\n\
             <text class=\"value\" x=\"{WIDTH}\" y=\"{:.1}\">{}</text>",
            y + 4.0,
            escape(name),
            class(verdict),
            escape(&tip),
            x(ratio.low),
            x(ratio.high),
            x(ratio.value),
            y + 4.0,
            times(ratio.value),
        );
    }
    let dot = "<circle cx=\"8\" cy=\"8\" r=\"5\"/>";
    let keys = [
        key(class(Verdict::Faster), dot, "faster"),
        key(class(Verdict::Slower), dot, "slower"),
        key(class(Verdict::NoDifference), dot, "no difference shown, or nothing can be said"),
        "<span>The line is the 95% interval.</span>".into(),
    ];
    format!(
        "<section>\n<h2>Against the baseline</h2>\n<p class=\"legend\">{}</p>\n{plot}</svg></div>\n</section>\n",
        keys.concat()
    )
}

fn class(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Faster => "faster",
        Verdict::Slower => "slower",
        _ => "unsaid",
    }
}

fn open(height: f64, label: &str) -> String {
    format!(
        "<div class=\"wide\"><svg class=\"plot\" viewBox=\"0 0 {WIDTH} {height:.1}\" role=\"img\" aria-label=\"{label}\">\n"
    )
}

fn grid(plot: &mut String, ticks: &[f64], x: impl Fn(f64) -> f64, y: Range<f64>, label: impl Fn(f64) -> String) {
    for tick in ticks {
        let _ = writeln!(
            plot,
            "<line class=\"grid\" x1=\"{at:.1}\" x2=\"{at:.1}\" y1=\"{:.1}\" y2=\"{:.1}\"/>\n\
             <text class=\"tick\" x=\"{at:.1}\" y=\"{:.1}\">{}</text>",
            y.start,
            y.end,
            y.end + 18.0,
            label(*tick),
            at = x(*tick),
        );
    }
}

/// Enough for the longest name.
fn left_margin<'a>(names: impl Iterator<Item = &'a str>) -> f64 {
    let longest = names.map(|name| name.chars().count()).max().unwrap_or(0);
    (longest as f64 * 7.0 + 20.0).min(WIDTH / 2.0)
}

/// Where the axis ends. What took too long is drawn there and does not squeeze the rest.
fn longest(case: &Case) -> f64 {
    let samples = || case.setups.iter().flat_map(|row| &row.samples);
    let of = |all: bool| {
        let times = samples().filter(|(_, counts)| all || !matches!(counts, Counts::Failed | Counts::Superseded));
        times.map(|(sample, _)| sample.latency_s).fold(0.0, f64::max)
    };
    let longest = if of(false) > 0.0 { of(false) } else { of(true) };
    if longest > 0.0 { longest * 1.05 } else { 1.0 }
}

/// Round numbers from 0 on, between four and ten of them.
fn ticks(end: f64) -> Vec<f64> {
    let step = step(end);
    (0..).map(|number| f64::from(number) * step).take_while(|tick| *tick <= end).collect()
}

fn step(end: f64) -> f64 {
    let size = 10_f64.powf((end / 4.0).log10().floor());
    [5.0, 2.0, 1.0].into_iter().map(|times| times * size).find(|step| end / step >= 4.0).unwrap_or(size)
}

fn tick_label(time: f64, end: f64) -> String {
    let decimals = (-step(end).log10().floor()).max(0.0) as usize;
    format!("{time:.decimals$} s")
}

/// Round ratios: every tenth if there is room for the numbers, and if not 1, 2, 5, 10...
fn ratio_ticks(low: f64, high: f64) -> Vec<f64> {
    let tenths: Vec<f64> = (1..=30).map(|tenth| f64::from(tenth) / 10.0).collect();
    let sizes = [1000.0, 100.0, 10.0, 1.0, 0.1, 0.01, 0.001];
    let rest: Vec<f64> = sizes.into_iter().flat_map(|size| [1.0, 2.0, 5.0].map(|digit| digit / size)).collect();
    let inside = |ticks: Vec<f64>| ticks.into_iter().filter(|tick| (low..=high).contains(tick)).collect::<Vec<_>>();
    let has_room = |two: &[f64]| (two[1] / two[0]).ln() / (high / low).ln() > 0.05;
    let tenths = inside(tenths);
    if !tenths.is_empty() && tenths.windows(2).all(has_room) { tenths } else { inside(rest) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::summary;
    use crate::summary::tests::run;

    #[test]
    fn the_axis_has_a_few_round_numbers() {
        for (end, expected) in [(1.0, 6), (0.37, 8), (9.9, 5), (43.0, 5), (600.0, 7), (0.0021, 5)] {
            let ticks = ticks(end);
            assert_eq!(ticks.len(), expected, "{end}: {ticks:?}");
            assert_eq!(ticks[0], 0.0);
        }
        assert_eq!(tick_label(0.4, 1.0), "0.4 s");
        assert_eq!(tick_label(0.15, 0.37), "0.15 s");
        assert_eq!(tick_label(100.0, 600.0), "100 s");
    }

    #[test]
    fn ratios_have_round_numbers_too() {
        assert_eq!(ratio_ticks(0.67, 1.15), [0.7, 0.8, 0.9, 1.0, 1.1]);
        assert_eq!(ratio_ticks(0.3, 4.0), [0.5, 1.0, 2.0]);
        assert_eq!(ratio_ticks(0.04, 1.2), [0.05, 0.1, 0.2, 0.5, 1.0]);
    }

    #[test]
    fn nobody_can_miss_a_wrong_result() {
        let mut run = run(12, 0.5);
        run.samples[1].correct = Some(false);
        let runs = [run];
        let page = strips(&summary::cases(&runs)[0]);
        assert!(page.rfind("class=\"wrong\"") > page.rfind("class=\"counts\""), "it is drawn over the others");
    }
}
