//! What people can ask for, as words on a command line.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

/// What `chispa-bench help` prints.
pub const HELP: &str = "\
Measures builds by the benchmark protocol of Chispa.

  chispa-bench run SCENARIO.toml         measure, and leave the samples and a report next to it
      --out SAMPLES.jsonl                leave them here instead
      --work DIRECTORY                   build here, if the temporary directory has no room
      --noisy                            measure even if the machine is not quiet, and mark every sample
  chispa-bench report SAMPLES.jsonl...   write the report of one run, or of several together
      --out REPORT.html                  leave it here, instead of next to the samples
      --out TABLES.md                    only tables, for a page of the documentation
  chispa-bench night CHISPA COMMIT NUMBER [TOOLCHAIN...]
                                         say what everything costs with a program of Chispa, a line of JSON for each
                                         question. NUMBER says how many commits `main` had with that one
  chispa-bench hunts NIGHT.jsonl REPORTS say how many answers the hunts for wrong ones compared that night, and how
                                         many were wrong. In REPORTS there is a folder for each machine
  chispa-bench news NIGHTS.jsonl         say what has changed in all those nights, and between which commits

It ends with 0 if it did what you asked, with 1 if it could not or somebody stopped it, and with 2 if it did
not understand you. `news` ends with 1 if something is worse since the last night.
";

/// One thing to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Print [`HELP`].
    Help,
    /// Measure.
    Run(Order),
    /// Write a report.
    Report {
        /// The samples of each run.
        results: Vec<PathBuf>,
        /// Where to leave it.
        out: PathBuf,
    },
    /// Say what everything costs.
    Night {
        /// The program of Chispa.
        chispa: PathBuf,
        /// The commit that it comes from.
        commit: String,
        /// How many commits `main` had with it.
        number: u64,
        /// Other versions of Rust to compare with.
        others: Vec<String>,
    },
    /// Say how the hunts of that night went.
    Hunts {
        /// What that night has found out.
        night: PathBuf,
        /// What the hunts have left.
        reports: PathBuf,
    },
    /// Say what has changed.
    News(PathBuf),
}

/// What to measure, and where to leave it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Order {
    /// The scenario.
    pub scenario: PathBuf,
    /// Where to leave the samples, if the person chose.
    pub out: Option<PathBuf>,
    /// Where to build, if the person chose.
    pub work: Option<PathBuf>,
    /// Measure even if the machine is not quiet.
    pub noisy: bool,
}

impl Order {
    /// Where the samples go. If nobody chose, next to the scenario and with the time in the name.
    pub fn results(&self, started: &str) -> PathBuf {
        self.out.clone().unwrap_or_else(|| {
            let scenario = self.scenario.file_stem().unwrap_or_default().to_string_lossy();
            let started: String = started.chars().filter(|letter| letter.is_ascii_alphanumeric()).collect();
            self.scenario.with_file_name(format!("{scenario}-{started}.jsonl"))
        })
    }
}

/// Reads a command line, without the name of the program.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Request, String> {
    let mut words = Words(args.into_iter().collect());
    if words.flag("--help") | words.flag("-h") {
        return Ok(Request::Help);
    }
    let request = match words.next().as_deref().and_then(OsStr::to_str) {
        None | Some("help") => Request::Help,
        Some("run") => {
            let order = words.order()?;
            Request::Run(Order { scenario: words.path("a scenario")?, ..order })
        }
        Some("report") => {
            let out = words.file("--out", &["html", "md"])?;
            words.no_more_options()?;
            let results: Vec<PathBuf> = words.0.drain(..).map(PathBuf::from).collect();
            let out = match (&results[..], out) {
                ([], _) => return Err("`report` takes files of samples".into()),
                (_, Some(out)) => out,
                ([one], None) => one.with_extension("html"),
                _ => return Err("say with --out where to leave the report of several runs".into()),
            };
            Request::Report { results, out }
        }
        Some("night") => {
            words.no_more_options()?;
            let chispa = words.path("a program of Chispa")?;
            let commit = words.text("a commit")?;
            let number = words.text("a number")?.parse().map_err(|_| "the number of the commit is not a number")?;
            let others = std::iter::from_fn(|| words.next().map(|it| it.to_string_lossy().into_owned())).collect();
            Request::Night { chispa, commit, number, others }
        }
        Some("hunts") => {
            Request::Hunts { night: words.path("the results of a night")?, reports: words.path("a folder of reports")? }
        }
        Some("news") => Request::News(words.path("the results of all the nights")?),
        Some(other) => return Err(format!("nobody knows how to `{other}`")),
    };
    words.no_more_options()?;
    match words.next() {
        Some(word) => Err(format!("`{}` is one too many", word.display())),
        None => Ok(request),
    }
}

/// What is left to understand.
struct Words(Vec<OsString>);

impl Words {
    fn next(&mut self) -> Option<OsString> {
        (!self.0.is_empty()).then(|| self.0.remove(0))
    }

    fn path(&mut self, what: &str) -> Result<PathBuf, String> {
        self.next().map(PathBuf::from).ok_or_else(|| format!("it takes {what}"))
    }

    fn text(&mut self, what: &str) -> Result<String, String> {
        self.path(what).map(|it| it.to_string_lossy().into_owned())
    }

    fn flag(&mut self, name: &str) -> bool {
        let found = self.0.iter().position(|word| word == name);
        found.map(|at| self.0.remove(at)).is_some()
    }

    fn value(&mut self, name: &str) -> Result<Option<PathBuf>, String> {
        let Some(at) = self.0.iter().position(|word| word == name) else { return Ok(None) };
        self.0.remove(at);
        if at == self.0.len() {
            return Err(format!("{name} takes a path"));
        }
        Ok(Some(self.0.remove(at).into()))
    }

    /// Where to write something. The end of its name says what it is, so that nobody writes a report over
    /// the samples it came from.
    fn file(&mut self, name: &str, kinds: &[&str]) -> Result<Option<PathBuf>, String> {
        let file = self.value(name)?;
        match &file {
            Some(file) if !kinds.iter().any(|kind| file.extension() == Some(OsStr::new(kind))) => {
                let kinds = kinds.join(" or .");
                Err(format!("what {name} names has to end in .{kinds}, and `{}` does not", file.display()))
            }
            _ => Ok(file),
        }
    }

    /// The options of measuring. The scenario comes later.
    fn order(&mut self) -> Result<Order, String> {
        let (out, work, noisy) = (self.file("--out", &["jsonl"])?, self.value("--work")?, self.flag("--noisy"));
        self.no_more_options()?;
        Ok(Order { out, work, noisy, ..Order::default() })
    }

    fn no_more_options(&self) -> Result<(), String> {
        match self.0.iter().find(|word| word.as_encoded_bytes().starts_with(b"-")) {
            Some(word) => Err(format!("`{}` is not an option here, or it is there twice", word.display())),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn read(line: &str) -> Result<Request, String> {
        parse(line.split_whitespace().map(OsString::from))
    }

    fn order(scenario: &str) -> Order {
        Order { scenario: scenario.into(), ..Order::default() }
    }

    #[test]
    fn measuring_takes_a_scenario_and_a_few_options() {
        assert_eq!(read("run a.toml"), Ok(Request::Run(order("a.toml"))));
        let all = Order { out: Some("x.jsonl".into()), work: Some("/big".into()), noisy: true, ..order("a.toml") };
        assert_eq!(read("run --noisy a.toml --out x.jsonl --work /big"), Ok(Request::Run(all)));
    }

    #[test]
    fn a_night_takes_a_program_and_where_it_comes_from_and_any_versions_of_rust() {
        let others = vec!["stable".into(), "nightly".into()];
        let night = Request::Night { chispa: "bin/chispa".into(), commit: "abc".into(), number: 412, others };
        assert_eq!(read("night bin/chispa abc 412 stable nightly"), Ok(night));
        assert!(read("night bin/chispa abc").is_err() && read("night bin/chispa 412 abc").is_err());
        let hunts = Request::Hunts { night: "night.jsonl".into(), reports: "hunts".into() };
        assert_eq!(read("hunts night.jsonl hunts"), Ok(hunts));
        assert_eq!(read("news all.jsonl"), Ok(Request::News("all.jsonl".into())));
    }

    #[test]
    fn a_report_goes_next_to_its_samples() {
        let report = |results: &[&str], out: &str| {
            Ok(Request::Report { results: results.iter().map(PathBuf::from).collect(), out: out.into() })
        };
        assert_eq!(read("report runs/1.jsonl"), report(&["runs/1.jsonl"], "runs/1.html"));
        assert_eq!(read("report 1.jsonl 2.jsonl --out all.html"), report(&["1.jsonl", "2.jsonl"], "all.html"));
        assert_eq!(read("report 1.jsonl --out page.md"), report(&["1.jsonl"], "page.md"));
        assert!(read("report 1.jsonl 2.jsonl").unwrap_err().contains("--out"), "whose name would it take?");
    }

    #[test]
    fn samples_cannot_be_written_over_by_mistake() {
        assert!(read("report 1.jsonl --out 2.jsonl").unwrap_err().contains(".html"));
        assert!(read("run a.toml --out a.html").unwrap_err().contains(".jsonl"));
    }

    #[test]
    fn what_is_not_understood_is_said() {
        for (line, because) in [
            ("measure a.toml", "measure"),
            ("run", "scenario"),
            ("run a.toml b.toml", "b.toml"),
            ("run a.toml --quick", "--quick"),
            ("run a.toml --out", "--out"),
            ("run a.toml --out x.jsonl --out y.jsonl", "--out"),
            ("report", "samples"),
            ("report 1.jsonl --noisy", "--noisy"),
        ] {
            let error = read(line).expect_err(line);
            assert!(error.contains(because), "{line}: {error}");
        }
    }

    #[test]
    fn help_is_easy_to_find() {
        for line in ["", "help", "--help", "-h", "run --help"] {
            assert_eq!(read(line), Ok(Request::Help), "{line:?}");
        }
    }

    #[test]
    fn samples_get_a_name_of_their_own() {
        let started = "2027-01-02T03:04:05Z";
        assert_eq!(order("scenarios/a.toml").results(started), Path::new("scenarios/a-20270102T030405Z.jsonl"));
        let chosen = Order { out: Some("x.jsonl".into()), ..order("a.toml") };
        assert_eq!(chosen.results(started), Path::new("x.jsonl"));
    }
}
