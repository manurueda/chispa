//! What to measure, as a person writes it.
//!
//! ```toml
//! question = "Do line tables alone shorten a small edit?"
//! decision = "Whether the tuned recipe sets them"
//! would_change_it = "Less than 5% gained"
//! mode = "incremental"
//!
//! [workload]
//! name = "ripgrep"
//! directory = "../ripgrep"
//! commit = "4649aa9700619f94cf9c66876e9549d83420e16c"
//!
//! [[edit]]
//! name = "E1"
//! patch = "E1.patch"
//!
//! [[setup]]
//! name = "S0"
//! command = ["cargo", "build"]
//!
//! [[setup]]
//! name = "S1"
//! command = ["cargo", "build"]
//! env = { CARGO_PROFILE_DEV_DEBUG = "line-tables-only" }
//! ```
//!
//! Paths are relative to the file. Commands start directly, without a shell, and may use `{source}`,
//! `{target}` and `{store}`: directories that the harness creates, empties and deletes. `{here}` is the
//! directory of the file, for scripts that live next to it. What you write here is published with the
//! results, except the paths.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// One question, and how to answer it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// The question, in one sentence.
    pub question: String,
    /// The decision that depends on the answer.
    pub decision: String,
    /// The result that would change our mind. If there is none, there is nothing to run.
    pub would_change_it: String,
    /// The state from which every sample starts.
    pub mode: Mode,
    /// How many times every setup is measured.
    #[serde(default = "ten")]
    pub blocks: usize,
    /// Blocks before those, which are kept but do not count.
    #[serde(default = "one")]
    pub warmup: usize,
    /// Decides every order. Without one, the harness picks it. It is always recorded.
    pub seed: Option<u64>,
    /// A command that takes longer is stopped, and that is its result.
    #[serde(default = "ten_minutes")]
    pub timeout_seconds: f64,
    /// The setup that the others are compared with. The first one, if it does not say.
    pub baseline: Option<String>,
    /// The code to build.
    pub workload: Workload,
    /// The changes to build after, in `incremental` mode.
    #[serde(default, rename = "edit")]
    pub edits: Vec<Edit>,
    /// What happens in a `life`, in this order.
    #[serde(default, rename = "step")]
    pub steps: Vec<Step>,
    /// The ways of building that are compared.
    #[serde(default, rename = "setup")]
    pub setups: Vec<Setup>,
    /// How to tell whether a result is right.
    pub correct: Option<Correct>,
    /// A program to start twice after each build, with the first and the second time apart.
    /// A `*` in its path stands for anything, and the newest program that matches is taken. Tests from
    /// Cargo 1.100 on are in `{target}/debug/build/<package>/*/out/<name>-*`, and before in
    /// `{target}/debug/deps/<name>-*`.
    pub launch: Option<Vec<String>>,
    /// Several clients at once, instead of one build after another.
    pub clients: Option<Clients>,
    /// The directory of the file.
    #[serde(skip)]
    pub here: PathBuf,
}

/// The state from which a sample starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Nothing built, and an empty store.
    Cold,
    /// A new worktree with nothing built, and whatever the store has.
    Fresh,
    /// Everything built, and nothing changed.
    Noop,
    /// Everything built, and one edit.
    Incremental,
    /// An empty store and no worktree, and then one step after another. Each one finds what the last one left.
    ///
    /// Every edit happens once in a life, on top of those before it, so real commits can follow each other as they
    /// are. Answers are compared with those that the baseline gave in the first block. If one is not the same, or stock
    /// Rust does not confirm it, the run ends there and leaves everything as it was.
    Life,
}

impl fmt::Display for Mode {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        out.write_str(match self {
            Self::Cold => "cold",
            Self::Fresh => "fresh worktree",
            Self::Noop => "nothing changed",
            Self::Incremental => "incremental",
            Self::Life => "one step after another",
        })
    }
}

/// The code to build, at one commit.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workload {
    /// What the results call it. For private code, choose a name that says nothing.
    pub name: String,
    /// A Git repository that has the commit. It is only read: the harness works on its own copies.
    pub directory: PathBuf,
    /// The full commit.
    pub commit: String,
}

/// A change that somebody would really make.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    /// `E1` to `E12`, or another name.
    pub name: String,
    /// The change, as `git diff` writes it.
    pub patch: PathBuf,
    /// Digits that the patch writes and that become another number each time. Without them every block
    /// makes the same change, and a cache answers from the second one on.
    pub vary: Option<String>,
    /// Measure the build after undoing it, as when switching to a branch and back.
    #[serde(default)]
    pub back: bool,
}

/// Something that happens in a life: somebody runs the command, or several people at once, each in their own worktree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// What to call it.
    pub name: String,
    /// Where. A worktree that no step had before is new, and nothing has been built there.
    pub worktrees: Vec<String>,
    /// What each of them changes before. Nothing, if the source stays as it is.
    #[serde(default)]
    pub edits: Vec<String>,
}

/// One way of building.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    /// `S0`, `S1`, or whatever tells it apart.
    pub name: String,
    /// What is timed.
    pub command: Vec<String>,
    /// Builds everything there before it is timed, if the command does not do it by itself. When an edit is taken back,
    /// `chispa test` says again what it knows of the source of before, and builds nothing. Then whatever is timed next
    /// would pay for two edits, and only with this setup.
    pub build: Option<Vec<String>>,
    /// Ends when stock Rust has the last word about the answer, if the command gives one before that. It starts as soon
    /// as the command ends, and it is timed too. It has to end like the command, or the answer was wrong.
    pub confirm: Option<Vec<String>>,
    /// Variables for it. Only a few basic ones are inherited from whoever runs the harness.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// A program that keeps working after the command ends, by name. Its cost is counted too.
    pub daemon: Option<String>,
    /// Ends whatever the setup left running.
    pub stop: Option<Vec<String>>,
    /// Files in which it writes why it did what it did, such as `{store}/journal`. After each step of a life, what they
    /// have gained is copied next to the results, as it is: with paths, so look before you publish it.
    #[serde(default)]
    pub keep: Vec<String>,
}

/// How to tell whether a result is right: build it clean, and ask both the same.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Correct {
    /// Builds with stock Rust from nothing.
    pub clean: Vec<String>,
    /// Its exit code and what it prints must be the same after both builds. With several clients it runs
    /// while the others build, so it should be quick.
    pub answer: Vec<String>,
}

/// Several clients building at once, each in its own worktree.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clients {
    /// How many at once. Each number is measured in every block.
    pub counts: Vec<usize>,
    /// Builds of each client in each block.
    pub builds: usize,
    /// When they build again.
    pub arrival: Arrival,
    /// Where the waits of `closed` come from.
    pub trace: Option<PathBuf>,
    /// How often each client builds, with `open`.
    pub every_seconds: Option<f64>,
}

/// When a client builds again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arrival {
    /// Some time after its last build ended, as an agent does.
    Closed,
    /// When the clock says, even if the last one has not ended.
    Open,
}

fn one() -> usize {
    1
}

fn ten() -> usize {
    10
}

fn ten_minutes() -> f64 {
    600.0
}

impl Scenario {
    /// Reads a scenario file.
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
        Self::parse(&text, path.parent().unwrap_or(Path::new("")))
    }

    /// Reads a scenario whose paths are relative to `base`.
    pub fn parse(text: &str, base: &Path) -> Result<Self, String> {
        let mut scenario: Self = toml::from_str(text).map_err(|error| error.to_string())?;
        scenario.here = base.to_owned();
        let trace = scenario.clients.as_mut().and_then(|it| it.trace.as_mut());
        let patches = scenario.edits.iter_mut().map(|it| &mut it.patch);
        for path in patches.chain(trace).chain([&mut scenario.workload.directory]) {
            *path = base.join(&*path);
        }
        scenario.checked()
    }

    fn checked(self) -> Result<Self, String> {
        match self.problem() {
            Some(problem) => Err(problem),
            None => Ok(self),
        }
    }

    /// Why this cannot be measured, found out before spending hours on it.
    fn problem(&self) -> Option<String> {
        let texts =
            [("question", &self.question), ("decision", &self.decision), ("would_change_it", &self.would_change_it)];
        if let Some((name, _)) = texts.iter().find(|(_, text)| text.trim().is_empty()) {
            return Some(format!("`{name}` is empty: a benchmark that settles nothing is not run"));
        }
        if self.blocks == 0 {
            return Some("`blocks` must be at least 1".into());
        }
        if !(self.timeout_seconds > 0.0 && self.timeout_seconds.is_finite()) {
            return Some("`timeout_seconds` must be more than 0".into());
        }
        if self.setups.is_empty() {
            return Some("there is no [[setup]] to measure".into());
        }
        if self.mode != Mode::Life && (self.mode == Mode::Incremental) == self.edits.is_empty() {
            return Some("`mode = \"incremental\"` needs an [[edit]], and besides it only `life` takes one".into());
        }
        if (self.mode == Mode::Life) == self.steps.is_empty() {
            return Some("`mode = \"life\"` needs a [[step]], and only that mode takes one".into());
        }
        if let Some(setup) = self.setups.iter().find(|it| self.mode != Mode::Life && !it.keep.is_empty()) {
            return Some(format!("`keep` in {} needs `mode = \"life\"`, because it is for each step", setup.name));
        }
        if self.workload.commit.len() != 40 || !self.workload.commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Some("`commit` must be a full commit, 40 hexadecimal digits: a branch moves".into());
        }
        repeated_or_unusable(self.setups.iter().map(|it| &it.name))
            .or_else(|| repeated_or_unusable(self.edits.iter().map(|it| &it.name)))
            .or_else(|| self.setups.iter().find_map(Setup::problem))
            .or_else(|| self.correct.as_ref().and_then(Correct::problem))
            .or_else(|| self.launch.as_ref().and_then(|command| empty("launch", command)))
            .or_else(|| self.edits.iter().find_map(Edit::problem))
            .or_else(|| self.clients.as_ref().and_then(|clients| clients.problem(self)))
            .or_else(|| (self.mode == Mode::Life).then(|| self.problem_of_a_life())?)
            .or_else(|| {
                let known = self.setups.iter().any(|it| it.name == self.baseline());
                (!known).then(|| format!("the baseline `{}` is not one of the setups", self.baseline()))
            })
    }

    fn problem_of_a_life(&self) -> Option<String> {
        if self.clients.is_some() || self.launch.is_some() || self.correct.is_some() {
            let why = "its steps say who builds, and its answers are compared with those of the baseline";
            return Some(format!("a life takes no `clients`, no `launch` and no `correct`: {why}"));
        }
        if let Some(edit) = self.edits.iter().find(|it| it.back || it.vary.is_some()) {
            return Some(format!("{} happens once in a life, so it takes no `vary` and no `back`", edit.name));
        }
        let made = || self.steps.iter().flat_map(|it| &it.edits);
        let once = |edit: &&Edit| made().filter(|name| **name == edit.name).count() == 1;
        if let Some(edit) = self.edits.iter().find(|it| !once(it)) {
            return Some(format!("{} has to happen in one step, once", edit.name));
        }
        if let Some(name) = made().find(|name| !self.edits.iter().any(|edit| edit.name == **name)) {
            return Some(format!("there is no [[edit]] called `{name}`"));
        }
        let names: BTreeSet<&str> = self.steps.iter().map(|it| it.name.as_str()).collect();
        if names.len() < self.steps.len() {
            return Some("two steps have the same name".into());
        }
        self.steps.iter().find_map(Step::problem)
    }

    /// The setup to beat.
    pub fn baseline(&self) -> &str {
        self.baseline.as_deref().unwrap_or(&self.setups[0].name)
    }
}

impl Step {
    fn problem(&self) -> Option<String> {
        let fits = !self.worktrees.is_empty() && [0, self.worktrees.len()].contains(&self.edits.len());
        let problem = || format!("`{}` needs `worktrees`, and an edit for each of them or none", self.name);
        (!fits).then(problem).or_else(|| repeated_or_unusable(self.worktrees.iter()))
    }
}

impl Setup {
    fn problem(&self) -> Option<String> {
        let more = [("build", &self.build), ("confirm", &self.confirm), ("stop", &self.stop)];
        let more = more.iter().filter_map(|(name, command)| empty(name, command.as_ref()?));
        empty("command", &self.command).or_else(|| more.into_iter().next())
    }
}

impl Correct {
    fn problem(&self) -> Option<String> {
        empty("clean", &self.clean).or_else(|| empty("answer", &self.answer))
    }
}

impl Edit {
    fn problem(&self) -> Option<String> {
        let vary = self.vary.as_ref()?;
        let number = vary.bytes().all(|byte| byte.is_ascii_digit()) && !vary.is_empty() && !vary.starts_with('0');
        (!number).then(|| format!("`vary` must be a number that the patch writes, and not `{vary}`"))
    }
}

impl Clients {
    fn problem(&self, scenario: &Scenario) -> Option<String> {
        if scenario.edits.iter().any(|edit| edit.back) {
            return Some("an edit with `back` is measured one build at a time, not with `clients`".into());
        }
        if self.counts.is_empty() || self.counts.contains(&0) {
            return Some("`counts` must say how many clients, each number at least 1".into());
        }
        if self.builds == 0 {
            return Some("`builds` must be at least 1".into());
        }
        if matches!(scenario.mode, Mode::Cold | Mode::Fresh) && self.builds > 1 {
            return Some("a client starts from nothing only once, so `cold` and `fresh` need `builds = 1`".into());
        }
        match self.arrival {
            Arrival::Closed if self.trace.is_none() => Some("`closed` needs a `trace` for its waits".into()),
            Arrival::Open if !self.every_seconds.is_some_and(|every| every > 0.0 && every.is_finite()) => {
                Some("`open` needs `every_seconds`, more than 0".into())
            }
            _ => None,
        }
    }
}

fn empty(name: &str, command: &[String]) -> Option<String> {
    command.first().is_none_or(|program| program.is_empty()).then(|| format!("`{name}` has no program to start"))
}

/// Names become directories and labels, and results are looked up by them.
fn repeated_or_unusable<'a>(names: impl Iterator<Item = &'a String>) -> Option<String> {
    let mut seen = BTreeSet::new();
    for name in names {
        let usable = |byte: u8| byte.is_ascii_alphanumeric() || b"-_+".contains(&byte);
        if name.is_empty() || !name.bytes().all(usable) {
            return Some(format!("`{name}` cannot be a name: use letters, digits, `-`, `_` and `+`"));
        }
        if !seen.insert(name) {
            return Some(format!("there are two called `{name}`"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
question = "Do line tables alone shorten a small edit?"
decision = "Whether the tuned recipe sets them"
would_change_it = "Less than 5% gained"
mode = "incremental"

[workload]
name = "ripgrep"
directory = "../ripgrep"
commit = "4649aa9700619f94cf9c66876e9549d83420e16c"

[[edit]]
name = "E1"
patch = "E1.patch"

[[setup]]
name = "S0"
command = ["cargo", "build"]

[[setup]]
name = "S1"
command = ["cargo", "build"]
env = { CARGO_PROFILE_DEV_DEBUG = "line-tables-only" }
"#;

    fn parse(text: &str) -> Result<Scenario, String> {
        Scenario::parse(text, Path::new("/work/scenarios"))
    }

    fn refused(from: &str, to: &str) -> String {
        assert!(GOOD.contains(from), "nothing to replace: {from}");
        parse(&GOOD.replacen(from, to, 1)).expect_err(to)
    }

    #[test]
    fn a_short_file_is_enough() {
        let scenario = parse(GOOD).unwrap();
        assert_eq!((scenario.blocks, scenario.warmup, scenario.seed, scenario.timeout_seconds), (10, 1, None, 600.0));
        assert_eq!(scenario.baseline(), "S0");
        assert_eq!(scenario.workload.directory, Path::new("/work/scenarios/../ripgrep"));
        assert_eq!(scenario.edits[0].patch, Path::new("/work/scenarios/E1.patch"));
        assert_eq!(scenario.setups[1].env["CARGO_PROFILE_DEV_DEBUG"], "line-tables-only");
    }

    #[test]
    fn a_benchmark_that_settles_nothing_is_not_run() {
        assert!(refused(r#""Less than 5% gained""#, r#""  ""#).contains("would_change_it"));
        assert!(refused("decision = \"Whether the tuned recipe sets them\"\n", "").contains("decision"));
    }

    #[test]
    fn a_typo_is_an_error_and_not_a_default() {
        assert!(refused("mode =", "bloks = 3\nmode =").contains("bloks"));
        assert!(refused("patch = \"E1.patch\"", "patch = \"E1.patch\"\nbck = true").contains("bck"));
    }

    #[test]
    fn what_makes_no_sense_is_refused_before_starting() {
        let clients = |fields: &str| format!("mode = \"incremental\"\nclients = {{ {fields} }}");
        for (from, to, because) in [
            ("mode =", "blocks = 0\nmode =", "blocks"),
            ("mode =", "timeout_seconds = 0\nmode =", "timeout_seconds"),
            ("mode =", "baseline = \"S9\"\nmode =", "S9"),
            ("mode = \"incremental\"", "mode = \"cold\"", "edit"),
            ("[[edit]]\nname = \"E1\"\npatch = \"E1.patch\"", "", "edit"),
            ("name = \"S1\"", "name = \"S0\"", "S0"),
            ("name = \"S1\"", "name = \"../S1\"", "../S1"),
            ("command = [\"cargo\", \"build\"]", "command = []", "command"),
            ("command = [\"cargo\", \"build\"]", "command = [\"x\"]\nconfirm = []", "confirm"),
            ("4649aa9700619f94cf9c66876e9549d83420e16c", "main", "commit"),
            (
                "mode = \"incremental\"",
                &clients("counts = [], builds = 1, arrival = \"open\", every_seconds = 1"),
                "counts",
            ),
            (
                "mode = \"incremental\"",
                &clients("counts = [0], builds = 1, arrival = \"open\", every_seconds = 1"),
                "counts",
            ),
            (
                "mode = \"incremental\"",
                &clients("counts = [2], builds = 0, arrival = \"open\", every_seconds = 1"),
                "builds",
            ),
            ("mode = \"incremental\"", &clients("counts = [2], builds = 1, arrival = \"open\""), "every_seconds"),
            ("mode = \"incremental\"", &clients("counts = [2], builds = 1, arrival = \"closed\""), "trace"),
            ("patch =", "vary = \"x1\"\npatch =", "vary"),
            ("patch =", "vary = \"012\"\npatch =", "vary"),
        ] {
            let error = refused(from, to);
            assert!(error.contains(because), "{to:?} gave {error:?}");
        }
        assert!(parse(&GOOD[..GOOD.find("[[setup]]").unwrap()]).unwrap_err().contains("setup"));
    }

    #[test]
    fn a_life_makes_each_edit_once_and_every_step_says_where() {
        let life = |steps: &str| {
            parse(&GOOD.replace("mode = \"incremental\"", "mode = \"life\"").replacen(
                "[[setup]]",
                &format!("{steps}\n[[setup]]"),
                1,
            ))
        };
        let step = |name: &str, more: &str| format!("[[step]]\nname = '{name}'\n{more}\n");
        let (first, edit) = (step("first", "worktrees = ['a']"), step("edit", "worktrees = ['a']\nedits = ['E1']"));
        let scenario = life(&format!("{first}{edit}")).unwrap();
        assert_eq!((scenario.steps.len(), scenario.steps[1].edits.as_slice()), (2, &["E1".to_owned()][..]));
        for (steps, because) in [
            (String::new(), "[[step]]"),
            (first.clone(), "E1 has to happen"),
            (format!("{edit}{}", edit.replace("'edit'", "'again'")), "E1 has to happen"),
            (format!("{edit}{first}{first}"), "same name"),
            (edit.replace("['E1']", "['E1', 'E2']"), "E2"),
            (edit.replace("['a']", "['a', 'b']"), "an edit for each"),
            (edit.replace("['a']", "['a', 'a']").replace("['E1']", "[]") + &edit.replace("'edit'", "'x'"), "`a`"),
            (format!("{edit}{}", step("nowhere", "worktrees = []")), "nowhere"),
        ] {
            let error = life(&steps).expect_err(&steps);
            assert!(error.contains(because), "{steps} gave {error:?}");
        }
        for more in ["patch = \"E1.patch\"\nback = true", "patch = \"E1.patch\"\nvary = \"42\""] {
            let text = GOOD.replace("patch = \"E1.patch\"", more).replace("\"incremental\"", "\"life\"") + &edit;
            assert!(parse(&text).unwrap_err().contains("once in a life"), "{more}");
        }
        let checked = GOOD.replace("\"incremental\"", "\"life\"") + &edit + "[correct]\nclean = ['x']\nanswer = ['x']";
        assert!(parse(&checked).unwrap_err().contains("correct"));
        assert!(parse(&format!("{GOOD}{first}")).unwrap_err().contains("only that mode"));
        let keeps = GOOD.replacen("[[setup]]", "[[setup]]\nkeep = ['{store}/journal']", 1);
        assert!(parse(&keeps).unwrap_err().contains("`keep`"));
        assert!(parse(&(keeps.replace("\"incremental\"", "\"life\"") + &edit)).is_ok());
    }

    #[test]
    fn some_things_cannot_be_asked_of_several_clients() {
        let clients = "\nclients = { counts = [2], builds = 3, arrival = \"open\", every_seconds = 1 }";
        let edit = &GOOD[GOOD.find("[[edit]]").unwrap()..GOOD.find("[[setup]]").unwrap()];
        for mode in ["cold", "fresh"] {
            let text = GOOD.replace(edit, "").replace("mode = \"incremental\"", &format!("mode = \"{mode}\"{clients}"));
            assert!(parse(&text).unwrap_err().contains("builds"), "{mode} starts from nothing only once");
            assert!(parse(&text.replace("builds = 3", "builds = 1")).is_ok());
        }
        let back = GOOD.replace("patch =", "back = true\npatch =");
        assert!(parse(&back).is_ok());
        let error = parse(&back.replace("mode = \"incremental\"", &format!("mode = \"incremental\"{clients}")));
        assert!(error.unwrap_err().contains("back"));
    }

    /// It is the first thing that people copy.
    #[test]
    fn the_example_is_right() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/ripgrep-debug-info/scenario.toml");
        let scenario = Scenario::read(&path).unwrap();
        let patch = std::fs::read_to_string(&scenario.edits[0].patch).unwrap();
        assert!(patch.contains(scenario.edits[0].vary.as_deref().unwrap()));
        assert_eq!((scenario.setups.len(), scenario.correct.is_some()), (2, true));
    }

    #[test]
    fn several_clients_find_their_trace_next_to_the_scenario() {
        let clients = "mode = \"incremental\"\nclients = { counts = [1, 8], builds = 5, arrival = \"closed\", trace = \"day.jsonl\" }";
        let clients = parse(&GOOD.replace("mode = \"incremental\"", clients)).unwrap().clients.unwrap();
        assert_eq!((clients.arrival, clients.counts), (Arrival::Closed, vec![1, 8]));
        assert_eq!(clients.trace.unwrap(), Path::new("/work/scenarios/day.jsonl"));
    }
}
