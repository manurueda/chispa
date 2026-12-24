//! What people type.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::str::FromStr;

use crate::layout::Layout;
use crate::specimen::Knob;
use crate::step::Step;
use crate::system::System;

/// How to use it.
pub const USAGE: &str = "\
Replays edits through a cache or an engine and compares every answer with a clean build.

  chispa-referee run --system <system> [options]   look for mistakes
  chispa-referee replay <report>                   repeat what a report says
  chispa-referee systems                           what can be under test, and how to add yours

  --seed <n>          where the steps come from (1)
  --steps <n>         how many (40)
  --every <n>         compare after every so many steps, and at the end (1, or 5 with --git): the next
                      edit may repair what one broke, but in a large project a clean build is slow
  --without <a,b>     leave out some kinds of steps or some knobs
  --layout <name>     where the worktrees are: plain, nested, far, linked or old-disk (one for each seed, or
                      plain with --git)
  --known <a,b>       do not count differences with any of these in their name, because we know why. If there are
                      spaces, as in \"bytes /app\", all of the words have to be there
  --git <repository>  build the last commits of a repository instead of our own workspace
  --commits <n>       how many of them (20)
  --cargo-home <dir>  a CARGO_HOME with what the repository downloads, because we never download
  --limit <seconds>   the longest that a build may take (120, or 1200 with --git)
  --out <file>        where to write the report (referee-<system>-<seed>.json)
  --json              print the result as JSON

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
        /// How many there are between two comparisons.
        every: usize,
        /// Kinds of steps that are left out.
        without_steps: Vec<String>,
        /// Knobs of our own workspace that are left out.
        without_knobs: Vec<Knob>,
        /// Where the worktrees are, if it does not depend on the seed.
        layout: Option<Layout>,
        /// A repository to build instead, and how many of its commits.
        git: Option<(PathBuf, usize)>,
    },
    /// To repeat what a report says.
    Replay(PathBuf),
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
    /// A home of Cargo with the dependencies.
    pub cargo_home: Option<PathBuf>,
    /// The longest that a build may take, in seconds.
    pub limit: u64,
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
        "replay" => Command::Replay(given.words.remove(0).into()),
        "systems" => Command::Systems,
        "help" | "--help" | "-h" => Command::Help,
        _ => return Err(format!("There is no command {verb}. There are run, replay and systems.")),
    };
    if let Some(word) = given.words.first() {
        return Err(format!("I do not know what to do with {word}."));
    }
    let path = |name: &str| given.values.get(name).map(PathBuf::from);
    let limit = given.number("limit", if given.values.contains_key("git") { 1200 } else { 120 })?;
    Ok((command, Options { json: given.json, out: path("out"), cargo_home: path("cargo-home"), limit }))
}

/// The options that have a value.
const VALUES: [&str; 12] =
    ["system", "seed", "steps", "every", "without", "known", "layout", "git", "commits", "cargo-home", "limit", "out"];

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

    /// The words between commas.
    fn list(&self, name: &str) -> impl Iterator<Item = &str> {
        self.values.get(name).into_iter().flat_map(|value| value.split(',')).filter(|word| !word.is_empty())
    }

    fn run(&self) -> Result<Command, String> {
        let mut system = System::named(self.values.get("system").ok_or("Say what is under test with --system.")?)?;
        system.known.extend(self.list("known").map(Into::into));
        let (steps, knobs): (Vec<_>, Vec<_>) = self.list("without").partition(|name| Step::<()>::KINDS.contains(name));
        let knob = |name: &str| Knob::ALL.into_iter().find(|knob| knob.name() == name);
        let unknown = |name: &str| format!("{name} is neither a kind of step nor a knob.");
        let commits = self.number("commits", 20)?;
        let layout = |name: &String| {
            let found = Layout::ALL.iter().copied().find(|it| it.name() == name);
            found.ok_or_else(|| format!("There is no layout {name} here."))
        };
        let git = self.values.get("git").map(|repository| (repository.into(), commits));
        Ok(Command::Run {
            system: Box::new(system),
            seed: self.number("seed", 1)?,
            steps: self.number("steps", 40)?,
            every: self.number("every", if git.is_some() { 5 } else { 1 })?,
            without_steps: steps.into_iter().map(Into::into).collect(),
            without_knobs: knobs
                .into_iter()
                .map(|name| knob(name).ok_or_else(|| unknown(name)))
                .collect::<Result<_, _>>()?,
            layout: self.values.get("layout").map(layout).transpose()?,
            git,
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
            every: 1,
            without_steps: vec![],
            without_knobs: vec![],
            layout: None,
            git: None,
        };
        assert_eq!(command, expected);
        assert_eq!(options, Options { json: false, out: None, cargo_home: None, limit: 120 });
    }

    #[test]
    fn everything_can_be_said() {
        let line = "run --json --seed 7 --system stock --steps 9 --every 2 --without damage,quiet-file --git /repo --layout far \
                    --commits 5 --cargo-home /home --limit 30 --out /report --known libone,app";
        let (command, options) = parsed(line).unwrap();
        let expected = Command::Run {
            system: Box::new(System { known: vec!["libone".into(), "app".into()], ..System::stock() }),
            seed: 7,
            steps: 9,
            every: 2,
            without_steps: vec!["damage".into()],
            without_knobs: vec![Knob::QuietFile],
            layout: Some(Layout::Far),
            git: Some(("/repo".into(), 5)),
        };
        assert_eq!(command, expected);
        let (out, cargo_home) = (Some("/report".into()), Some("/home".into()));
        assert_eq!(options, Options { json: true, out, cargo_home, limit: 30 });
        let (command, options) = parsed("run --system stock --git /repo").unwrap();
        assert!(matches!(command, Command::Run { every: 5, .. }));
        assert_eq!(options.limit, 1200);
        assert_eq!(parsed("replay /report").unwrap().0, Command::Replay("/report".into()));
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
        wrong("run --system stock --without damage,nothing", "nothing");
        wrong("run --system stock --stpes 5", "--stpes");
        wrong("run --system stock --layout upside-down", "upside-down");
        wrong("replay", "report");
        wrong("run --system stock surprise", "surprise");
    }
}
