//! Makes the table for the README out of the results, so that nobody copies a figure by hand.

use chispa_bench::stats::{percentile_95, quantile};
use serde_json::Value;

/// The table in Markdown of one file of results.
pub fn table(results: &str) -> Result<String, String> {
    let lines: Vec<Value> =
        results.lines().map(serde_json::from_str).collect::<Result<_, _>>().map_err(|error| error.to_string())?;
    let (header, blocks) = lines.split_first().ok_or("there is nothing in this file")?;
    let blocks: Vec<&Value> = blocks.iter().filter(|block| block["warmup"] == false).collect();
    let mut table = vec![
        "| Task | What | Samples | Least | A quarter below | **Middle** | Three quarters below | 95 of 100 below | Most |"
            .to_owned(),
        "|---|---|---|---|---|---|---|---|---|".to_owned(),
    ];
    let floors = header["floors"].as_array().ok_or("the first line does not say what was measured")?;
    let mut floors: Vec<&str> = floors.iter().filter_map(Value::as_str).collect();
    floors.sort_by_key(|floor| task(floor));
    table.extend(floors.iter().map(|floor| row(floor, &blocks)));
    Ok(table.join("\n") + "\n")
}

/// The number of the task after 005, so that 10 comes after 9.
fn task(floor: &str) -> u32 {
    floor.split([' ', '.']).nth(1).and_then(|number| number.parse().ok()).unwrap_or(0)
}

fn row(floor: &str, blocks: &[&Value]) -> String {
    let samples: Vec<f64> = blocks.iter().filter_map(|block| block["us"][floor].as_f64()).collect();
    let failed = blocks.iter().filter(|block| !block["failed"][floor].is_null()).count();
    let count = if failed == 0 { samples.len().to_string() } else { format!("{}, and {failed} failed", samples.len()) };
    let at = |share| quantile(&samples, share).map_or("-".to_owned(), figure);
    let (task, name) = floor.split_once(' ').unwrap_or(("", floor));
    format!(
        "| {task} | {name} | {count} | {} | {} | **{}** | {} | {} | {} |",
        at(0.0),
        at(0.25),
        at(0.5),
        at(0.75),
        percentile_95(&samples).map_or("too few".to_owned(), figure),
        at(1.0)
    )
}

/// Three digits and its unit.
fn figure(microseconds: f64) -> String {
    let (value, unit) = if microseconds < 1000.0 { (microseconds, "µs") } else { (microseconds / 1000.0, "ms") };
    let decimals = [10.0, 100.0].iter().filter(|limit| value < **limit).count();
    format!("{value:.decimals$} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_have_three_digits_and_the_unit_that_fits() {
        let figures = [4.256, 42.56, 425.6, 4256.0, 42560.0, 425600.0].map(figure);
        assert_eq!(figures, ["4.26 µs", "42.6 µs", "426 µs", "4.26 ms", "42.6 ms", "426 ms"]);
    }

    #[test]
    fn the_warm_up_does_not_count_and_failures_are_said() {
        let results = r#"{"floors": ["005.10 later", "005.2 sooner"]}
{"warmup": true, "us": {"005.2 sooner": 900, "005.10 later": 1}}
{"warmup": false, "us": {"005.2 sooner": 1, "005.10 later": 1}}
{"warmup": false, "us": {"005.2 sooner": 3}, "failed": {"005.10 later": "no"}}"#;
        let table = table(results).unwrap();
        let rows: Vec<&str> = table.lines().skip(2).collect();
        assert_eq!(rows[0], "| 005.2 | sooner | 2 | 1.00 µs | 1.50 µs | **2.00 µs** | 2.50 µs | too few | 3.00 µs |");
        assert!(rows[1].starts_with("| 005.10 | later | 1, and 1 failed |"), "{}", rows[1]);
    }

    #[test]
    fn a_hundred_samples_have_a_95th_percentile() {
        let block = |number| format!("\n{{\"warmup\": false, \"us\": {{\"005.1 a\": {number}}}}}");
        let results = "{\"floors\": [\"005.1 a\"]}".to_owned() + &(1..=100).map(block).collect::<String>();
        assert!(table(&results).unwrap().contains("| 95.0 µs |") || table(&results).unwrap().contains("| 95.1 µs |"));
    }
}
