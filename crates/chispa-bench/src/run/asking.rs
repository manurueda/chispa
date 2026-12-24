//! Who asks for builds in each round, and when: one client after another, or several at once.

use std::fs;
use std::time::Duration;

use super::Case;
use crate::clients::{self, Due, Turn};
use crate::edits;
use crate::plan::Block;
use crate::random::Random;
use crate::scenario::{Arrival, Clients, Scenario};
use crate::stats::Spread;
use crate::trace::Trace;

/// How builds are asked for in a run.
pub(super) enum Asking<'a> {
    /// One after another.
    Alone,
    /// By several clients, with the trace that they follow.
    Together(&'a Clients, Option<Trace>),
}

impl<'a> Asking<'a> {
    pub(super) fn read(scenario: &'a Scenario) -> Result<Self, String> {
        let Some(clients) = &scenario.clients else { return Ok(Self::Alone) };
        let read = |path: &std::path::PathBuf| {
            let named = |error: String| format!("{}: {error}", path.display());
            let trace =
                Trace::read(&fs::read_to_string(path).map_err(|error| named(error.to_string()))?).map_err(named)?;
            let enough = clients.arrival != Arrival::Closed || !waits(&trace).is_empty();
            enough.then_some(trace).ok_or_else(|| named("nobody builds twice in it, so it has no waits".into()))
        };
        Ok(Self::Together(clients, clients.trace.as_ref().map(read).transpose()?))
    }

    /// What has to be measured in each block. What will be compared goes together.
    pub(super) fn cases(&self, scenario: &Scenario) -> Vec<Vec<Case>> {
        let setups = |edit, crowd| (0..scenario.setups.len()).map(|setup| Case { setup, edit, crowd }).collect();
        match self {
            Self::Alone if scenario.edits.is_empty() => vec![setups(None, 0)],
            Self::Alone => (0..scenario.edits.len()).map(|edit| setups(Some(edit), 0)).collect(),
            Self::Together(clients, _) => (0..clients.counts.len().max(1)).map(|crowd| setups(None, crowd)).collect(),
        }
    }

    /// What each client does in one case of a block. It is the same for every setup.
    pub(super) fn turns(
        &self,
        scenario: &Scenario,
        block: &Block<Case>,
        case: &Case,
        seed: u64,
    ) -> Result<Vec<Vec<Turn>>, String> {
        let edits = scenario.edits.len();
        let mut turns = match self {
            Self::Alone => {
                vec![vec![Turn { due: Due::After(Duration::ZERO), edit: case.edit, number: 0, gives_up: None }]]
            }
            Self::Together(clients, trace) => {
                let count = clients.counts.get(case.crowd).copied().unwrap_or(0);
                match (clients.arrival, trace) {
                    (Arrival::Closed, Some(trace)) => {
                        let mut random = Random::new(seed ^ ((block.number as u64) << 32 | (case.crowd as u64 + 1)));
                        clients::closed(count, clients.builds, edits, &waits(trace), &mut random)
                    }
                    (Arrival::Replay, Some(trace)) => {
                        let names: Vec<&str> = scenario.edits.iter().map(|edit| edit.name.as_str()).collect();
                        clients::replay(trace, &names)?
                    }
                    _ => {
                        let every = Duration::from_secs_f64(clients.every_seconds.unwrap_or_default());
                        clients::open(count, clients.builds, edits, every)
                    }
                }
            }
        };
        let first = block.number as u64 * self.builds_in_a_block() + self.builds_before(case.crowd);
        turns.iter_mut().flatten().for_each(|turn| turn.number += first);
        Ok(turns)
    }

    /// Whether every edit that varies has as many numbers as it needs.
    pub(super) fn check_variations(&self, scenario: &Scenario) -> Result<(), String> {
        let needed = (scenario.warmup + scenario.blocks) as u64 * self.builds_in_a_block();
        let short =
            |edit: &&crate::scenario::Edit| edit.vary.as_deref().is_some_and(|vary| edits::variations(vary) < needed);
        match scenario.edits.iter().find(short) {
            Some(edit) => {
                Err(format!("`vary` of {} needs more digits: there will be {needed} different changes", edit.name))
            }
            None => Ok(()),
        }
    }

    /// Seconds between builds in the trace.
    pub(super) fn think(&self) -> Option<Spread> {
        match self {
            Self::Together(_, Some(trace)) => trace.data_sheet().think,
            _ => None,
        }
    }

    fn builds_in_a_block(&self) -> u64 {
        match self {
            Self::Alone => 1,
            Self::Together(clients, Some(trace)) if clients.arrival == Arrival::Replay => trace.builds.len() as u64,
            Self::Together(clients, _) => self.builds_before(clients.counts.len()),
        }
    }

    fn builds_before(&self, crowd: usize) -> u64 {
        match self {
            Self::Alone => 0,
            Self::Together(clients, _) => (clients.counts.iter().take(crowd).sum::<usize>() * clients.builds) as u64,
        }
    }
}

fn waits(trace: &Trace) -> Vec<f64> {
    trace.clients().into_iter().flat_map(|client| trace.think_of(client)).collect()
}
