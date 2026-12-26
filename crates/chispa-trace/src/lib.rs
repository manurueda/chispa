//! The rhythm of a real session: what somebody asked, whether it was about another source, how it went and how long it
//! took.
//!
//! A trace records shapes and never content. Everything in it is a number, a yes or one of a few words, and a field
//! that is not listed here is refused, so a path or a name has nowhere to hide. After a first line with the version
//! there is one for each question, and one for each time that stock Rust confirmed something. What is not there is
//! nothing or no:
//!
//! ```
//! let trace = chispa_trace::Trace::read(r#"{"trace":2}
//! {"at":0.0,"client":0,"command":"test","source":0,"result":"passed","provisional":true,"seconds":4.2,"cpu":9.1}
//! {"at":31.5,"client":0,"command":"test","source":1,"result":"passed","provisional":true,"seconds":0.6,"cpu":0.9}
//! {"at":35.0,"client":0,"command":"confirm","source":1,"result":"passed","seconds":8.4,"cpu":30.2}
//! "#)?;
//! assert_eq!(trace.think_of(0), [31.5 - 4.2]);
//! # Ok::<(), String>(())
//! ```
//!
//! `chispa` writes them if somebody [asks for it](https://github.com/manurueda/chispa/blob/main/docs/recording.md), and
//! says there who reads them.

use std::collections::BTreeSet;
use std::ops::Not;

use serde::{Deserialize, Serialize};

/// The version of the format that we write and read.
const VERSION: u32 = 2;

/// More seconds than any session has. With this limit whoever adds them up does not have to look.
const FOR_EVER: f64 = 1e9;

/// A recorded session, in the order in which things began.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    /// Everything that happened.
    pub lines: Vec<Line>,
}

/// Something that somebody asked, or that stock Rust confirmed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    /// When it began, in seconds from the start of the recording.
    pub at: f64,
    /// Which worktree it was, by number. Nearly always that is one person or one agent.
    pub client: u32,
    /// What it was.
    pub command: Asked,
    /// Which source it was about, by number. Each edit makes another one. Nothing if somebody stopped it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<u32>,
    /// Whether what had changed is code where fast engines are often wrong.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub risky: bool,
    /// How it ended.
    pub result: Outcome,
    /// Whether stock Rust still had to confirm the answer.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub provisional: bool,
    /// How long it took.
    pub seconds: f64,
    /// Processor time of everything that it started, in seconds.
    #[serde(default)]
    pub cpu: f64,
}

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Asked {
    /// Somebody asked whether it compiles.
    Check,
    /// The same, with Clippy.
    Clippy,
    /// Somebody wanted a program.
    Build,
    /// Somebody asked whether its tests pass.
    Test,
    /// Somebody waited until stock Rust had confirmed what they knew, to go on or to commit.
    Wait,
    /// Somebody finished a step. They wanted it confirmed, and did not wait.
    Step,
    /// Stock Rust confirmed what had been answered, whoever was waiting for it.
    Confirm,
}

/// How something ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// It did what was asked.
    Passed,
    /// It did not build, a test failed, or nobody could tell.
    Failed,
    /// Somebody stopped it, or it was about something that had changed since.
    Superseded,
}

/// The only line that a trace has before the others.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct First {
    trace: u32,
}

impl Trace {
    /// Reads a trace. Says which line is wrong and why.
    pub fn read(text: &str) -> Result<Self, String> {
        let mut lines = text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty());
        let first = lines.next().and_then(|(_, line)| serde_json::from_str::<First>(line).ok());
        match first {
            Some(First { trace: VERSION }) => {}
            Some(First { trace }) => {
                return Err(format!("this trace is version {trace}, and we read version {VERSION}"));
            }
            None => return Err(format!("the first line must be {} and nothing else", Self::first())),
        }
        let mut lines = lines
            .map(|(number, line)| Line::read(line).map_err(|error| format!("line {}: {error}", number + 1)))
            .collect::<Result<Vec<_>, _>>()?;
        lines.sort_by(|one, other| one.at.total_cmp(&other.at));
        Ok(Self { lines })
    }

    /// The line that every trace begins with.
    pub fn first() -> String {
        text(&First { trace: VERSION })
    }

    /// What somebody asked of Cargo, in order. The rest is about what they already knew.
    fn builds(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(|it| it.command.is_build())
    }

    /// The numbers of the clients that asked something of Cargo.
    pub fn clients(&self) -> Vec<u32> {
        let clients: BTreeSet<u32> = self.builds().map(|it| it.client).collect();
        clients.into_iter().collect()
    }

    /// How long one client waited before each build but the first, once the previous one had ended.
    pub fn think_of(&self, client: u32) -> Vec<f64> {
        let builds: Vec<_> = self.builds().filter(|it| it.client == client).collect();
        builds.windows(2).map(|it| (it[1].at - (it[0].at + it[0].seconds)).max(0.0)).collect()
    }
}

impl Line {
    fn read(line: &str) -> Result<Self, String> {
        let line: Self = serde_json::from_str(line).map_err(|error| error.to_string())?;
        if [line.at, line.seconds, line.cpu].iter().all(|it| (0.0..FOR_EVER).contains(it)) {
            Ok(line)
        } else {
            Err("a time is less than nothing, or longer than a life".into())
        }
    }

    /// As it is in the file.
    pub fn write(&self) -> String {
        text(self)
    }
}

impl Asked {
    /// Whether it is a question for Cargo.
    fn is_build(self) -> bool {
        matches!(self, Self::Check | Self::Clippy | Self::Build | Self::Test)
    }
}

fn text(line: &impl Serialize) -> String {
    serde_json::to_string(line).expect("numbers and words can always be written")
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    const TRACE: &str = r#"{"trace": 2}
{"at": 0.0, "client": 0, "command": "test", "source": 2, "result": "passed", "seconds": 4.0}
{"at": 1.0, "client": 5, "command": "check", "result": "superseded", "seconds": 6.0}
{"at": 6.5, "client": 0, "command": "build", "result": "failed", "seconds": 1.0, "cpu": 0.5}
{"at": 3.0, "client": 5, "command": "test", "source": 3, "risky": true, "result": "passed", "provisional": true, "seconds": 2.0}
{"at": 5.5, "client": 5, "command": "step", "result": "passed", "seconds": 0.0}
{"at": 5.6, "client": 7, "command": "confirm", "result": "passed", "seconds": 9.0, "cpu": 40.0}
"#;

    #[test]
    fn a_client_thinks_between_the_end_of_a_build_and_the_next() {
        let trace = Trace::read(TRACE).unwrap();
        assert_eq!(trace.clients(), [0, 5], "nobody asked anything in the other one");
        assert_eq!(trace.think_of(0), [2.5]);
        assert_eq!(trace.think_of(5), [0.0], "a build that was overtaken left no time to think");
        assert_eq!((trace.lines.len(), trace.builds().count()), (6, 4));
    }

    #[test]
    fn what_is_written_is_read_and_says_only_what_there_is() {
        let trace = Trace::read(TRACE).unwrap();
        let lines: Vec<_> = trace.lines.iter().map(Line::write).collect();
        assert_eq!(lines[5], r#"{"at":6.5,"client":0,"command":"build","result":"failed","seconds":1.0,"cpu":0.5}"#);
        let text = [Trace::first()].into_iter().chain(lines).collect::<Vec<_>>().join("\n");
        assert_eq!(Trace::read(&text), Ok(trace));
    }

    #[test]
    fn content_has_nowhere_to_hide() {
        let with = |field: &str| TRACE.replacen(r#""source": 2"#, field, 1);
        for field in [r#""source": 2, "path": "src/secret.rs""#, r#""source": "a1b2c3""#] {
            let error = Trace::read(&with(field)).unwrap_err();
            assert!(error.starts_with("line 2: "), "{error}");
        }
        assert!(Trace::read(&TRACE.replace("\"check\"", "\"renamed the payment type\"")).is_err());
        assert!(Trace::read(&TRACE.replacen("2}", "2, \"project\": \"secret\"}", 1)).is_err());
    }

    #[test]
    fn another_version_is_refused() {
        assert!(Trace::read(&TRACE.replace(r#""trace": 2"#, r#""trace": 3"#)).unwrap_err().contains("version 2"));
        assert!(Trace::read("").is_err());
        assert!(Trace::read(TRACE.split_once('\n').unwrap().1).is_err());
    }

    #[test]
    fn time_does_not_run_backwards_or_for_ever() {
        for wrong in [r#""seconds": -4.0"#, r#""seconds": 1e999"#, r#""seconds": 1e300"#] {
            assert!(Trace::read(&TRACE.replace(r#""seconds": 4.0"#, wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_damaged_trace_is_refused_or_means_something() {
        read_damaged(&[TRACE], |text| {
            let Ok(trace) = Trace::read(&String::from_utf8_lossy(text)) else { return };
            let waits: Vec<_> = trace.clients().into_iter().flat_map(|it| trace.think_of(it)).collect();
            assert!(waits.iter().all(|it| (0.0..FOR_EVER).contains(it)), "{waits:?}");
        });
    }
}
