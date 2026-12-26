//! Measures everything once in each block, in an order that does not favour anybody.

use std::path::Path;
use std::time::{Duration, Instant};

use chispa_bench::environment;
use chispa_bench::machine::{Conditions, Machine, ThisMachine, ask};
use chispa_bench::plan::blocks;
use chispa_bench::privacy::Private;
use chispa_bench::random::Random;
use serde_json::{Map, Value, json};

use crate::case::Cases;

/// How much is measured.
pub struct Plan {
    /// Blocks that are kept and do not count.
    pub warmup: usize,
    /// Blocks that count.
    pub blocks: usize,
    /// It decides the order.
    pub seed: u64,
    /// No block starts after this time.
    pub enough: Duration,
}

/// The first line of the results: what was measured, and where.
pub fn header(cases: &Cases, plan: &Plan, tools: &Map<String, Value>, work: &Path, clones: &Path) -> Value {
    let floors: Vec<_> = cases.groups.iter().flatten().flat_map(|case| case.floors).collect();
    let mut machine = environment::read(ThisMachine.busy(), &ThisMachine.vitals(), &Conditions::read(&ask), work, &ask);
    machine.insert("file_system".into(), json!(file_system(work)));
    machine.insert("file_system_of_clones".into(), json!(file_system(clones)));
    let mut header = json!({
        "floors": floors, "left_out": cases.left_out, "seed": plan.seed, "warmup": plan.warmup, "blocks": plan.blocks,
        "machine": machine, "tools": tools,
    });
    hide(&mut header);
    header
}

/// Only Linux has a program that says it in one word.
fn file_system(folder: &Path) -> Option<String> {
    ask(&["stat", "-f", "-c", "%T", folder.to_str()?])
}

fn hide(line: &mut Value) {
    Private::read(std::env::var("HOME").ok(), &ask).hide(line);
}

/// Writes a line for each block as soon as it is over, so that a run that ends early keeps what it had.
pub fn measure(
    cases: &mut Cases,
    plan: &Plan,
    write: &mut dyn FnMut(&Value) -> Result<(), String>,
) -> Result<(), String> {
    let started = Instant::now();
    let places: Vec<Vec<(usize, usize)>> =
        cases.groups.iter().enumerate().map(|(group, it)| (0..it.len()).map(|case| (group, case)).collect()).collect();
    for block in blocks(&places, plan.warmup, plan.blocks, &mut Random::new(plan.seed)) {
        if started.elapsed() >= plan.enough {
            eprintln!("the time is over after {} blocks", block.number);
            break;
        }
        let load = ThisMachine.vitals().load;
        let (mut samples, mut failed) = (Map::new(), Map::new());
        for (group, case) in block.cases {
            let case = &mut cases.groups[group][case];
            match (case.run)(block.number) {
                Ok(took) => {
                    assert_eq!(took.len(), case.floors.len(), "{:?}", case.floors);
                    samples
                        .extend(case.floors.iter().zip(took).map(|(floor, it)| (floor.to_string(), microseconds(it))));
                }
                Err(reason) => {
                    eprintln!("{}: {reason}", case.floors[0]);
                    failed.extend(case.floors.iter().map(|floor| (floor.to_string(), json!(reason))));
                }
            }
        }
        let mut line = json!({"block": block.number, "warmup": block.warmup, "load": load, "us": samples});
        if !failed.is_empty() {
            line["failed"] = failed.into();
            hide(&mut line);
        }
        write(&line)?;
    }
    Ok(())
}

/// To a hundredth of a microsecond. The clock does not know more.
fn microseconds(took: Duration) -> Value {
    json!((took.as_secs_f64() * 1e8).round() / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(plan: Plan) -> Vec<Value> {
        let mut cases = Cases::default();
        cases.group(vec![
            (
                &["1 first", "1 second"],
                Ok(Box::new(|_| Ok(vec![Duration::from_micros(3), Duration::from_nanos(1500)]))),
            ),
            (&["1 bad"], Ok(Box::new(|block| if block == 1 { Err("no".into()) } else { Ok(vec![Duration::ZERO]) }))),
        ]);
        let mut lines = Vec::new();
        let mut write = |line: &Value| {
            lines.push(line.clone());
            Ok(())
        };
        measure(&mut cases, &plan, &mut write).unwrap();
        lines
    }

    #[test]
    fn a_failure_is_kept_and_the_rest_goes_on() {
        let lines = lines(Plan { warmup: 1, blocks: 2, seed: 1, enough: Duration::from_secs(60) });
        assert_eq!(lines.iter().map(|it| it["warmup"] == true).collect::<Vec<_>>(), [true, false, false]);
        assert!(lines.iter().all(|it| it["us"]["1 first"] == 3.0 && it["us"]["1 second"] == 1.5), "{lines:?}");
        assert_eq!(lines[1]["failed"], json!({"1 bad": "no"}));
        assert_eq!((&lines[1]["us"]["1 bad"], &lines[2]["us"]["1 bad"]), (&Value::Null, &json!(0.0)));
    }

    #[test]
    fn no_block_starts_when_the_time_is_over() {
        assert!(lines(Plan { warmup: 0, blocks: 5, seed: 1, enough: Duration::ZERO }).is_empty());
    }
}
