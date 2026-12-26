//! Measures the floors of the operating system: the least that starting a process, linking, hashing or saving
//! takes, whatever Chispa does. The question, the method and the answers are in the README next to it.

mod case;
mod events;
mod files;
mod gpu;
mod hashing;
mod measure;
mod programs;
mod socket;
mod sys;
mod table;

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use case::Cases;
use chispa_bench::machine::{Machine, ThisMachine};
use measure::Plan;

const USAGE: &str = "floors measure --out FILE [--blocks 100] [--warmup 5] [--minutes 60] [--seed 1]
               [--workspace DIR]   a workspace to build with nothing to do; its toolchain is the one measured
               [--threads N]       at most so many at once; without it, one for each processor
               [--work DIR]        where everything is written
               [--clones DIR]      the same for clones, if DIR is on a file system that can clone
floors table FILE...";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let went = match arguments.first().map(String::as_str) {
        Some("measure") => measure(&arguments[1..]),
        Some("table") => arguments[1..].iter().try_for_each(|file| {
            let text = fs::read_to_string(file).map_err(|error| format!("{file}: {error}"))?;
            println!("{}", table::table(&text)?);
            Ok(())
        }),
        Some(socket::ANSWER) => socket::answer(),
        _ => Err(USAGE.into()),
    };
    match went {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

struct Options {
    out: PathBuf,
    plan: Plan,
    workspace: PathBuf,
    work: PathBuf,
    clones: Option<PathBuf>,
    threads: usize,
}

impl Options {
    fn read(arguments: &[String]) -> Result<Self, String> {
        let mut options = Self {
            out: PathBuf::new(),
            plan: Plan { warmup: 5, blocks: 100, seed: 1, enough: Duration::from_secs(3600) },
            workspace: ".".into(),
            work: std::env::temp_dir(),
            clones: None,
            threads: ThisMachine.cores(),
        };
        for pair in arguments.chunks(2) {
            let [name, value] = pair else { return Err(USAGE.into()) };
            let number = || value.parse::<u64>().map_err(|_| format!("{name} needs a number"));
            match name.as_str() {
                "--out" => options.out = value.into(),
                "--blocks" => options.plan.blocks = number()? as usize,
                "--warmup" => options.plan.warmup = number()? as usize,
                "--minutes" => options.plan.enough = Duration::from_secs(number()? * 60),
                "--seed" => options.plan.seed = number()?,
                "--threads" => options.threads = number()?.clamp(1, ThisMachine.cores() as u64) as usize,
                "--workspace" => options.workspace = value.into(),
                "--work" => options.work = value.into(),
                "--clones" => options.clones = Some(value.into()),
                _ => return Err(USAGE.into()),
            }
        }
        if options.out.as_os_str().is_empty() { Err(USAGE.into()) } else { Ok(options) }
    }
}

fn measure(arguments: &[String]) -> Result<(), String> {
    let options = Options::read(arguments)?;
    // The programs start in other folders, so the paths have to be whole.
    let temporary = |folder: &PathBuf| {
        folder.canonicalize().and_then(tempfile::tempdir_in).map_err(|error| format!("{folder:?}: {error}"))
    };
    let work = temporary(&options.work)?;
    let clones = temporary(options.clones.as_ref().unwrap_or(&options.work))?;
    let workspace = options.workspace.canonicalize().map_err(|error| format!("{:?}: {error}", options.workspace))?;

    let mut cases = Cases::default();
    let tools = programs::add(&mut cases, work.path(), &workspace)?;
    hashing::add(&mut cases, options.threads);
    files::add(&mut cases, work.path(), clones.path())?;
    socket::add(&mut cases, options.threads)?;
    events::add(&mut cases, work.path());
    gpu::add(&mut cases, work.path());
    cases.left_out.iter().for_each(|it| eprintln!("left out: {it}"));

    let mut out = fs::File::create(&options.out).map_err(|error| format!("{:?}: {error}", options.out))?;
    let mut write = |line: &serde_json::Value| writeln!(out, "{line}").map_err(|error| error.to_string());
    let mut header = measure::header(&cases, &options.plan, &tools, work.path(), clones.path());
    header["threads"] = options.threads.into();
    write(&header)?;
    measure::measure(&mut cases, &options.plan, &mut write)
}
