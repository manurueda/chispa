//! Says which tests of a program can give another answer after an edit, by what is in its object files.

#![forbid(unsafe_code)]

mod content;
mod graph;
mod harness;
mod pieces;
mod program;
mod shared;
mod standard;
#[cfg(test)]
mod testing;
mod unwind;

use std::collections::BTreeMap;

use blake3::Hasher;

pub use content::content;
use graph::{Graph, keys};
use harness::Case;
pub use program::Part;
use program::Program;
use shared::Rule;

/// Raise it when a program can get other groups than before, or the same key means something else.
pub const RULES: &str = "4";

/// The library that comes with Rust for coverage and for profiles.
const COUNTER: &str = "libprofiler_builtins-";

/// Why nobody can say anything about a program, for people.
pub(crate) type Reason = String;

/// Tests that run together or not at all, because one could leave something for another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The name of all that their answers depend on in the program. As long as it is the same, and what they find
    /// outside is too, they would give the same ones.
    pub key: [u8; 32],
    /// As the harness calls them.
    pub tests: Vec<String>,
}

/// The tests of a program, given all that its linker got.
pub fn groups(parts: &[Part]) -> Result<Vec<Group>, String> {
    // rustc only links it if somebody measures which code runs, and then each test leaves something for whoever counts.
    let counts = |it: &Part| it.path.file_name().is_some_and(|it| it.to_string_lossy().starts_with(COUNTER));
    if parts.iter().any(counts) {
        return Err("it counts what runs in it".into());
    }
    let reading = Reading::new(parts)?;
    let all = reading.all();
    let keys = keys(&reading.program, &reading.graph, &reading.graph.circles(&all, &|_| false));
    let mut start = Hasher::new();
    reading.common().iter().for_each(|it| _ = start.update(&keys[*it as usize]));
    let group = |cases: Vec<&Case>| {
        let mut key = start.clone();
        cases.iter().for_each(|it| _ = key.update(&keys[it.node as usize]));
        Group { key: key.finalize().into(), tests: cases.iter().map(|it| it.name.clone()).collect() }
    };
    let together = reading.together(&reading.rule());
    Ok(together.into_iter().map(group).collect())
}

/// All that there is to know of a program.
pub(crate) struct Reading<'a> {
    program: Program<'a>,
    graph: Graph,
    /// What starts it, and what runs its tests.
    harness: [u32; 2],
    /// What counts without anybody naming it.
    found: Vec<u32>,
    tests: Vec<Case>,
}

impl<'a> Reading<'a> {
    fn new(parts: &[Part<'a>]) -> Result<Self, Reason> {
        let mut program = Program::new(parts)?;
        let main = program.called("main")?.node;
        let harness = harness::find(&mut program, main)?;
        let (graph, found) = (Graph::new(&harness.own), program.found()?);
        let mut reading = Self { program, graph, harness: [main, harness.runner], found, tests: harness.tests };
        let all = reading.all();
        reading.graph.follow(&mut reading.program, &all)?;
        Ok(reading)
    }

    /// What all the tests go through.
    fn common(&self) -> Vec<u32> {
        [&self.harness[..], &self.found].concat()
    }

    fn nodes(&self) -> Vec<u32> {
        self.tests.iter().map(|it| it.node).collect()
    }

    fn all(&self) -> Vec<u32> {
        [self.common(), self.nodes()].concat()
    }

    fn rule(&self) -> Rule<'_> {
        Rule::new(&self.program, &self.graph, &self.found)
    }

    /// What all the tests can notice, whatever each one reaches.
    fn for_all(&self, rule: &Rule) -> Option<u32> {
        // The standard library has something that runs before `main` too, and we know what that does.
        let runs = self.found.iter().copied().filter(|it| !self.program.is_of_rust(*it));
        rule.for_all(&runs.chain(self.nodes()).collect::<Vec<_>>()).or_else(|| rule.changed_by(&self.harness))
    }

    /// The tests, in groups that can leave something for each other.
    fn together(&self, rule: &Rule) -> Vec<Vec<&Case>> {
        if self.for_all(rule).is_some() {
            return vec![self.tests.iter().collect()];
        }
        let (mut shared, mut sets, mut groups) = (rule.shared(&self.nodes()), BTreeMap::<_, Vec<_>>::new(), Vec::new());
        for case in &self.tests {
            match shared.set(case.node) {
                Some(set) => sets.entry(set).or_default().push(case),
                None => groups.push(vec![case]),
            }
        }
        groups.extend(sets.into_values());
        groups
    }
}
