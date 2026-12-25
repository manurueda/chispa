//! What people type.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use crate::layout::Layout;
use crate::sequence::DECK;
use crate::specimen::Knob;
use crate::system::System;

/// How to use it.
pub const USAGE: &str = "\
Replays edits through a cache or an engine and compares every answer with a clean build.

  chispa-referee run --system <system> [options]   look for mistakes
  chispa-referee replay <report> [options]         repeat what a report says
  chispa-referee systems                           what can be under test, and how to add yours

  --seed <n>          where the steps come from (1)
  --steps <n>         how many (40)
  --minutes <n>       if nothing differs, go on with the next seeds until so many have passed
  --every <n>         compare after every so many steps, and at the end (1). More is faster, and the next
                      edit may repair what one broke
  --without <a,b>     leave out some kinds of steps or some knobs
  --layout <name>     where the worktrees are: plain, nested, far, linked or old-disk (one for each seed)
  --known <a,b>       do not count differences with any of these in their name, because we know why. If there are
                      spaces, as in \"bytes /app\", all of the words have to be there
  --other-rust <name> another toolchain that rustup has, to go from one to the other and back
  --limit <seconds>   the longest that a build may take (120)
  --patience <n>      for how many minutes to look for a shorter way to what is wrong (10)
  --out <file>        where to write the report (referee-<system>-<seed>.json)
  --json              print the result as JSON
  --wrapper <program> with replay: this one in the place of the RUSTC_WRAPPER of the report, which can be from
                      another computer

It says each step on the standard error, and how long it took. As soon as something is wrong there is a report, and it
gets better while it looks for a shorter way.

It ends with 0 if nothing differs, 1 if something does, and 2 if it could not judge.
";

/// What somebody wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// To look for mistakes.
    Run {
        /// Who is under test.
        system: Box<System>,
        /// Where the steps come from.
        seed: u64,
        /// How many there are.
        steps: usize,
        /// How long to go on with the next seeds, if nothing differs.
        go_on: Duration,
        /// How many there are between two comparisons.
        every: usize,
        /// Kinds of steps that are left out.
        without_steps: Vec<String>,
        /// Knobs that are left out.
        without_knobs: Vec<Knob>,
        /// Where the worktrees are, if it does not depend on the seed.
        layout: Option<Layout>,
        /// Another toolchain, to go to it and back.
        other_rust: Option<String>,
    },
    /// To repeat what a report says.
    Replay {
        /// The report.
        report: PathBuf,
        /// What goes in the place of rustc, if it is not the program that the report says.
        wrapper: Option<PathBuf>,
    },
    /// To know what can be under test.
    Systems,
    /// To know how to use it.
    Help,
}

/// How to do it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// Whether a program is going to read the result.
    pub json: bool,
    /// Where to write a report, if not in the usual place.
    pub out: Option<PathBuf>,
    /// The longest that a build may take, in seconds.
    pub limit: u64,
    /// The longest that it may look for a shorter way to what is wrong.
    pub patience: Duration,
}

/// Understands the arguments, or says what is wrong with them.
pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<(Command, Options), String> {
    let mut arguments = arguments.into_iter();
    let verb = arguments.next().ok_or("Say what to do: run, replay or systems.")?;
    let mut given = Given { json: false, words: vec![], values: BTreeMap::new() };
    while let Some(argument) = arguments.next() {
        match argument.strip_prefix("--") {
            Some("json") => given.json = true,
            Some(name) if VALUES.contains(&name) => {
                let value = arguments.next().ok_or_else(|| format!("{argument} needs a value."))?;
                given.values.insert(name.into(), value);
            }
            Some(_) => return Err(format!("There is no option {argument}.")),
            None => given.words.push(argument),
        }
    }
    let command = match verb.as_str() {
        "run" => given.run()?,
        "replay" if given.words.is_empty() => return Err("Say which report to replay.".into()),
        "replay" => {
            let wrapper = given.values.get("wrapper").map(PathBuf::from);
            Command::Replay { report: given.words.remove(0).into(), wrapper }
        }
        "systems" => Command::Systems,
        "help" | "--help" | "-h" => Command::Help,
        _ => return Err(format!("There is no command {verb}. There are run, replay and systems.")),
    };
    if let Some(word) = given.words.first() {
        return Err(format!("I do not know what to do with {word}."));
    }
    let out = given.values.get("out").map(PathBuf::from);
    let (limit, patience) = (given.number("limit", 120)?, given.minutes("patience", 10.0)?);
    Ok((command, Options { json: given.json, out, limit, patience }))
}

/// The options that have a value.
const VALUES: [&str; 13] = [
    "system",
    "seed",
    "steps",
    "minutes",
    "every",
    "without",
    "known",
    "layout",
    "other-rust",
    "limit",
    "patience",
    "out",
    "wrapper",
];

struct Given {
    json: bool,
    words: Vec<String>,
    values: BTreeMap<String, String>,
}

impl Given {
    fn number<T: FromStr>(&self, name: &str, default: T) -> Result<T, String> {
        let value = self.values.get(name).map(|value| value.parse());
        value.unwrap_or(Ok(default)).map_err(|_| format!("--{name} needs a number."))
    }

    fn minutes(&self, name: &str, default: f64) -> Result<Duration, String> {
        let minutes: f64 = self.number(name, default)?;
        Duration::try_from_secs_f64(minutes * 60.0).map_err(|_| format!("--{name} needs a number of minutes."))
    }

    /// The words between commas.
    fn list(&self, name: &str) -> impl Iterator<Item = &str> {
        self.values.get(name).into_iter().flat_map(|value| value.split(',')).filter(|word| !word.is_empty())
    }

    fn run(&self) -> Result<Command, String> {
        let mut system = System::named(self.values.get("system").ok_or("Say what is under test with --system.")?)?;
        system.known.extend(self.list("known").map(Into::into));
        let is_a_step = |name: &&str| DECK.iter().any(|(kind, _)| kind == name);
        let (steps, knobs): (Vec<_>, Vec<_>) = self.list("without").partition(is_a_step);
        let knob = |name: &str| Knob::all().find(|knob| knob.name() == name);
        let unknown = |name: &str| format!("{name} is neither a kind of step nor a knob.");
        let layout = |name: &String| {
            let found = Layout::ALL.iter().copied().find(|it| it.name() == name);
            found.ok_or_else(|| format!("There is no layout {name} here."))
        };
        Ok(Command::Run {
            system: Box::new(system),
            seed: self.number("seed", 1)?,
            steps: self.number("steps", 40)?,
            go_on: self.minutes("minutes", 0.0)?,
            every: self.number("every", 1)?,
            without_steps: steps.into_iter().map(Into::into).collect(),
            without_knobs: knobs
                .into_iter()
                .map(|name| knob(name).ok_or_else(|| unknown(name)))
                .collect::<Result<_, _>>()?,
            layout: self.values.get("layout").map(layout).transpose()?,
            other_rust: self.values.get("other-rust").cloned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<(Command, Options), String> {
        parse(line.split_whitespace().map(Into::into))
    }

    #[test]
    fn the_shortest_line_has_sensible_values() {
        let (command, options) = parsed("run --system stock").unwrap();
        let expected = Command::Run {
            system: Box::new(System::stock()),
            seed: 1,
            steps: 40,
            go_on: Duration::ZERO,
            every: 1,
            without_steps: vec![],
            without_knobs: vec![],
            layout: None,
            other_rust: None,
        };
        assert_eq!(command, expected);
        let patience = Duration::from_secs(600);
        assert_eq!(options, Options { json: false, out: None, limit: 120, patience });
    }

    #[test]
    fn everything_can_be_said() {
        let line = "run --json --seed 7 --system stock --steps 9 --every 2 --without damage,quiet-file --layout far \
                    --limit 30 --out /report --known libone,app --minutes 0.5 --patience 2 --other-rust 1.96.0";
        let (command, options) = parsed(line).unwrap();
        let expected = Command::Run {
            system: Box::new(System { known: vec!["libone".into(), "app".into()], ..System::stock() }),
            seed: 7,
            steps: 9,
            go_on: Duration::from_secs(30),
            every: 2,
            without_steps: vec!["damage".into()],
            without_knobs: vec![Knob::QuietFile],
            layout: Some(Layout::Far),
            other_rust: Some("1.96.0".into()),
        };
        assert_eq!(command, expected);
        let (out, patience) = (Some("/report".into()), Duration::from_secs(120));
        assert_eq!(options, Options { json: true, out, limit: 30, patience });
        let replay = |wrapper| Command::Replay { report: "/report".into(), wrapper };
        assert_eq!(parsed("replay /report").unwrap().0, replay(None));
        assert_eq!(parsed("replay /report --wrapper /mine").unwrap().0, replay(Some("/mine".into())));
        assert_eq!(parsed("systems").unwrap().0, Command::Systems);
        assert_eq!(parsed("--help").unwrap().0, Command::Help);
    }

    #[test]
    fn a_mistake_is_explained() {
        let wrong = |line: &str, expected: &str| {
            let error = parsed(line).unwrap_err();
            assert!(error.contains(expected), "{line}: {error}");
        };
        wrong("", "run, replay or systems");
        wrong("walk", "walk");
        wrong("run", "--system");
        wrong("run --system", "--system");
        wrong("run --system stock --seed x", "--seed");
        wrong("run --system stock --minutes -1", "--minutes");
        wrong("run --system stock --without damage,nothing", "nothing");
        wrong("run --system stock --stpes 5", "--stpes");
        wrong("run --system stock --layout upside-down", "upside-down");
        wrong("replay", "report");
        wrong("run --system stock surprise", "surprise");
    }
}
