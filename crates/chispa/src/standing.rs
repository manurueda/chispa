//! Who can answer here, and what each of them has earned.

use std::fmt;
use std::path::Path;
use std::thread;
use std::time::Duration;

use chispa_verdict::costs::Cost;
use chispa_verdict::ledger::Trust;
use serde::Serialize;

use crate::ask::candidate;
use crate::desk::{Desk, now};
use crate::engines::{Engines, STOCK};
use crate::show::how_long;
use crate::voice::text;

/// One engine, seen from one repository.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Standing {
    /// What it is called.
    pub name: String,
    /// The version that would run, or nothing if it cannot.
    pub version: Option<String>,
    /// Why it cannot, if that is so.
    pub problem: Option<String>,
    /// What stock Rust thinks of its answers here. Stock Rust itself does not have this, and nobody has outside of a
    /// repository.
    pub trust: Option<Record>,
    /// What it has cost lately to confirm them, in any of its versions. Stock Rust does not have this either.
    pub cost: Option<Cost>,
}

/// How often an engine was right in one repository.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Record {
    /// Answers that were compared with those of stock Rust.
    pub compared: u32,
    /// How many of them were wrong.
    pub wrong: u32,
    /// The highest rate of wrong answers that fits that, with 95% confidence.
    pub wrong_at_most: f64,
    /// One of how many edits has to be confirmed.
    pub confirm_one_in: u32,
    /// Whether it is not used, because nobody has explained its last mistake.
    pub is_out: bool,
}

impl From<Trust> for Record {
    fn from(it: Trust) -> Self {
        Self {
            compared: it.compared,
            wrong: it.contradicted,
            wrong_at_most: it.error_limit(),
            confirm_one_in: it.confirm_every(),
            is_out: it.unresolved,
        }
    }
}

impl fmt::Display for Standing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = self.version.as_deref().or(self.problem.as_deref()).unwrap_or_default();
        write!(f, "{:<10} {what}\n           ", self.name)?;
        match self.trust {
            None if self.version.is_none() => f.write_str("It cannot answer here."),
            None if self.name != STOCK => {
                f.write_str("Only a repository remembers whether it was right, and this is none.")
            }
            None => f.write_str("What it says is final."),
            Some(it) if it.is_out => write!(
                f,
                "It was wrong here, so it is not used. When you know why: `chispa engines trust {}`",
                self.name
            ),
            Some(it) if it.compared == 0 => {
                f.write_str("Nobody has compared it here yet, so every answer is confirmed.")
            }
            Some(it) => write!(
                f,
                "Right {} times of {} here, so at most {:.0}% of its answers are wrong. One edit of {} is confirmed.",
                it.compared - it.wrong,
                it.compared,
                it.wrong_at_most * 100.0,
                it.confirm_one_in,
            ),
        }?;
        self.cost.as_ref().and_then(price).map_or(Ok(()), |it| write!(f, "\n           {it}"))
    }
}

/// What confirming has cost, and what came of it. Nothing, if nobody has confirmed anything.
fn price(it: &Cost) -> Option<String> {
    let Cost { days, cpu_seconds, settled, wrong, unfinished } = *it;
    if settled + unfinished == 0 {
        return None;
    }
    let spent = how_long(Duration::try_from_secs_f64(cpu_seconds).unwrap_or_default());
    let sum = format!(
        "In the last {days} days, confirming {settled} answers took {spent} of processor, and {wrong} were wrong."
    );
    let half = format!(" That includes {unfinished} times that it did not get to the end.");
    Some(if unfinished > 0 { sum + &half } else { sum })
}

/// All of them, stock Rust first. Without a repository, nobody has earned anything.
pub fn standings(desk: Option<&Desk>, dir: &Path, engines: &Engines) -> Result<Vec<Standing>, String> {
    let described: Vec<_> = thread::scope(|scope| {
        let ask = |name| scope.spawn(move || engines.named(name).and_then(|it| it.describe(dir)));
        let asked: Vec<_> = engines.names().map(|name| (name.to_owned(), ask(name))).collect();
        let answer = |it: thread::ScopedJoinHandle<_>| it.join().unwrap_or_else(|_| Err("it failed".into()));
        asked.into_iter().map(|(name, asked)| (name, answer(asked))).collect()
    });
    let standing = |(name, described): (String, Result<chispa_engine::Description, String>)| {
        let (trust, cost) = match (&described, desk) {
            (Ok(who), Some(desk)) if name != STOCK => {
                let trust = desk.ledger.trust(&candidate(desk, who));
                let cost = desk.costs.of(&desk.repository, &who.engine, now());
                (Some(trust.map_err(text)?.into()), Some(cost.map_err(text)?))
            }
            _ => (None, None),
        };
        let (version, problem) = described.map_or_else(|why| (None, Some(why)), |it| (Some(it.version), None));
        Ok(Standing { name, version, problem, trust, cost })
    };
    described.into_iter().map(standing).collect()
}

/// Uses an engine again in this repository, because somebody knows why it was wrong.
pub fn trust_again(desk: &Desk, engines: &Engines, name: &str) -> Result<(), String> {
    let who = candidate(desk, &engines.named(name)?.describe(&desk.dir())?);
    desk.ledger.resolve(&who, now()).map_err(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(trust: Option<Trust>) -> String {
        let trust = trust.map(Into::into);
        Standing { name: "ohm".into(), version: Some("18".into()), problem: None, trust, cost: None }.to_string()
    }

    #[test]
    fn it_says_what_was_seen_and_what_that_is_worth() {
        assert!(said(None).ends_with("Only a repository remembers whether it was right, and this is none."));
        let stock = Standing { name: STOCK.into(), version: Some("1".into()), problem: None, trust: None, cost: None };
        assert!(stock.to_string().ends_with("What it says is final."));
        assert!(said(Some(Trust::default())).contains("Nobody has compared it"));
        let good = Trust { compared: 58, contradicted: 0, streak: 58, unresolved: false };
        assert!(said(Some(good)).contains("Right 58 times of 58 here, so at most 5%"), "{}", said(Some(good)));
        let out = Trust { compared: 3, contradicted: 1, streak: 0, unresolved: true };
        assert!(said(Some(out)).contains("`chispa engines trust ohm`"));
        let problem = Some("no rustc".into());
        let gone = Standing { name: "ohm".into(), version: None, problem, trust: None, cost: None };
        assert_eq!(gone.to_string(), "ohm        no rustc\n           It cannot answer here.");
    }

    #[test]
    fn it_says_what_confirming_cost_and_what_came_of_it() {
        let nothing = Cost { days: 30, ..Cost::default() };
        assert_eq!(price(&nothing), None);
        let some = Cost { cpu_seconds: 2500.0, settled: 120, wrong: 2, ..nothing };
        let expected = "In the last 30 days, confirming 120 answers took 41 minutes of processor, and 2 were wrong.";
        assert_eq!(price(&some).unwrap(), expected);
        let stopped = price(&Cost { unfinished: 3, ..some }).unwrap();
        assert_eq!(stopped, format!("{expected} That includes 3 times that it did not get to the end."));
    }
}
