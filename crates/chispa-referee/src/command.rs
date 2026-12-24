//! Does what somebody asked, and says how it went.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use crate::cli::{Command, Options, USAGE};
use crate::history::History;
use crate::hunt::{Rivals, Verdict, hunt, repeat};
use crate::lab::{self, End, Given, Lab};
use crate::layout::Layout;
use crate::project::Project;
use crate::replay::{Bytes, CannotJudge, Finding, Referee};
use crate::report::{Report, Subject};
use crate::sequence::sequence;
use crate::specimen::Specimen;
use crate::step::Step;
use crate::system::System;
use crate::worktree::Worktrees;

/// Does it, and says whether nothing differs. When `stop` is set it gives up and leaves nothing behind.
pub fn run(
    command: Command,
    options: &Options,
    stop: Arc<AtomicBool>,
    out: &mut dyn Write,
) -> Result<bool, CannotJudge> {
    match command {
        Command::Help => write!(out, "{USAGE}")?,
        Command::Systems => systems(options.json, out)?,
        Command::Replay(report) => return replay(&report, options, stop, out),
        Command::Run { system, seed, steps, every, without_steps, without_knobs, layout, git } => {
            let usual = if git.is_none() { Layout::of(seed) } else { Layout::default() };
            let layout = layout.unwrap_or(usual);
            let look = Look { system: *system, seed, layout, every, options, stop };
            return match git {
                None => {
                    let specimen = Specimen { without: without_knobs.clone(), layout };
                    let steps = sequence(&specimen, seed, steps, &without_steps);
                    look.look(&specimen, Subject::Specimen { without: without_knobs }, &steps, out)
                }
                Some((repository, count)) => {
                    let history = History::open(&repository, count)?;
                    let steps = sequence(&history, seed, steps, &without_steps);
                    look.look(&history, Subject::Git(history.clone()), &steps, out)
                }
            };
        }
    }
    Ok(true)
}

fn systems(json: bool, out: &mut dyn Write) -> io::Result<()> {
    let example = System::wrapper(Path::new("/path/to/wrapper"));
    if json {
        return print(&[System::stock(), example], out);
    }
    writeln!(
        out,
        "\
stock              Cargo and rustc as they come, with incremental builds. Nothing should ever differ.
wrapper=<program>  Any RUSTC_WRAPPER, without incremental builds.
<file>             Anything else. This one says the same as wrapper=/path/to/wrapper, and only the name
                   is needed: the rest is what Cargo does. {{store}} is an empty directory of ours.
"
    )?;
    print(&example, out)
}

fn print<T: Serialize>(what: &T, out: &mut dyn Write) -> io::Result<()> {
    writeln!(out, "{}", serde_json::to_string_pretty(what)?)
}

/// What a program can read.
#[derive(Serialize)]
struct Summary<'a, E> {
    differs: bool,
    system: &'a str,
    version: &'a str,
    rustc: &'a str,
    seed: u64,
    layout: Layout,
    steps: usize,
    comparisons: usize,
    who_knows_the_bytes: Bytes,
    could_not_judge: &'a [String],
    known: &'a [String],
    files_in_store: u64,
    report: Option<&'a Report<E>>,
}

/// A lab in a directory that disappears with it.
struct Bench {
    lab: Lab,
    _root: TempDir,
}

impl Bench {
    /// The same seed is always in the same place, so that a report can repeat what happened there.
    fn new(options: &Options, seed: u64, layout: Layout, stop: Arc<AtomicBool>) -> io::Result<Self> {
        let root = lab::place(&format!("chispa-referee-{seed}"))?;
        let limit = Duration::from_secs(options.limit);
        let lab = Lab::new(root.path(), options.cargo_home.as_deref(), limit)?.until_told(stop);
        Ok(Self { lab: lab.with_layout(layout)?, _root: root })
    }

    /// The first line that a command says, among the files of a project, because they choose the compiler.
    fn ask<P: Project>(&self, project: &P, system: &System, command: &[String]) -> io::Result<String> {
        let directory = Worktrees::new(project, &self.lab, system)?.place().workspace;
        let mut lines = Vec::new();
        let mut listen = |line: &str| lines.push(line.to_owned());
        let until = |time| self.lab.is_too_long(time);
        let end = self.lab.run(system, command, &directory, &Given::default(), &until, &mut listen);
        let line = lines.into_iter().next().filter(|_| matches!(end, Ok(End::Passed)));
        Ok(line.unwrap_or_else(|| "a version it does not say".into()))
    }

    fn rustc<P: Project>(&self, project: &P) -> io::Result<String> {
        self.ask(project, &System::stock(), &["rustc".into(), "--version".into()])
    }
}

struct Look<'a> {
    system: System,
    seed: u64,
    layout: Layout,
    every: usize,
    options: &'a Options,
    stop: Arc<AtomicBool>,
}

impl Look<'_> {
    fn look<P: Project>(
        self,
        project: &P,
        subject: Subject,
        steps: &[Step<P::Edit>],
        out: &mut dyn Write,
    ) -> Result<bool, CannotJudge> {
        let Self { system, seed, layout, every, options, stop } = self;
        let bench = Bench::new(options, seed, layout, stop)?;
        let (version, rustc) = (bench.ask(project, &system, &system.version)?, bench.rustc(project)?);
        let rivals = Rivals { stock: &System::stock_for(&system), system: &system };
        let mut tell = |Finding { after, differences, .. }: &Finding| {
            let what: Vec<_> = differences.iter().map(|it| it.what.as_str()).collect();
            eprintln!("After step {after} there is something wrong: {}.", what.join(", "));
            eprintln!("Now it looks for the shortest way to it, and that can take longer.");
        };
        let Verdict { bytes, judged, doubts, kept, found } =
            hunt(project, &bench.lab, rivals, steps, every, &mut tell)?;
        let (name, known) = (system.name.clone(), system.known.clone());
        let report = found.map(|found| Report {
            system,
            version: version.clone(),
            rustc: rustc.clone(),
            subject,
            layout,
            seed,
            bytes,
            found,
        });
        let file = options
            .out
            .clone()
            .unwrap_or_else(|| format!("referee-{}-{seed}.json", name.replace(['/', ' '], "-")).into());
        if let Some(report) = &report {
            fs::write(&file, serde_json::to_string_pretty(report).map_err(io::Error::from)? + "\n")?;
        }
        if options.json {
            let summary = Summary {
                differs: report.is_some(),
                system: &name,
                version: &version,
                rustc: &rustc,
                seed,
                layout,
                steps: steps.len(),
                comparisons: judged,
                who_knows_the_bytes: bytes,
                could_not_judge: &doubts,
                known: &known,
                files_in_store: kept,
                report: report.as_ref(),
            };
            print(&summary, out)?;
            return Ok(report.is_none());
        }
        if let Some(report) = &report {
            writeln!(out, "{report}\nTo repeat it: chispa-referee replay {}", file.display())?;
            return Ok(false);
        }
        let what = match bytes {
            Bytes::Stock => "behaviour and bytes",
            Bytes::Itself => "behaviour, and of bytes with what it makes itself from nothing",
            Bytes::Nobody => "behaviour",
        };
        let count = steps.len();
        writeln!(out, "{name}: nothing differs after {count} steps with seed {seed}, where {layout}.")?;
        writeln!(out, "{judged} comparisons of {what}. {kept} files in its store. {version}, {rustc}")?;
        if !known.is_empty() {
            writeln!(out, "What is known already does not count: {}.", known.join(", "))?;
        }
        if let Some(why) = doubts.first() {
            writeln!(out, "{} more could not be made. The first one: {why}", doubts.len())?;
        }
        Ok(true)
    }
}

fn replay(path: &Path, options: &Options, stop: Arc<AtomicBool>, out: &mut dyn Write) -> Result<bool, CannotJudge> {
    /// What steps mean depends on what was built.
    #[derive(Deserialize)]
    struct Head {
        subject: Subject,
        #[serde(default)]
        layout: Layout,
    }
    let text = fs::read_to_string(path)?;
    let Head { subject, layout } = read(&text)?;
    match subject {
        Subject::Specimen { without } => replay_with(&Specimen { without, layout }, read(&text)?, options, stop, out),
        Subject::Git(history) => replay_with(&history, read(&text)?, options, stop, out),
    }
}

fn read<T: DeserializeOwned>(text: &str) -> io::Result<T> {
    serde_json::from_str(text).map_err(|error| io::Error::other(format!("this is not one of our reports: {error}")))
}

fn replay_with<P: Project>(
    project: &P,
    mut report: Report<P::Edit>,
    options: &Options,
    stop: Arc<AtomicBool>,
    out: &mut dyn Write,
) -> Result<bool, CannotJudge> {
    let bench = Bench::new(options, report.seed, report.layout, stop)?;
    report.version = bench.ask(project, &report.system, &report.system.version)?;
    report.rustc = bench.rustc(project)?;
    let stock = System::stock_for(&report.system);
    let mut referee = Referee::new(project, &bench.lab, &stock, &report.system);
    let times = report.found.repeated;
    let (again, last) = repeat(&mut referee, &report.found.steps, times)?;
    report.bytes = referee.bytes();
    report.found.again = again;
    let Some(Finding { differences, said, .. }) = last else {
        let (name, steps) = (&report.system.name, report.found.steps.len());
        let often = if times > 1 { format!(", {times} times") } else { String::new() };
        match options.json {
            true => print(&serde_json::json!({ "differs": false, "steps": steps, "repeated": times }), out)?,
            false => writeln!(out, "{name}: nothing differs any more after the same {steps} steps{often}.")?,
        }
        return Ok(true);
    };
    (report.found.differences, report.found.said) = (differences, said);
    match options.json {
        true => print(&serde_json::json!({ "differs": true, "report": report }), out)?,
        false => write!(out, "{report}")?,
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(command: Command, json: bool) -> String {
        let mut out = Vec::new();
        let options = Options { json, out: None, cargo_home: None, limit: 60 };
        assert!(run(command, &options, Arc::default(), &mut out).unwrap());
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn our_workspace_chooses_its_compiler() {
        let options = Options { json: false, out: None, cargo_home: None, limit: 60 };
        let rustc =
            Bench::new(&options, 0, Layout::default(), Arc::default()).unwrap().rustc(&Specimen::default()).unwrap();
        let channel = include_str!("../../../rust-toolchain.toml")
            .lines()
            .find_map(|line| line.strip_prefix("channel = \"")?.strip_suffix('"'));
        assert!(rustc.starts_with(&format!("rustc {} ", channel.unwrap())), "{rustc}");
    }

    #[test]
    fn a_report_tells_one_build_of_a_wrapper_from_the_next() {
        let options = Options { json: false, out: None, cargo_home: None, limit: 60 };
        let bench = Bench::new(&options, 0, Layout::default(), Arc::default()).unwrap();
        let wrapper = tempfile::NamedTempFile::new().unwrap();
        let system = System::wrapper(wrapper.path());
        let version = |content: &str| {
            fs::write(wrapper.path(), content).unwrap();
            bench.ask(&Specimen::default(), &system, &system.version).unwrap()
        };
        assert_ne!(version("one"), version("two"));
    }

    #[test]
    fn it_explains_itself() {
        assert_eq!(said(Command::Help, false), USAGE);
        let systems = said(Command::Systems, false);
        assert!(systems.contains("stock") && systems.contains("wrapper=<program>"), "{systems}");
        // The example can be copied into a file.
        let example = &systems[systems.find("\n{").unwrap()..];
        assert_eq!(serde_json::from_str::<System>(example).unwrap().env["RUSTC_WRAPPER"], "/path/to/wrapper");
        let known: Vec<System> = serde_json::from_str(&said(Command::Systems, true)).unwrap();
        assert_eq!(known[0], System::stock());
    }
}
