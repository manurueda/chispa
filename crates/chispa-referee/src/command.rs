//! Does what somebody asked, and says how it went.

use std::fmt::{self, Display};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use serde::Serialize;
use tempfile::TempDir;

use crate::cli::{Command, Options, USAGE};
use crate::hunt::{Effort, Found, News, Rivals, Verdict, hunt, repeat, tries};
use crate::lab::{self, End, Given, Lab, NEVER};
use crate::layout::Layout;
use crate::replay::{Bytes, CannotJudge, Finding, Pace, Referee};
use crate::report::{Report, Subject};
use crate::sequence::sequence;
use crate::specimen::{Change, Specimen};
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
        Command::Replay { report, wrapper } => return replay(&report, wrapper.as_deref(), options, stop, out),
        Command::Run { system, seed, steps, go_on, every, without_steps, without_knobs, layout, other_rust } => {
            return with_each_seed(seed, go_on, |seed| {
                let layout = layout.unwrap_or_else(|| Layout::of(seed));
                let project = Specimen { without: without_knobs.clone(), layout, other_rust: other_rust.clone() };
                let steps = sequence(&project, seed, steps, &without_steps);
                Look { system: &system, seed, project, every, options, stop: Arc::clone(&stop) }.look(&steps, out)
            });
        }
    }
    Ok(true)
}

/// Looks with a seed, and with the next ones until something differs or the time is over. Says whether nothing
/// differed.
fn with_each_seed<E>(first: u64, go_on: Duration, mut look: impl FnMut(u64) -> Result<bool, E>) -> Result<bool, E> {
    let started = Instant::now();
    let mut seed = first;
    while look(seed)? {
        if started.elapsed() >= go_on {
            return Ok(true);
        }
        seed = seed.wrapping_add(1);
    }
    Ok(false)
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

/// How it went. A program reads this, and people its text if nothing differs.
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
    seconds: Seconds,
    report: Option<&'a Report<E>>,
}

/// What all the steps took, without what comes after a mistake.
#[derive(Debug, Clone, Copy, Default, Serialize)]
struct Seconds {
    /// The system, to do them.
    system: f64,
    /// Us, to know whether it had done them well.
    judge: f64,
}

impl Seconds {
    fn add(&mut self, pace: &Pace) {
        self.system += pace.system.as_secs_f64();
        self.judge += pace.judge.as_secs_f64();
    }
}

impl<E> Display for Summary<'_, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { system, version, rustc, seed, layout, steps, comparisons, .. } = self;
        let what = match self.who_knows_the_bytes {
            Bytes::Stock => "behaviour and bytes",
            Bytes::Itself => "behaviour, and of bytes with what it makes itself from nothing",
            Bytes::Nobody => "behaviour",
        };
        writeln!(f, "{system}: nothing differs after {steps} steps with seed {seed}, where {layout}.")?;
        write!(f, "{comparisons} comparisons of {what}. ")?;
        let Seconds { system: its, judge: ours } = self.seconds;
        write!(f, "{its:.0} s for the steps and {ours:.0} s to judge them. ")?;
        writeln!(f, "{} files in its store. {version}, {rustc}", self.files_in_store)?;
        if !self.known.is_empty() {
            writeln!(f, "What is known already does not count: {}.", self.known.join(", "))?;
        }
        if let Some(why) = self.could_not_judge.first() {
            writeln!(f, "{} more could not be made. The first one: {why}", self.could_not_judge.len())?;
        }
        Ok(())
    }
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
        let lab = Lab::new(root.path(), limit)?.until_told(stop);
        Ok(Self { lab: lab.with_layout(layout)?, _root: root })
    }

    /// The first line that a command says, among the files of a project, because they choose the compiler.
    fn ask(&self, project: &Specimen, system: &System, command: &[String]) -> io::Result<String> {
        let directory = Worktrees::new(project, &self.lab, system)?.place().workspace;
        let mut lines = Vec::new();
        let mut listen = |line: &str| lines.push(line.to_owned());
        let end = self.lab.run(system, command, &directory, &Given::default(), NEVER, &mut listen);
        let line = lines.into_iter().next().filter(|_| matches!(end, Ok(End::Passed)));
        Ok(line.unwrap_or_else(|| "a version it does not say".into()))
    }

    fn rustc(&self, project: &Specimen) -> io::Result<String> {
        self.ask(project, &System::stock(), &["rustc".into(), "--version".into()])
    }
}

/// Looks for mistakes of one system.
struct Look<'a> {
    system: &'a System,
    seed: u64,
    project: Specimen,
    every: usize,
    options: &'a Options,
    stop: Arc<AtomicBool>,
}

impl Look<'_> {
    fn look(&self, steps: &[Step<Change>], out: &mut dyn Write) -> Result<bool, CannotJudge> {
        let Self { system, seed, project, every, options, stop } = self;
        let bench = Bench::new(options, *seed, project.layout, Arc::clone(stop))?;
        let (version, rustc) = (bench.ask(project, system, &system.version)?, bench.rustc(project)?);
        let file = options.out.clone().unwrap_or_else(|| self.usual_file());
        let report = |bytes: Bytes, found: Found<Change>| Report {
            system: (*system).clone(),
            version: version.clone(),
            rustc: rustc.clone(),
            subject: Subject::Specimen { without: project.without.clone(), other_rust: project.other_rust.clone() },
            layout: project.layout,
            seed: *seed,
            bytes,
            found,
        };
        let (mut seconds, mut is_new) = (Seconds::default(), true);
        let mut tell = |news: News<'_, Change>| match news {
            News::Step(pace) => {
                seconds.add(&pace);
                eprintln!("{}", describe(&pace, steps));
            }
            News::Found(bytes, found) => {
                // The one at the end says it if this does not work.
                let _ = write_down(&file, &report(bytes, found.clone()));
                warn(found, &file, std::mem::take(&mut is_new));
            }
        };
        let rivals = Rivals { stock: &System::stock_for(system), system };
        let effort = Effort { every: *every, patience: options.patience };
        let Verdict { bytes, judged, doubts, kept, found } =
            hunt(project, &bench.lab, rivals, steps, effort, &mut tell)?;
        let report = found.map(|found| report(bytes, found));
        if let Some(report) = &report {
            write_down(&file, report)?;
        }
        let summary = Summary {
            differs: report.is_some(),
            system: &system.name,
            version: &version,
            rustc: &rustc,
            seed: *seed,
            layout: project.layout,
            steps: steps.len(),
            comparisons: judged,
            who_knows_the_bytes: bytes,
            could_not_judge: &doubts,
            known: &system.known,
            files_in_store: kept,
            seconds,
            report: report.as_ref(),
        };
        match (options.json, &report) {
            (true, _) => print(&summary, out)?,
            (false, None) => write!(out, "{summary}")?,
            (false, Some(report)) => {
                writeln!(out, "{report}\n{judged} comparisons, 1 wrong.")?;
                writeln!(out, "To repeat it: chispa-referee replay {}", file.display())?;
            }
        }
        Ok(report.is_none())
    }

    /// Where the report goes if nobody says it.
    fn usual_file(&self) -> PathBuf {
        format!("referee-{}-{}.json", self.system.name.replace(['/', ' '], "-"), self.seed).into()
    }
}

/// Writes a report where there may be one already, which is there until the new one is complete.
fn write_down<E: Serialize>(file: &Path, report: &Report<E>) -> io::Result<()> {
    let draft = file.with_extension("draft");
    fs::write(&draft, serde_json::to_string_pretty(report)? + "\n")?;
    fs::rename(draft, file)
}

/// What people hear of each step.
fn describe<E: Display>(Pace { after, system, judge }: &Pace, steps: &[Step<E>]) -> String {
    let step = after.checked_sub(1).and_then(|index| steps.get(index));
    let what = step.map_or_else(|| "the first build".into(), ToString::to_string);
    let (system, judge) = (system.as_secs_f64(), judge.as_secs_f64());
    format!("{after:>3} of {}, {system:.1} s and {judge:.1} s to judge it: {what}", steps.len())
}

/// Tells people that there is something, and how far the search for a shorter way to it has come.
fn warn<E: Display>(found: &Found<E>, file: &Path, is_new: bool) {
    if is_new {
        let what: Vec<_> = found.differences.iter().map(|it| it.what.as_str()).collect();
        eprintln!("After step {} there is something wrong: {}.", found.from, what.join(", "));
        eprintln!("The report is in {}. Now it looks for a shorter way to it.", file.display());
    } else if found.repeated == 0 {
        let steps: Vec<_> = found.steps.iter().map(ToString::to_string).collect();
        eprintln!("This is enough, {} of them: {}", steps.len(), steps.join("; "));
    }
}

fn replay(
    path: &Path,
    wrapper: Option<&Path>,
    options: &Options,
    stop: Arc<AtomicBool>,
    out: &mut dyn Write,
) -> Result<bool, CannotJudge> {
    let mut report = read(path, wrapper)?;
    let Subject::Specimen { without, other_rust } = report.subject.clone();
    let project = Specimen { without, layout: report.layout, other_rust };
    let bench = Bench::new(options, report.seed, report.layout, stop)?;
    report.version = bench.ask(&project, &report.system, &report.system.version)?;
    report.rustc = bench.rustc(&project)?;
    let stock = System::stock_for(&report.system);
    let mut referee = Referee::new(&project, &bench.lab, &stock, &report.system);
    // Whoever stopped the hunt may have done it before anybody repeated anything.
    let times = report.found.repeated.max(tries(&report.found.steps));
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

/// A report about the program that is here, if somebody says which one that is.
fn read(path: &Path, wrapper: Option<&Path>) -> io::Result<Report<Change>> {
    let report = serde_json::from_str::<Report<Change>>(&fs::read_to_string(path)?);
    let report = report.map_err(|error| io::Error::other(format!("this is not one of our reports: {error}")))?;
    let Some(wrapper) = wrapper else { return Ok(report) };
    Ok(Report { system: report.system.with_wrapper(wrapper)?, ..report })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> Options {
        Options { json: false, out: None, limit: 60, patience: Duration::ZERO }
    }

    fn said(command: Command, json: bool) -> String {
        let mut out = Vec::new();
        let options = Options { json, ..options() };
        assert!(run(command, &options, Arc::default(), &mut out).unwrap());
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn our_workspace_chooses_its_compiler() {
        let rustc =
            Bench::new(&options(), 0, Layout::default(), Arc::default()).unwrap().rustc(&Specimen::default()).unwrap();
        let channel = include_str!("../../../rust-toolchain.toml")
            .lines()
            .find_map(|line| line.strip_prefix("channel = \"")?.strip_suffix('"'));
        assert!(rustc.starts_with(&format!("rustc {} ", channel.unwrap())), "{rustc}");
    }

    #[test]
    fn a_report_tells_one_build_of_a_wrapper_from_the_next() {
        let bench = Bench::new(&options(), 0, Layout::default(), Arc::default()).unwrap();
        let wrapper = tempfile::NamedTempFile::new().unwrap();
        let system = System::wrapper(wrapper.path());
        let version = |content: &str| {
            fs::write(wrapper.path(), content).unwrap();
            bench.ask(&Specimen::default(), &system, &system.version).unwrap()
        };
        assert_ne!(version("one"), version("two"));
    }

    #[test]
    fn people_hear_what_was_compared_and_what_could_not_be() {
        let summary = Summary::<()> {
            differs: false,
            system: "mine",
            version: "mine 1.2",
            rustc: "rustc 1.100.1",
            seed: 5,
            layout: Layout::Plain,
            steps: 40,
            comparisons: 38,
            who_knows_the_bytes: Bytes::Itself,
            could_not_judge: &["no space".into(), "no time".into()],
            known: &["libone".into(), "app".into()],
            files_in_store: 12,
            seconds: Seconds { system: 61.6, judge: 30.2 },
            report: None,
        };
        let expected = format!(
            "mine: nothing differs after 40 steps with seed 5, where {}.\n\
             38 comparisons of behaviour, and of bytes with what it makes itself from nothing. 62 s for the steps and \
             30 s to judge them. 12 files in its store. mine 1.2, rustc 1.100.1\n\
             What is known already does not count: libone, app.\n\
             2 more could not be made. The first one: no space\n",
            Layout::Plain
        );
        assert_eq!(summary.to_string(), expected);
    }

    #[test]
    fn it_goes_on_with_the_next_seeds_until_something_differs_or_the_time_is_over() {
        let looked = |go_on, differs| {
            let mut seeds = vec![];
            let look = |seed| {
                seeds.push(seed);
                Ok::<_, ()>(seed != differs)
            };
            (with_each_seed(7, go_on, look).unwrap(), seeds)
        };
        assert_eq!(looked(Duration::ZERO, 9), (true, vec![7]));
        assert_eq!(looked(Duration::from_secs(60), 9), (false, vec![7, 8, 9]));
    }

    #[test]
    fn people_hear_how_long_each_step_took() {
        let pace = |after| Pace { after, system: Duration::from_millis(1240), judge: Duration::from_millis(900) };
        let steps = [Step::Edit(7), Step::Clean];
        assert_eq!(describe(&pace(0), &steps), "  0 of 2, 1.2 s and 0.9 s to judge it: the first build");
        assert_eq!(describe(&pace(1), &steps), "  1 of 2, 1.2 s and 0.9 s to judge it: 7");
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
