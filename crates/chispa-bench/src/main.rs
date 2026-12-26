//! Measures builds by the benchmark protocol. `chispa-bench help` says how.

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use chispa_bench::cli::{self, Order, Request};
use chispa_bench::clock::ThisClock;
use chispa_bench::conclusions::Conclusions;
use chispa_bench::history::Point;
use chispa_bench::machine::{self, ThisMachine};
use chispa_bench::results::Run;
use chispa_bench::run::{self, End, World};
use chispa_bench::scenario::Scenario;
use chispa_bench::{history, hunts, night, report, summary};

/// Where everything is built. Spotlight does not look into directories with this ending.
const WORK: &str = "chispa-bench.noindex";
/// We did not understand what was asked.
const MISUNDERSTOOD: u8 = 2;

fn main() -> ExitCode {
    let request = match cli::parse(std::env::args_os().skip(1)) {
        Ok(request) => request,
        Err(error) => {
            eprintln!("error: {error}\n\n{}", cli::HELP);
            return ExitCode::from(MISUNDERSTOOD);
        }
    };
    match answer(&request) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn answer(request: &Request) -> Result<(), String> {
    match request {
        Request::Help => print!("{}", cli::HELP),
        Request::Report { results, out } => write_report(results, out)?,
        Request::Run(order) => measure(order)?,
        Request::Night { chispa, commit, number, others } => {
            let subject = night::Subject { chispa, commit, number: *number };
            write_down(&night::measure(&subject, others, &|line| eprintln!("{line}"))?)?;
        }
        Request::Hunts { night, reports } => write_down(&hunts::of(&read(night, history::read)?, reports)?)?,
        Request::News(nights) => tell(nights)?,
    }
    Ok(())
}

fn write_down(points: &[Point]) -> Result<(), String> {
    for point in points {
        println!("{}", serde_json::to_string(point).map_err(|error| error.to_string())?);
    }
    Ok(())
}

/// Says all that has changed. It is an error if something is worse since the last night, so that somebody hears of it.
fn tell(nights: &Path) -> Result<(), String> {
    let points = read(nights, history::read)?;
    let news = history::news(&points);
    news.iter().for_each(|it| println!("- {}{it}", if it.is_new { "**New.** " } else { "" }));
    match news.iter().filter(|it| it.is_new && it.change.is_worse()).count() {
        0 => Ok(()),
        many => Err(format!("since the last night there is something worse, {many} of the numbers")),
    }
}

fn measure(order: &Order) -> Result<(), String> {
    let scenario = Scenario::read(&order.scenario)?;
    let started = machine::ask(&["date", "-u", "+%Y-%m-%dT%H:%M:%SZ"]).ok_or("`date` does not say what day it is")?;
    let results = order.results(&started);
    if results.exists() {
        return Err(format!("{} is there already, and samples are never written over", results.display()));
    }
    let stop = chispa_process::stop_when_asked().map_err(|error| error.to_string())?;
    let request = run::Request {
        scenario: &scenario,
        name: &results.file_stem().unwrap_or_default().to_string_lossy(),
        started: &started,
        // Short enough to copy it by hand into the scenario.
        seed: scenario.seed.unwrap_or_else(|| RandomState::new().hash_one(()) >> 32),
        results: &results,
        work: &order.work.clone().unwrap_or_else(std::env::temp_dir).join(WORK),
        noisy: order.noisy,
    };
    let clock = ThisClock::new(&stop);
    let world = World { machine: &ThisMachine, clock: &clock, stop: &stop, say: &|line| eprintln!("{line}") };
    let end = run::run(&request, &world);
    // However it ended, what was measured can be read.
    let reported = if results.exists() {
        println!("{}", results.display());
        write_report(std::slice::from_ref(&results), &results.with_extension("html"))
    } else {
        Ok(())
    };
    match end? {
        End::Complete => reported,
        End::Stopped => Err("somebody stopped it before the end".into()),
    }
}

fn write_report(results: &[PathBuf], out: &Path) -> Result<(), String> {
    let runs = results.iter().map(|path| read(path, Run::read)).collect::<Result<Vec<_>, _>>()?;
    let cases = summary::cases(&runs);
    let is_page = out.extension().is_some_and(|it| it == "md");
    let report = if is_page { report::markdown(&runs, &cases) } else { report::html(&runs, &cases) };
    fs::write(out, report).map_err(|error| format!("{}: {error}", out.display()))?;
    println!("{}\n{}", out.display(), Conclusions::of(&runs, &cases));
    Ok(())
}

/// Reads a file and names it if something is wrong with it.
fn read<T>(path: &Path, parse: fn(&str) -> Result<T, String>) -> Result<T, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string());
    text.and_then(|text| parse(&text)).map_err(|error| format!("{}: {error}", path.display()))
}
