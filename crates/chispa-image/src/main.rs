//! The command: reads the arguments and the files, and prints what the library concludes.

#![forbid(unsafe_code)]

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{env, fs, io};

use chispa_image::{Comparison, Conclusion, Finding, ObjectFiles, Report, Verdict, check, compare};
use serde::Serialize;

const USAGE: &str = "\
Says whether a Mach-O file for arm64 is still a valid program, and whether two of them do the same.

  chispa-image check [--json] <file>
  chispa-image compare [--json] <first> <second>

Ends with 0 if every rule holds or both do the same, 1 if not, and 2 if there was something that it could not look at.";

/// We could not look at something, which is not the same as finding it right.
const NOT_CHECKED: u8 = 2;

fn main() -> ExitCode {
    let mut arguments: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let json = arguments.iter().position(|it| it == Path::new("--json"));
    if let Some(place) = json {
        arguments.remove(place);
    }
    let paths: Vec<_> = arguments.iter().map(PathBuf::as_path).collect();
    let ended = match paths[..] {
        [command, file] if command == Path::new("check") => check_file(file, json.is_some()),
        [command, first, second] if command == Path::new("compare") => compare_files([first, second], json.is_some()),
        _ => {
            eprintln!("{USAGE}");
            return NOT_CHECKED.into();
        }
    };
    ended.unwrap_or_else(|error| {
        eprintln!("{error}");
        NOT_CHECKED.into()
    })
}

/// What `check --json` prints.
#[derive(Serialize)]
struct Checked<'a> {
    file: &'a Path,
    verdict: Verdict,
    #[serde(flatten)]
    report: &'a Report,
}

fn check_file(path: &Path, json: bool) -> io::Result<ExitCode> {
    let report = check(&read(path)?, &mut ObjectFiles::default());
    let verdict = report.verdict();
    let text = if json {
        serde_json::to_string(&Checked { file: path, verdict, report: &report })? + "\n"
    } else {
        let conclusion = match verdict {
            Verdict::Valid => "valid",
            Verdict::Broken => "broken",
            Verdict::NotChecked => "nothing wrong in what we checked",
        };
        let lists = [lines("broken", &report.broken), lines("not checked", &report.not_checked)];
        format!("{}: {conclusion}\n{}", path.display(), lists.concat())
    };
    print(&text)?;
    Ok(match verdict {
        Verdict::Valid => ExitCode::SUCCESS,
        Verdict::Broken => ExitCode::FAILURE,
        Verdict::NotChecked => NOT_CHECKED.into(),
    })
}

/// What `compare --json` prints.
#[derive(Serialize)]
struct Compared<'a> {
    files: [&'a Path; 2],
    conclusion: Conclusion,
    #[serde(flatten)]
    comparison: &'a Comparison,
}

fn compare_files(files: [&Path; 2], json: bool) -> io::Result<ExitCode> {
    let comparison = compare(&read(files[0])?, &read(files[1])?);
    let conclusion = comparison.conclusion();
    let text = if json {
        serde_json::to_string(&Compared { files, conclusion, comparison: &comparison })? + "\n"
    } else {
        let words = match conclusion {
            Conclusion::Equivalent => "equivalent",
            Conclusion::Different => "different",
            Conclusion::NotCompared => "nothing different in what we compared",
        };
        let lists = [
            lines("different", &comparison.different),
            lines("explained", &comparison.explained),
            lines("not compared", &comparison.not_compared),
        ];
        format!("{} and {}: {words}\n{}", files[0].display(), files[1].display(), lists.concat())
    };
    print(&text)?;
    Ok(match conclusion {
        Conclusion::Equivalent => ExitCode::SUCCESS,
        Conclusion::Different => ExitCode::FAILURE,
        Conclusion::NotCompared => NOT_CHECKED.into(),
    })
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    fs::read(path).map_err(|error| io::Error::new(error.kind(), format!("cannot read {}: {error}", path.display())))
}

/// One line for each finding.
fn lines(what: &str, findings: &[Finding]) -> String {
    let line = |Finding { rule, message, more }: &Finding| {
        let more = if *more == 0 { String::new() } else { format!(" (and {more} more)") };
        format!("  {what}  {rule}  {message}{more}\n")
    };
    findings.iter().map(line).collect()
}

/// Whoever reads the output can leave before its end, as `head` does. What we found is the same.
fn print(text: &str) -> io::Result<()> {
    match io::stdout().write_all(text.as_bytes()) {
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        ended => ended,
    }
}
