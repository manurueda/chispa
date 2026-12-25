//! The tables of the report: every number behind the drawings.

use std::fmt::Write;

use serde_json::Value;

use super::escape;
use crate::prices::{Price, paid};
use crate::results::{Ended, Run, Sample};
use crate::stats;
use crate::summary::{self, Against, Case, Counts, Row};
use crate::words::{bytes, seconds, spread, times};

/// What each setup did in a case. A column is there if it has something to say.
pub(super) fn case(case: &Case) -> String {
    type Column<'a> = (&'a str, &'a dyn Fn(&Row) -> Option<String>);
    let ratio = |row: &Row| row.against.and_then(|against: Against| against.ratio);
    // What goes on behind is not in the time of any command.
    let [certainty, processor] = [Price::Certainty, Price::Processor].map(|price| {
        let paid = paid(case, price);
        move |row: &Row| {
            let at = case.setups.iter().position(|it| it.setup.name == row.setup.name)?;
            Some(price.say(paid[at]?.spread.median))
        }
    });
    let confirms = case.setups.iter().any(|row| row.setup.confirm.is_some());
    let columns: [Column; 14] = [
        ("Samples that count", &|row| Some(format!("{} of {}", count(row, Counts::Yes), row.samples.len()))),
        ("Median", &|row| Some(seconds(row.latency?.median))),
        ("Quartiles", &|row| Some(format!("{} to {}", seconds(row.latency?.q1), seconds(row.latency?.q3)))),
        ("95th percentile", &|row| row.p95.map(seconds)),
        ("Against the baseline", &|row| Some(times(ratio(row)?.value))),
        ("95% interval", &|row| ratio(row).map(|ratio| format!("{:.2} to {:.2}", ratio.low, ratio.high))),
        ("Verdict", &|row| Some(row.against?.verdict.to_string())),
        ("Until stock Rust has confirmed it", &|row| certainty(row).filter(|_| confirms)),
        ("Processor time", &|row| row.cpu_s.map(seconds)),
        ("Processor time of everything", &processor),
        ("Memory at its highest", &|row| row.peak_bytes.map(bytes)),
        ("First launch", &|row| row.launches[0].map(seconds)),
        ("Second launch", &|row| row.launches[1].map(seconds)),
        ("Builds per minute", &|row| row.per_minute.map(|rate| format!("{rate:.1}"))),
    ];
    let used: Vec<&Column> = columns.iter().filter(|(_, of)| case.setups.iter().any(|row| of(row).is_some())).collect();
    let titles: Vec<&str> = ["Setup"].into_iter().chain(used.iter().map(|(title, _)| *title)).collect();
    let cells = |row: &Row| {
        let name = [row.setup.name.clone()].into_iter();
        name.chain(used.iter().map(|(_, of)| of(row).unwrap_or_default())).collect()
    };
    let left_out = left_out(&case.setups).into_iter().map(|line| format!("<p class=\"note\">{}</p>\n", escape(&line)));
    table("", &titles, case.setups.iter().map(cells)) + &left_out.collect::<String>()
}

fn count(row: &Row, wanted: Counts) -> usize {
    row.samples.iter().filter(|(_, counts)| *counts == wanted).count()
}

/// What does not count, and why. Most of the time it is the same for every setup, and then it is said once.
pub(super) fn left_out(rows: &[Row]) -> Vec<String> {
    let mut found: Vec<(String, Vec<&str>)> = Vec::new();
    for row in rows {
        let kinds = [
            (Counts::Wrong, "that stock Rust does not confirm"),
            (Counts::Failed, "that failed or took too long"),
            (Counts::Warmup, "to warm up"),
            (Counts::Swapped, "with memory moved to the disk"),
        ];
        let kinds = kinds.map(|(kind, what)| (count(row, kind), what)).into_iter().filter(|(count, _)| *count > 0);
        let why = kinds.map(|(count, what)| format!("{count} {what}")).collect::<Vec<_>>().join(", ");
        match found.iter_mut().find(|(known, _)| *known == why) {
            Some((_, setups)) => setups.push(&row.setup.name),
            None => found.push((why, vec![&row.setup.name])),
        }
    }
    let found = found.iter().filter(|(why, _)| !why.is_empty());
    found.map(|(why, setups)| format!("Not counted of {}: {why}.", setups.join(", "))).collect()
}

/// How many builds a minute has room for, with each number of clients. Only if there are several numbers.
pub(super) fn throughput(run: &Run, cases: &[Case]) -> String {
    let crowds: Vec<&Case> = cases
        .iter()
        .filter(|case| std::ptr::eq(case.run, run) && case.setups.iter().any(|row| row.per_minute.is_some()))
        .collect();
    if crowds.len() < 2 {
        return String::new();
    }
    let titles: Vec<&str> = ["Setup"].into_iter().chain(crowds.iter().map(|case| case.name.as_str())).collect();
    let rate = |row: &Row| row.per_minute.map_or(String::new(), |rate| format!("{rate:.1}"));
    let rows = run.header.setups.iter().enumerate().map(|(number, setup)| {
        let name = [setup.name.clone()].into_iter();
        name.chain(crowds.iter().map(|case| rate(&case.setups[number]))).collect()
    });
    format!("<section>\n<h2>Builds per minute</h2>\n{}</section>\n", table("", &titles, rows))
}

/// Everything that another person needs to know to disagree.
pub(super) fn place(run: &Run) -> String {
    let table = table("class=\"text\"", &[], facts(run).into_iter().map(Vec::from));
    format!("<section>\n<h2>Where {} was measured</h2>\n{table}</section>\n", escape(&run.header.run))
}

/// The same, each thing with its name.
pub(super) fn facts(run: &Run) -> Vec<[String; 2]> {
    let header = &run.header;
    let mut rows: Vec<[String; 2]> = Vec::new();
    for setup in &header.setups {
        let env: String = setup.env.iter().map(|(name, value)| format!("{name}={value} ")).collect();
        let rustc = setup.rustc.lines().next().unwrap_or_default();
        let what = [
            env + &setup.command.join(" "),
            rustc.to_owned(),
            setup.cargo.clone(),
            format!("oldest macOS: {}", setup.oldest_macos),
        ];
        rows.push([setup.name.clone(), what.join("\n")]);
    }
    rows.push(["seed".into(), header.seed.to_string()]);
    rows.push(["longest wait for a build".into(), seconds(header.timeout_s)]);
    if let Some(waits) = summary::waits(run) {
        let trace = header.think.map_or(String::new(), |think| format!("\nin the trace: {}", spread(think)));
        rows.push(["between the builds of a client".into(), spread(waits) + &trace]);
    }
    let shares: Vec<f64> = run.samples.iter().map(|it| it.harness_cpu_s / it.wall_s.max(f64::MIN_POSITIVE)).collect();
    let share = stats::quantile(&shares, 0.5).unwrap_or(0.0) * 100.0;
    let more = seconds(header.overhead_s);
    let cost = format!("{more} more in each sample, and {share:.1}% of a processor while a build runs");
    rows.push(["what measuring costs".into(), cost]);
    rows.extend(header.environment.iter().map(|(name, value)| {
        let is_bytes = name.ends_with("_bytes");
        let value = value.as_f64().filter(|_| is_bytes).map_or_else(|| plain(value), bytes);
        [name.trim_end_matches("_bytes").replace('_', " "), value]
    }));
    rows
}

/// A value without the marks of JSON.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(is_so) => if *is_so { "yes" } else { "no" }.into(),
        Value::Array(items) if items.is_empty() => "none".into(),
        Value::Array(items) => items.iter().map(plain).collect::<Vec<_>>().join(", "),
        Value::Object(fields) => {
            fields.iter().map(|(name, value)| format!("{} {name}", plain(value))).collect::<Vec<_>>().join(", ")
        }
        Value::Number(_) | Value::Null => value.to_string(),
    }
}

/// Everything that was measured, as it was measured.
pub(super) fn samples(cases: &[Case]) -> String {
    let titles = [
        "Block",
        "Case",
        "Setup",
        "Edit",
        "Client",
        "Since it was due",
        "Since it started",
        "Processor time",
        "In the background",
        "Memory",
        "How it ended",
        "Right",
        "Counts",
        "Load before",
        "Swap grew",
        "Heat",
    ];
    let row = |case: &Case, (sample, counts): &(&Sample, Counts)| {
        vec![
            sample.block.to_string(),
            case.name.clone(),
            sample.setup.clone(),
            sample.edit.clone().unwrap_or_default(),
            sample.client.to_string(),
            seconds(sample.latency_s),
            seconds(sample.wall_s),
            seconds(sample.user_s + sample.system_s),
            sample.daemon_s.map(seconds).unwrap_or_default(),
            sample.peak_footprint_bytes.map(|peak| bytes(peak as f64)).unwrap_or_default(),
            ended(sample),
            sample.correct.map_or("unknown", |right| if right { "yes" } else { "NO" }).into(),
            if *counts == Counts::Yes { "yes" } else { "no" }.into(),
            sample.load_before.map(|load| format!("{load:.1}")).unwrap_or_default(),
            sample.swap_delta_bytes.map(|grown| bytes(grown as f64)).unwrap_or_default(),
            sample.thermal_state.map(|it| format!("{it:?}").to_lowercase()).unwrap_or_default(),
        ]
    };
    let rows = cases
        .iter()
        .flat_map(|case| case.setups.iter().flat_map(move |setup| setup.samples.iter().map(move |it| row(case, it))));
    let table = table("id=\"samples\"", &titles, rows);
    format!(
        "<section>\n<h2>Every sample</h2>\n<details>\n<summary>Show the table</summary>\n{table}</details>\n</section>\n"
    )
}

pub(super) fn ended(sample: &Sample) -> String {
    match (sample.ended, sample.exit) {
        (Ended::Exited, Some(0)) => "well".into(),
        (Ended::Exited, code) => format!("with {}", code.unwrap_or_default()),
        (Ended::Killed, _) => "killed".into(),
        (Ended::TimedOut, _) => "it took too long".into(),
    }
}

/// A table whose first column names each row. It may have no titles.
fn table(attributes: &str, titles: &[&str], rows: impl Iterator<Item = Vec<String>>) -> String {
    let mut table = format!("<div class=\"wide\"><table {attributes}>\n");
    if !titles.is_empty() {
        let titles: String = titles.iter().map(|title| format!("<th>{}</th>", escape(title))).collect();
        let _ = writeln!(table, "<tr>{titles}</tr>");
    }
    for row in rows {
        table += "<tr>";
        for (column, cell) in row.iter().enumerate() {
            let kind = if column == 0 { "th" } else { "td" };
            let _ = write!(table, "<{kind}>{}</{kind}>", escape(cell));
        }
        table += "</tr>\n";
    }
    table + "</table></div>\n"
}
