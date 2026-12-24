//! From the command that showed a contradiction to a smaller one that still does.
//!
//! The command of a person may build a whole workspace and run a thousand tests, and whoever has to mend the engine
//! needs one. So we take away what may have nothing to do with it, and both sides are asked again:
//!
//! 1. The other tests. All of them, if it is about an error: then it is enough to compile.
//! 2. The other packages, and the other programs of the one that is left.
//! 3. The options that say how to go about it, such as the profile.
//! 4. The features, if nothing has to run.
//!
//! First everything at once, because the smallest command takes the least and is nearly always enough. If that one does
//! not show it, one thing after another.
//!
//! Nothing may run that nobody has asked to run. So a test keeps its features, because without one it may do for real
//! what it only pretended to do. Whatever leaves something out or forbids it stays, and so does what we do not know.

use std::mem::discriminant;
use std::path::Path;
use std::slice;

use chispa_engine::{Answer, CompileError, Package, Target};

use crate::compare::{Comparison, Difference, compare, is_same};
use crate::verdict::{Command, Verdict, WITH_A_VALUE};

/// Options that choose packages.
const PACKAGES: [&str; 5] = ["-p", "--all", "--exclude", "--package", "--workspace"];

/// Options that choose which of their programs.
const PROGRAMS: [&str; 11] = [
    "--all-targets",
    "--bench",
    "--benches",
    "--bin",
    "--bins",
    "--doc",
    "--example",
    "--examples",
    "--lib",
    "--test",
    "--tests",
];

/// Options that add features.
const FEATURES: [&str; 3] = ["-F", "--all-features", "--features"];

/// Options that say how to go about it.
const HOW: [&str; 11] =
    ["-j", "-q", "-r", "-v", "--color", "--jobs", "--no-fail-fast", "--profile", "--quiet", "--release", "--verbose"];

/// One thing about which an engine was wrong.
pub struct Case<'a> {
    verdict: &'a Verdict,
    what: What<'a>,
}

#[derive(Clone, Copy)]
enum What<'a> {
    /// This test ends in two ways.
    Test(&'a Difference),
    /// Only one of them refuses the program, and says this about it.
    Error(&'a CompileError),
}

/// What came of looking for a smaller command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Search {
    /// The smallest one that shows the same, if any did.
    pub found: Option<Command>,
    /// What both were asked, in that order, and whether it showed the same.
    pub tried: Vec<(Command, bool)>,
    /// Whether there was time for all of it.
    pub is_finished: bool,
}

impl<'a> Case<'a> {
    /// The first thing about which an engine was wrong, if it was. A test that both have run says more than another one.
    pub fn of(verdict: &'a Verdict) -> Option<Self> {
        let what = match verdict.comparison()? {
            Comparison::DifferentBehaviour { tests } => {
                let is_missing = |it: &&Difference| it.engine.is_none() || it.stock.is_none();
                What::Test(tests.iter().min_by_key(|it| (it.test.name.is_none(), is_missing(it)))?)
            }
            Comparison::TooPermissive { errors } | Comparison::TooStrict { errors } => {
                What::Error(errors.iter().find(|it| it.at.is_some()).or(errors.first())?)
            }
            Comparison::Agreement | Comparison::SameConclusion { .. } | Comparison::NotComparable { .. } => {
                return None;
            }
        };
        Some(Self { verdict, what })
    }

    /// Whether these two answers to a smaller question differ in the same way, and are from the same two.
    pub fn is_shown_by(&self, engine: &Answer, stock: &Answer) -> bool {
        let is_from = |before: Option<&Answer>, now: &Answer| before.is_some_and(|it| it.engine == now.engine);
        let now = compare(engine, stock);
        is_from(self.verdict.engine(), engine)
            && is_from(self.verdict.stock(), stock)
            && self.verdict.comparison().is_some_and(|it| discriminant(it) == discriminant(&now))
            && match (self.what, &now) {
                (What::Test(it), Comparison::DifferentBehaviour { tests }) => tests.contains(it),
                (What::Error(it), Comparison::TooPermissive { errors } | Comparison::TooStrict { errors }) => {
                    errors.iter().any(|other| is_same(it, other))
                }
                _ => false,
            }
    }

    /// Looks for a smaller command, in a project with these packages. `shows` asks both and says whether that
    /// [shows the same](Self::is_shown_by), or nothing if there is no more time.
    pub fn search(&self, packages: &[Package], shows: &mut dyn FnMut(&Command) -> Option<bool>) -> Search {
        let mut search = Search::default();
        let (whole, alone) = (Words::of(&self.verdict.subject().command), self.alone());
        let steps = self.steps(&alone, packages);
        let mut ask = |words: &Words| {
            let command = words.command();
            let is_shown = shows(&command)?;
            if is_shown {
                search.found = Some(command.clone());
            }
            search.tried.push((command, is_shown));
            Some(is_shown)
        };
        search.is_finished = shrink(&whole, alone, &steps, &mut ask).is_some();
        search
    }

    /// The same command for only this: one test if it has a name to choose it by, or nothing to run if it is about an
    /// error.
    fn alone(&self) -> Words {
        let command = &self.verdict.subject().command;
        match self.what {
            // Whatever else had to be in a name does not matter if this is all of it.
            What::Test(Difference { test, .. }) if test.name.as_ref().is_some_and(|it| !it.contains(' ')) => {
                Words::of(&command.only(slice::from_ref(test))).without(Use::Names)
            }
            What::Error(_) if command.is_test() => {
                let mut alone = Words::of(command).without(Use::Names);
                alone.theirs.clear();
                let no_run = (Use::Rest, vec!["--no-run".to_owned()]);
                if !alone.ours.contains(&no_run) {
                    alone.ours.push(no_run);
                }
                alone
            }
            What::Test(_) | What::Error(_) => Words::of(command),
        }
    }

    /// What may be too much in a command that is only about this.
    fn steps(&self, alone: &Words, packages: &[Package]) -> Vec<Step> {
        let (package, program) = self.place(packages).unzip();
        let package = package.map(|it| Step::Only(Use::Packages, vec!["-p".into(), it.name.clone()]));
        let program = program.flatten().map(|it| Step::Only(Use::Programs, it));
        let can_go = |what| what == Use::How || what == Use::Features && matches!(self.what, What::Error(_));
        let others = alone.ours.iter().filter(|it| can_go(it.0)).map(|it| Step::Without(it.1.clone()));
        package.into_iter().chain(program).chain(others).collect()
    }

    /// The package where it happens, and the options that choose the program in it.
    fn place<'p>(&self, packages: &'p [Package]) -> Option<(&'p Package, Option<Vec<String>>)> {
        let find = |is_it: &dyn Fn(&Target) -> bool| {
            packages.iter().find_map(|package| Some((package, package.targets.iter().find(|it| is_it(it))?)))
        };
        let begins = |file: &str| {
            let (package, target) = find(&|it| it.src_path == Path::new(file))?;
            Some((package, target.options()))
        };
        match self.what {
            What::Test(it) => {
                // Not every engine says in which program a test is.
                let stock = || self.verdict.stock()?.tests.iter().find(|test| it.test.covers(test))?.program.as_deref();
                let program = it.test.program.as_deref().or_else(stock)?;
                let Some(library) = program.strip_prefix("doc-tests ") else { return begins(program) };
                let (package, _) = find(&|it| it.name == library && is_library(it))?;
                Some((package, Some(vec!["--doc".into()])))
            }
            What::Error(it) => {
                let (file, _line) = it.at.as_deref()?.rsplit_once(':')?;
                begins(file).or_else(|| {
                    let around = packages.iter().filter(|it| Path::new(file).starts_with(&it.dir));
                    let package = around.max_by_key(|it| it.dir.components().count())?;
                    // It is in a module, and nobody says of what. Most are of the library.
                    Some((package, package.targets.iter().find(|it| is_library(it)).and_then(Target::options)))
                })
            }
        }
    }
}

fn is_library(target: &Target) -> bool {
    target.options().is_some_and(|it| it == ["--lib"])
}

/// Asks about smaller and smaller commands, from the one that is only about what we look for. Returns nothing if there
/// was no time for all of it.
fn shrink(whole: &Words, alone: Words, steps: &[Step], shows: &mut dyn FnMut(&Words) -> Option<bool>) -> Option<()> {
    let smallest = steps.iter().fold(alone.clone(), |it, step| step.take(it));
    if smallest == *whole || shows(&smallest)? {
        return Some(());
    }
    // If this one does not show it either, it does not happen again here, and it would be in vain to go on.
    if smallest == alone || !shows(&alone)? {
        return Some(());
    }
    let mut best = alone;
    for step in steps {
        let smaller = step.take(best.clone());
        // An answer can take minutes, so nothing is asked twice.
        if smaller != best && smaller != smallest && shows(&smaller)? {
            best = smaller;
        }
    }
    Some(())
}

/// Something that may be too much in a command.
enum Step {
    /// Everything that is for this, except what these words choose.
    Only(Use, Vec<String>),
    /// This option.
    Without(Vec<String>),
}

impl Step {
    fn take(&self, mut from: Words) -> Words {
        match self {
            Self::Only(what, words) => from.only(*what, words),
            Self::Without(option) => {
                from.ours.retain(|it| it.1 != *option);
                from
            }
        }
    }
}

/// What an option is for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Use {
    Packages,
    Programs,
    Features,
    How,
    /// It is not an option. It has to be in the name of a test.
    Names,
    /// Something that nobody takes away.
    Rest,
}

impl Use {
    fn of(word: &str) -> Self {
        // `--test=one` and `-pleaf` have their value in them.
        let option = if word.starts_with("--") { word.split('=').next() } else { word.get(..2) };
        let is_in = |all: &[&str]| option.is_some_and(|it| all.contains(&it));
        match word {
            _ if !word.starts_with('-') => Self::Names,
            _ if is_in(&PACKAGES) => Self::Packages,
            _ if is_in(&PROGRAMS) => Self::Programs,
            _ if is_in(&FEATURES) => Self::Features,
            _ if is_in(&HOW) => Self::How,
            _ => Self::Rest,
        }
    }
}

/// The words of a command by what they are for, in their order.
#[derive(Debug, Clone, PartialEq)]
struct Words {
    dir: String,
    action: Option<String>,
    /// For Cargo, each option with its value.
    ours: Vec<(Use, Vec<String>)>,
    /// For the test programs, from `--` on.
    theirs: Vec<String>,
}

impl Words {
    fn of(command: &Command) -> Self {
        let mut words = command.args.iter().cloned();
        let (dir, action) = (command.dir.clone(), words.next());
        let (mut ours, mut theirs) = (Vec::new(), Vec::new());
        while let Some(word) = words.next() {
            if word == "--" {
                theirs = [word].into_iter().chain(words.by_ref()).collect();
            } else {
                let value = if WITH_A_VALUE.contains(&&*word) { words.next() } else { None };
                ours.push((Use::of(&word), [word].into_iter().chain(value).collect()));
            }
        }
        Self { dir, action, ours, theirs }
    }

    fn command(&self) -> Command {
        let ours = self.ours.iter().flat_map(|it| &it.1);
        Command { dir: self.dir.clone(), args: self.action.iter().chain(ours).chain(&self.theirs).cloned().collect() }
    }

    fn without(mut self, what: Use) -> Self {
        self.ours.retain(|it| it.0 != what);
        self
    }

    /// With only these words for something. They go after those that choose packages.
    fn only(self, what: Use, words: &[String]) -> Self {
        if self.ours.iter().filter(|it| it.0 == what).map(|it| &it.1[..]).eq([words]) {
            return self;
        }
        let mut only = self.without(what);
        let at = only.ours.iter().take_while(|it| it.0 == Use::Packages).count();
        only.ours.insert(at, (what, words.to_vec()));
        only
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::TestName;
    use crate::examples::{about, at, says, settle};

    /// `leaf` has a library with modules and a test, and `plain` two programs. The test of `tool` is in the root.
    fn packages() -> Vec<Package> {
        let target = |kind: &str, name: &str, source: &str| Target {
            kind: vec![kind.into()],
            name: name.into(),
            src_path: source.into(),
        };
        let package = |name: &str, dir: &str, targets| Package { name: name.into(), dir: dir.into(), targets };
        vec![
            package("tool", "", vec![target("test", "all", "tests/all.rs")]),
            package(
                "leaf",
                "leaf",
                vec![target("lib", "leaf", "leaf/src/lib.rs"), target("test", "outside", "leaf/tests/outside.rs")],
            ),
            package(
                "plain",
                "plain",
                vec![target("bin", "plain", "plain/src/main.rs"), target("custom-build", "x", "plain/build.rs")],
            ),
        ]
    }

    /// One of `ohm` that stock Rust contradicts.
    fn wrong(command: &str, ohm: &str, stock: &str) -> Verdict {
        settle(&Verdict::answered(about(command), says("ohm", ohm), at(1)), stock)
    }

    /// Looks for a smaller command, and returns what was found and what was tried.
    fn search(verdict: &Verdict, shows: impl Fn(&str) -> bool) -> (Option<String>, Vec<String>) {
        let mut shows = |it: &Command| Some(shows(&it.to_string()));
        let search = Case::of(verdict).unwrap().search(&packages(), &mut shows);
        assert!(search.is_finished);
        (search.found.map(|it| it.to_string()), search.tried.iter().map(|it| it.0.to_string()).collect())
    }

    /// The first command that is tried, which is the smallest.
    fn smallest(verdict: &Verdict) -> String {
        search(verdict, |_| true).0.unwrap()
    }

    const ADDS: [&str; 2] =
        ["leaf/src/lib.rs/tests::adds+ plain/src/main.rs/b+", "leaf/src/lib.rs/tests::adds- plain/src/main.rs/b+"];

    #[test]
    fn nearly_always_the_smallest_one_is_enough() {
        let verdict = wrong("test --workspace --release -j 4 adds", ADDS[0], ADDS[1]);
        let expected = "test -p leaf --lib -- --exact tests::adds";
        assert_eq!(search(&verdict, |_| true), (Some(expected.into()), vec![expected.into()]));
    }

    #[test]
    fn what_it_needs_stays_and_nothing_is_asked_twice() {
        let verdict = wrong("test --workspace --release --jobs 4", ADDS[0], ADDS[1]);
        let (found, tried) = search(&verdict, |it| it.contains("--release"));
        assert_eq!(found.unwrap(), "test -p leaf --lib --release -- --exact tests::adds");
        assert_eq!(
            tried,
            [
                "test -p leaf --lib -- --exact tests::adds",
                "test --workspace --release --jobs 4 -- --exact tests::adds",
                "test -p leaf --release --jobs 4 -- --exact tests::adds",
                "test -p leaf --lib --release --jobs 4 -- --exact tests::adds",
                "test -p leaf --lib --jobs 4 -- --exact tests::adds",
                "test -p leaf --lib --release -- --exact tests::adds",
            ]
        );
    }

    #[test]
    fn what_leaves_something_out_or_nobody_knows_stays() {
        let verdict = wrong("test --no-default-features --offline --new-in-2027 -- --skip slow", ADDS[0], ADDS[1]);
        let expected =
            "test -p leaf --lib --no-default-features --offline --new-in-2027 -- --skip slow --exact tests::adds";
        assert_eq!(smallest(&verdict), expected);
    }

    /// Without a feature, a test may do for real what it only pretended to do.
    #[test]
    fn a_test_keeps_its_features() {
        let verdict = wrong("test --features pretend --all-features", ADDS[0], ADDS[1]);
        let expected = "test -p leaf --lib --features pretend --all-features -- --exact tests::adds";
        assert_eq!(smallest(&verdict), expected);
    }

    #[test]
    fn an_error_does_not_need_to_run_anything() {
        for (command, expected) in [
            ("test --workspace --no-fail-fast adds -- --nocapture", "test -p leaf --lib --no-run"),
            ("test --no-run", "test -p leaf --lib --no-run"),
            ("check --workspace --all-targets --features=fast -F slow", "check -p leaf --lib"),
            ("clippy --package=leaf -- -D warnings", "clippy -p leaf --lib -- -D warnings"),
        ] {
            assert_eq!(smallest(&wrong(command, "a+", "E0502@leaf/src/lib.rs:9")), expected);
            assert_eq!(smallest(&wrong(command, "E0308@leaf/src/lib.rs:9", "a+")), expected);
        }
    }

    #[test]
    fn it_is_looked_for_where_it_happens() {
        for (place, expected) in [
            ("tests/all.rs", "check -p tool --test all"),
            ("leaf/tests/outside.rs", "check -p leaf --test outside"),
            ("leaf/src/inside/deep.rs", "check -p leaf --lib"),
            ("plain/src/main.rs", "check -p plain --bin plain"),
            ("plain/src/module.rs", "check -p plain"),
            ("plain/build.rs", "check -p plain"),
        ] {
            assert_eq!(smallest(&wrong("check --workspace", "a+", &format!("E0502@{place}:9"))), expected);
        }
        let nowhere = wrong("check --release", "a+", "E0463@");
        assert_eq!(smallest(&nowhere), "check", "it can still have too many options");
    }

    #[test]
    fn of_several_tests_the_first_one_that_both_have_run_is_enough() {
        let verdict = wrong("test", "b/two+ b/one+", "a/zero- b/one- b/two-");
        assert_eq!(smallest(&verdict), "test -- --exact one");
    }

    #[test]
    fn if_the_engine_does_not_say_which_program_it_is_stock_rust_does() {
        assert_eq!(smallest(&wrong("test", "tests::adds+", ADDS[1])), "test -p leaf --lib -- --exact tests::adds");
    }

    #[test]
    fn examples_in_the_documentation_have_programs_of_their_own() {
        let said = |engine: &str, words: &str| {
            let mut answer = says(engine, words);
            answer.tests.iter_mut().for_each(|it| it.program = Some("doc-tests leaf".into()));
            answer
        };
        let verdict = wrong("test --workspace", "add+", "add-");
        let Some(Comparison::DifferentBehaviour { tests }) = verdict.comparison() else { panic!("{verdict:?}") };
        let mut difference = tests[0].clone();
        difference.test.program = Some("doc-tests leaf".into());
        difference.test.name = Some("leaf/src/lib.rs - add (line 1)".into());
        let case = Case { verdict: &verdict, what: What::Test(&difference) };
        assert_eq!(case.place(&packages()).unwrap().1.unwrap(), ["--doc"]);
        assert!(!case.is_shown_by(&said("ohm", "add+"), &said("stock", "add-")), "that is another example");
    }

    /// Nobody can choose an example or a whole program by its name, and the others that would run instead are not what
    /// somebody asked for.
    #[test]
    fn what_has_no_name_to_choose_it_by_runs_with_those_that_were_asked_for() {
        let verdict = wrong("test one -- --exact", "a+", "a-");
        let Some(Comparison::DifferentBehaviour { tests }) = verdict.comparison() else { panic!("{verdict:?}") };
        for name in [Some("leaf/src/lib.rs - add (line 1)".to_owned()), None] {
            let test = TestName { name, ..tests[0].test.clone() };
            let case = Case { verdict: &verdict, what: What::Test(&Difference { test, ..tests[0].clone() }) };
            assert_eq!(case.alone().command(), verdict.subject().command);
        }
    }

    #[test]
    fn what_does_not_happen_again_is_not_looked_for_any_more() {
        let (found, tried) = search(&wrong("test --release", ADDS[0], ADDS[1]), |_| false);
        assert_eq!((found, tried.len()), (None, 2));
        let small = wrong("check -p leaf --lib", "a+", "E0502@leaf/src/lib.rs:9");
        assert_eq!(search(&small, |_| true), (None, Vec::new()), "there is nothing to take away");
    }

    #[test]
    fn if_there_is_no_more_time_what_was_found_counts() {
        let verdict = wrong("test --workspace --release", ADDS[0], ADDS[1]);
        let mut answers = [Some(false), Some(true), None].into_iter();
        let search = Case::of(&verdict).unwrap().search(&packages(), &mut |_| answers.next().unwrap());
        assert_eq!(search.found.unwrap().to_string(), "test --workspace --release -- --exact tests::adds");
        assert_eq!((search.tried.len(), search.is_finished), (2, false));
    }

    #[test]
    fn only_the_same_contradiction_counts() {
        let is_shown = |verdict: &Verdict, ohm: &str, stock: &str| {
            Case::of(verdict).unwrap().is_shown_by(&says("ohm", ohm), &says("stock", stock))
        };
        let verdict = wrong("test", ADDS[0], ADDS[1]);
        let [passes, fails] = ["leaf/src/lib.rs/tests::adds+", "leaf/src/lib.rs/tests::adds-"];
        assert!(is_shown(&verdict, passes, fails));
        for (ohm, stock) in [
            (passes, passes),
            (fails, passes),
            ("leaf/tests/outside.rs/tests::adds+", "leaf/tests/outside.rs/tests::adds-"),
            (passes, "E0502@leaf/src/lib.rs:9"),
            (passes, "?killed"),
            ("?no-such-package", fails),
        ] {
            assert!(!is_shown(&verdict, ohm, stock), "{ohm} {stock}");
        }
        let others = (says("forge", passes), says("stock", fails));
        assert!(!Case::of(&verdict).unwrap().is_shown_by(&others.0, &others.1), "another engine");

        let accepts = wrong("test", "a+", "E0502@leaf/src/lib.rs:9");
        assert!(is_shown(&accepts, "", "E0308@leaf/src/lib.rs:2 E0502@leaf/src/lib.rs:9"));
        assert!(!is_shown(&accepts, "", "E0308@leaf/src/lib.rs:2"));
        assert!(!is_shown(&accepts, "E0502@leaf/src/lib.rs:9", ""), "now it is the engine who refuses it");
    }

    #[test]
    fn where_nobody_was_wrong_there_is_nothing_to_look_for() {
        assert!(Case::of(&wrong("test", "a+", "a+")).is_none());
        assert!(Case::of(&Verdict::answered(about("test"), says("ohm", "a+"), at(1))).is_none());
    }
}
