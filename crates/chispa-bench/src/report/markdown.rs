//! The same as tables of Markdown, for the documentation. What costs more than the baseline comes before everything
//! else.

use std::fmt::Write;

use super::tables::{facts, left_out};
use crate::prices::{Paid, Price, paid};
use crate::results::Run;
use crate::stats::Ratio;
use crate::summary::{Case, Verdict};
use crate::words::{several, times};

/// Writes the tables of some runs.
pub fn markdown(runs: &[Run], cases: &[Case]) -> String {
    let mut page = what_costs_more(cases);
    for run in runs {
        page += &everything(run, cases);
    }
    page.extend(runs.iter().map(conditions));
    page
}

/// Whatever takes more than with the baseline, the worst first.
fn what_costs_more(cases: &[Case]) -> String {
    let mut found: Vec<(f64, Vec<String>)> = Vec::new();
    for (case, price) in cases.iter().flat_map(|case| Price::ALL.map(|price| (case, price))) {
        let all = paid(case, price);
        let baseline = case.setups.iter().position(|it| it.setup.name == case.run.header.baseline);
        let Some(stock) = baseline.and_then(|at| all[at]) else { continue };
        for (row, ours) in case.setups.iter().zip(&all) {
            let Some((ours, against)) = ours.as_ref().and_then(|it| Some((it, it.against?))) else { continue };
            let Some(ratio) = against.ratio.filter(|_| against.verdict == Verdict::Slower) else { continue };
            let [stock, ours] = [&stock, ours].map(|it| amount(price, it));
            let cells = [case.name.clone(), price.to_string(), row.setup.name.clone(), ours, stock, said(ratio)];
            found.push((ratio.value, cells.into()));
        }
    }
    found.sort_by(|one, other| other.0.total_cmp(&one.0));
    let mut section = String::from("### What costs more\n\n");
    if found.is_empty() {
        return section + "Nothing that these samples can show.\n\n";
    }
    let titles = ["Step", "What", "With", "It takes", "Without", "Times as much"];
    section += &table(&titles.map(str::to_owned), found.into_iter().map(|it| it.1));
    section
}

/// A table for each thing that people pay, with a row for each step and the baseline first.
fn everything(run: &Run, cases: &[Case]) -> String {
    let header = &run.header;
    let mut section = format!("### {}, `{}`\n\n{}\n\n", header.run, header.workload, header.question);
    let ours: Vec<&Case> = cases.iter().filter(|it| std::ptr::eq(it.run, run)).collect();
    // The others are compared with it.
    let mut order: Vec<usize> = (0..header.setups.len()).collect();
    order.sort_by_key(|at| header.setups[*at].name != header.baseline);
    for price in Price::ALL {
        if price == Price::Certainty && header.setups.iter().all(|it| it.confirm.is_none()) {
            continue;
        }
        let mut titles = vec!["Step".to_owned()];
        for setup in order.iter().map(|at| &header.setups[*at]) {
            titles.push(setup.name.clone());
            titles.extend((setup.name != header.baseline).then(|| format!("Against {}", header.baseline)));
        }
        let row = |case: &&Case| {
            let all = paid(case, price);
            let cells = order.iter().flat_map(|at| cells(price, all[*at].as_ref(), case.setups[*at].against.is_some()));
            [case.name.clone()].into_iter().chain(cells).collect()
        };
        let _ = write!(section, "**{price}**\n\n{}", table(&titles, ours.iter().map(row)));
    }
    let left_out: Vec<String> = ours
        .iter()
        .flat_map(|case| left_out(&case.setups).into_iter().map(|it| format!("{}: {it}", case.name)))
        .collect();
    let blocks = several(header.blocks, "block");
    let _ = writeln!(section, "{blocks} after {} to warm up, with the seed {}.", header.warmup, header.seed);
    section.extend(left_out.iter().map(|it| format!("{it}\n")));
    section + "\n"
}

/// What a setup pays, and what that is against the baseline if it is another one.
fn cells(price: Price, paid: Option<&Paid>, is_compared: bool) -> Vec<String> {
    let own = paid.map_or_else(|| "not seen".to_owned(), |it| amount(price, it));
    let against = paid.and_then(|it| it.against).map(|it| match (it.verdict, it.ratio) {
        (Verdict::Faster | Verdict::Slower, Some(ratio)) => format!("**{}**", said(ratio)),
        (verdict, Some(ratio)) => format!("{}, {verdict}", said(ratio)),
        (verdict, None) => verdict.to_string(),
    });
    [own].into_iter().chain(is_compared.then(|| against.unwrap_or_default())).collect()
}

/// `7.17 s (7.02 to 7.35 s)`
fn amount(price: Price, paid: &Paid) -> String {
    let [median, q1, q3] = [paid.spread.median, paid.spread.q1, paid.spread.q3].map(|it| price.say(it));
    format!("{median} ({q1} to {q3})")
}

fn said(ratio: Ratio) -> String {
    format!("{} ({:.2} to {:.2})", times(ratio.value), ratio.low, ratio.high)
}

/// Everything that another person needs to know to disagree.
fn conditions(run: &Run) -> String {
    let rows = facts(run).into_iter().map(Vec::from);
    format!("### Where {} was measured\n\n{}", run.header.run, table(&["", ""].map(str::to_owned), rows))
}

fn table(titles: &[String], rows: impl Iterator<Item = Vec<String>>) -> String {
    let line = |cells: &[String]| format!("| {} |\n", cells.iter().map(|it| cell(it)).collect::<Vec<_>>().join(" | "));
    let mut table = line(titles) + &format!("|{}\n", " --- |".repeat(titles.len()));
    table.extend(rows.map(|it| line(&it)));
    table + "\n"
}

/// Names come from people, and here they are only text.
fn cell(text: &str) -> String {
    text.trim_end().replace('|', "\\|").replace('<', "&lt;").replace('\n', "<br>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::summary;
    use crate::summary::tests::run;

    fn page(runs: &[Run]) -> String {
        markdown(runs, &summary::cases(runs))
    }

    #[test]
    fn what_costs_more_comes_first_and_the_worst_of_it_before_the_rest() {
        let mut run = run(12, 0.5);
        for it in run.samples.iter_mut().filter(|it| it.setup == "S1") {
            // It answers in half of the time, with three times the processor and ten times the disk.
            (it.machine_s, it.disk_delta_bytes) = (Some(6.0), Some(1000));
        }
        run.samples.iter_mut().filter(|it| it.setup == "S0").for_each(|it| it.disk_delta_bytes = Some(100));
        let page = page(&[run]);
        let first = page.split("### ").nth(1).unwrap();
        let [disk, processor] = ["on the disk", "Processor time"].map(|it| first.find(it).unwrap());
        assert!(first.starts_with("What costs more") && disk < processor, "{first}");
        assert!(first.contains("| E1 | More on the disk than before the first step | S1 | 1.00 kB ("), "{first}");
        assert!(first.contains("| 10.00 times (10.00 to 10.00) |"), "{first}");
        assert!(!first.contains("Wait until"), "it waits less: {first}");
    }

    #[test]
    fn every_amount_has_its_spread_and_nothing_is_called_a_difference_without_reason() {
        let few = page(&[run(9, 0.5)]);
        assert!(few.contains("Nothing that these samples can show."), "{few}");
        assert!(few.contains("too few blocks to tell") && !few.contains("**0."), "{few}");
        let enough = page(&[run(12, 0.5)]);
        let row = enough.lines().find(|it| it.starts_with("| E1 | ")).unwrap();
        let cells: Vec<&str> = row.split(" | ").collect();
        assert!(cells[1].contains(" s (") && cells[1].contains(" to "), "{row}");
        assert!(cells[3].starts_with("**0.5") && cells[3].contains(" to "), "{row}");
    }

    #[test]
    fn what_was_not_seen_is_not_a_nought() {
        let mut run = run(12, 0.5);
        run.samples.iter_mut().for_each(|it| it.peak_footprint_bytes = None);
        let page = page(&[run]);
        let memory = page.split("**Memory of everything at its highest**").nth(1).unwrap();
        assert!(memory.lines().nth(4).unwrap().starts_with("| E1 | not seen | not seen | "), "{memory}");
    }

    #[test]
    fn when_nobody_confirms_later_there_is_only_one_wait() {
        let mut run = run(12, 0.5);
        const LATER: &str = "**Wait until stock Rust has confirmed it**";
        assert!(!page(std::slice::from_ref(&run)).contains(LATER));
        run.header.setups[1].confirm = Some(vec!["chispa".into(), "wait".into()]);
        assert!(page(&[run]).contains(LATER));
    }

    #[test]
    fn it_says_where_it_was_measured_and_names_are_only_text() {
        let mut run = run(12, 0.5);
        run.header.setups[1].name = "a|b <i>".into();
        run.samples.iter_mut().filter(|it| it.setup == "S1").for_each(|it| it.setup = "a|b <i>".into());
        let page = page(&[run]);
        assert!(page.contains("a\\|b &lt;i>") && page.contains("### Where 0007 was measured"), "{page}");
    }
}
