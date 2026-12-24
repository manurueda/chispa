//! The rhythm of a real session: when somebody built, after what kind of edit, and how it went.
//!
//! A trace records shapes and never content. Every field is a number or one of a few words, and a
//! field that is not listed here is refused, so a path or a name has nowhere to hide. One object per
//! line, after a first line with the version:
//!
//! ```json
//! {"trace": 1}
//! {"at": 0.0, "client": 0, "edit": "E1", "lines": 2, "crate": 3, "command": "test", "result": "passed", "seconds": 4.2}
//! ```

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::stats::{self, Spread};
use crate::words::several;

/// The version of the format that we write and read.
pub const VERSION: u32 = 1;

/// A recorded session, in the order in which things were asked.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    /// Every build that was asked for.
    pub builds: Vec<Build>,
}

/// One build that somebody asked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    /// When it was asked for, in seconds from the start of the recording.
    pub at: f64,
    /// Which person or agent, by number.
    pub client: u32,
    /// What had changed since the last one. Nothing, sometimes.
    pub edit: Option<Kind>,
    /// Lines that the edit touched.
    pub lines: u32,
    /// The crate that was edited, by number.
    #[serde(rename = "crate")]
    pub edited_crate: Option<u32>,
    /// What was asked.
    pub command: Asked,
    /// How it ended.
    pub result: Outcome,
    /// How long it took.
    pub seconds: f64,
}

/// The kinds of edit of the benchmark protocol.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    E1,
    E2,
    E3,
    E4,
    E5,
    E6,
    E7,
    E8,
    E9,
    E10,
    E11,
    E12,
}

/// What was asked of Cargo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Asked {
    /// Whether it compiles.
    Check,
    /// A program.
    Build,
    /// Whether its tests pass.
    Test,
}

/// How a build ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// It did what was asked.
    Passed,
    /// It did not build, or a test failed.
    Failed,
    /// Somebody stopped it because something newer mattered more.
    Superseded,
}

/// What to publish next to a trace, so that others can judge whether it looks like their work.
#[derive(Debug, Clone, PartialEq)]
pub struct DataSheet {
    /// People or agents.
    pub clients: usize,
    /// Builds they asked for.
    pub builds: usize,
    /// Seconds between the end of a build and the next one of the same client.
    pub think: Option<Spread>,
    /// Lines touched, counting only builds after an edit.
    pub lines: Option<Spread>,
    /// Share of builds that were stopped for a newer one.
    pub superseded: f64,
    /// Share of builds of something that nobody had changed.
    pub unchanged: f64,
}

impl Trace {
    /// Reads a trace. Says which line is wrong and why.
    pub fn read(text: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct First {
            trace: u32,
        }
        let mut lines = text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty());
        let first = lines.next().and_then(|(_, line)| serde_json::from_str::<First>(line).ok());
        match first {
            Some(First { trace: VERSION }) => {}
            Some(First { trace }) => {
                return Err(format!("this trace is version {trace}, and we read version {VERSION}"));
            }
            None => return Err(format!("the first line must be {{\"trace\": {VERSION}}} and nothing else")),
        }
        let mut builds = lines
            .map(|(number, line)| Build::read(line).map_err(|error| format!("line {}: {error}", number + 1)))
            .collect::<Result<Vec<_>, _>>()?;
        builds.sort_by(|one, other| one.at.total_cmp(&other.at));
        Ok(Self { builds })
    }

    /// The builds of one client, in order.
    pub fn of(&self, client: u32) -> impl Iterator<Item = &Build> {
        self.builds.iter().filter(move |it| it.client == client)
    }

    /// The numbers of the clients.
    pub fn clients(&self) -> Vec<u32> {
        let clients: BTreeSet<u32> = self.builds.iter().map(|it| it.client).collect();
        clients.into_iter().collect()
    }

    /// How long one client waited before each build but the first, once the previous one had ended.
    pub fn think_of(&self, client: u32) -> Vec<f64> {
        let ended = self.of(client).map(|it| it.at + it.seconds);
        ended.zip(self.of(client).skip(1)).map(|(ended, next)| (next.at - ended).max(0.0)).collect()
    }

    /// Sums it up.
    pub fn data_sheet(&self) -> DataSheet {
        let clients = self.clients();
        let think: Vec<f64> = clients.iter().flat_map(|client| self.think_of(*client)).collect();
        let lines: Vec<f64> = self.builds.iter().filter(|it| it.edit.is_some()).map(|it| f64::from(it.lines)).collect();
        let share = |of: fn(&Build) -> bool| {
            self.builds.iter().filter(|it| of(it)).count() as f64 / self.builds.len().max(1) as f64
        };
        DataSheet {
            clients: clients.len(),
            builds: self.builds.len(),
            think: stats::spread(&think),
            lines: stats::spread(&lines),
            superseded: share(|it| it.result == Outcome::Superseded),
            unchanged: share(|it| it.edit.is_none()),
        }
    }
}

impl fmt::Display for DataSheet {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        let spread = |spread: Option<Spread>, decimals: usize, nothing: &str| match spread {
            Some(Spread { q1, median, q3 }) => format!("{median:.decimals$} ({q1:.decimals$} to {q3:.decimals$})"),
            None => nothing.to_owned(),
        };
        writeln!(out, "{} asked for {}", several(self.clients, "client"), several(self.builds, "build"))?;
        writeln!(out, "seconds between builds: {}", spread(self.think, 2, "nobody built twice"))?;
        writeln!(out, "lines of each edit: {}", spread(self.lines, 0, "nobody edited"))?;
        writeln!(out, "stopped for a newer one: {:.0}%", self.superseded * 100.0)?;
        write!(out, "nothing had changed: {:.0}%", self.unchanged * 100.0)
    }
}

impl Build {
    fn read(line: &str) -> Result<Self, String> {
        let build: Self = serde_json::from_str(line).map_err(|error| error.to_string())?;
        if build.at < 0.0 || build.seconds < 0.0 {
            return Err("time cannot be negative".into());
        }
        Ok(build)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACE: &str = r#"{"trace": 1}
{"at": 0.0, "client": 0, "edit": "E1", "lines": 2, "crate": 3, "command": "test", "result": "passed", "seconds": 4.0}
{"at": 1.0, "client": 5, "edit": "E9", "lines": 10, "crate": 0, "command": "check", "result": "superseded", "seconds": 6.0}
{"at": 6.5, "client": 0, "edit": null, "lines": 0, "crate": null, "command": "build", "result": "failed", "seconds": 1.0}
{"at": 3.0, "client": 5, "edit": "E2", "lines": 4, "crate": 0, "command": "test", "result": "passed", "seconds": 2.0}
"#;

    #[test]
    fn a_client_thinks_between_the_end_of_a_build_and_the_next() {
        let trace = Trace::read(TRACE).unwrap();
        assert_eq!(trace.clients(), [0, 5]);
        assert_eq!(trace.think_of(0), [2.5]);
        assert_eq!(trace.think_of(5), [0.0], "a build that was overtaken left no time to think");
        assert_eq!(trace.of(5).map(|it| it.edit).collect::<Vec<_>>(), [Some(Kind::E9), Some(Kind::E2)]);
    }

    #[test]
    fn the_data_sheet_counts_what_was_wasted() {
        let sheet = Trace::read(TRACE).unwrap().data_sheet();
        assert_eq!((sheet.clients, sheet.builds, sheet.superseded, sheet.unchanged), (2, 4, 0.25, 0.25));
        assert_eq!(sheet.think.unwrap().median, 1.25);
        assert_eq!(sheet.lines.unwrap().median, 4.0);
    }

    #[test]
    fn a_person_can_read_the_data_sheet() {
        let said = Trace::read(TRACE).unwrap().data_sheet().to_string();
        assert_eq!(
            said,
            "2 clients asked for 4 builds\n\
             seconds between builds: 1.25 (0.62 to 1.88)\n\
             lines of each edit: 4 (3 to 7)\n\
             stopped for a newer one: 25%\n\
             nothing had changed: 25%"
        );
        let empty = Trace::read("{\"trace\": 1}").unwrap().data_sheet().to_string();
        assert!(
            empty.starts_with("0 clients asked for 0 builds\nseconds between builds: nobody built twice"),
            "{empty}"
        );
    }

    #[test]
    fn content_has_nowhere_to_hide() {
        let with = |field: &str| TRACE.replacen(r#""lines": 2"#, field, 1);
        for field in [r#""lines": 2, "path": "src/secret.rs""#, r#""lines": "two""#] {
            let error = Trace::read(&with(field)).unwrap_err();
            assert!(error.starts_with("line 2: "), "{error}");
        }
        assert!(Trace::read(&TRACE.replace("\"E1\"", "\"renamed the payment type\"")).is_err());
        assert!(Trace::read(&TRACE.replacen("1}", "1, \"project\": \"secret\"}", 1)).is_err());
    }

    #[test]
    fn another_version_is_refused() {
        assert!(Trace::read(&TRACE.replace(r#""trace": 1"#, r#""trace": 2"#)).unwrap_err().contains("version 2"));
        assert!(Trace::read("").is_err());
        assert!(Trace::read(TRACE.split_once('\n').unwrap().1).is_err());
    }

    #[test]
    fn time_does_not_run_backwards() {
        for wrong in [r#""seconds": -4.0"#, r#""seconds": 1e999"#] {
            assert!(Trace::read(&TRACE.replace(r#""seconds": 4.0"#, wrong)).is_err(), "{wrong}");
        }
    }
}
