//! Finds a mistake, makes the way to it as short as it can, and asks whether Cargo makes it too.

use serde::{Deserialize, Serialize};

use crate::facts::Difference;
use crate::lab::Lab;
use crate::project::Project;
use crate::replay::{Bytes, CannotJudge, Finding, Referee};
use crate::shrink::shrink;
use crate::step::Step;
use crate::system::System;

/// Something that a clean build does not agree with, and the shortest way to it that we know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found<E> {
    /// The steps after the first build.
    pub steps: Vec<Step<E>>,
    /// How many there were when it went wrong for the first time.
    pub from: usize,
    /// What differs.
    pub differences: Vec<Difference>,
    /// The last lines of the build, or of the tests if those went wrong.
    pub said: Vec<String>,
    /// How many times we repeated the steps at the end, and how many of them went wrong again.
    pub repeated: usize,
    /// See `repeated`.
    pub again: usize,
    /// Whether Cargo and rustc do the same steps well. If not, the system may only be doing what they do.
    pub stock_is_right: bool,
}

/// How a hunt went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict<E> {
    /// Who said which bytes are right.
    pub bytes: Bytes,
    /// How many comparisons it made with all the steps.
    pub judged: usize,
    /// Why it could not make the others.
    pub doubts: Vec<String>,
    /// How many files the system had in its store at the end. A cache that keeps nothing is never wrong.
    pub kept: u64,
    /// The mistake, if there is one.
    pub found: Option<Found<E>>,
}

/// The two that take part.
#[derive(Debug, Clone, Copy)]
pub struct Rivals<'a> {
    /// The stock tools, which are right when they start from nothing.
    pub stock: &'a System,
    /// The one under test.
    pub system: &'a System,
}

/// Performs the steps, compares every few of them and at the end, and shrinks what goes wrong. That can take much longer
/// than finding it, so somebody hears of it as soon as it goes wrong.
pub fn hunt<P: Project>(
    project: &P,
    lab: &Lab,
    rivals: Rivals<'_>,
    steps: &[Step<P::Edit>],
    every: usize,
    tell: &mut dyn FnMut(&Finding),
) -> Result<Verdict<P::Edit>, CannotJudge> {
    let mut referee = Referee::new(project, lab, rivals.stock, rivals.system);
    let first = referee.replay(steps, &|after| after % every.max(1) == 0 || after == steps.len())?;
    let (bytes, judged, doubts) = (referee.bytes(), referee.judged(), referee.doubts().to_vec());
    let kept = lab.count();
    first.iter().for_each(tell);
    let found = first.map(|first| reduce(project, rivals.stock, referee, steps, &first)).transpose()?;
    Ok(Verdict { bytes, judged, doubts, kept, found })
}

/// Repeats some steps, and says how many times they go wrong and how.
pub fn repeat<P: Project>(
    referee: &mut Referee<'_, P>,
    steps: &[Step<P::Edit>],
    times: usize,
) -> Result<(usize, Option<Finding>), CannotJudge> {
    let (mut again, mut last) = (0, None);
    for _ in 0..times {
        if let Some(finding) = referee.replay(steps, &|after| after == steps.len())? {
            (again, last) = (again + 1, Some(finding));
        }
    }
    Ok((again, last))
}

fn reduce<'a, P: Project>(
    project: &P,
    stock: &'a System,
    mut referee: Referee<'a, P>,
    steps: &[Step<P::Edit>],
    first: &Finding,
) -> Result<Found<P::Edit>, CannotJudge> {
    // Another mistake may be on the way to this one, and it is not the one we are looking for.
    let is_same =
        |other: &Finding| other.differences.iter().any(|it| first.differences.iter().any(|at| at.what == it.what));
    let mut last = first.clone();
    let mut fails = |steps: &[Step<P::Edit>]| {
        let any_will_do = steps.iter().any(Step::is_a_fault);
        for _ in 0..tries(steps) {
            match referee.replay(steps, &|after| after == steps.len()) {
                Ok(Some(finding)) if any_will_do || is_same(&finding) => {
                    last = finding;
                    return Ok(true);
                }
                // A version that nobody can build is no way to a mistake.
                Ok(_) | Err(CannotJudge::Unclear(_)) => {}
                Err(broken) => return Err(broken),
            }
        }
        Ok(false)
    };
    let simpler = |step: &Step<P::Edit>| step.simpler(|edit| project.simpler(edit));
    let short = shrink(steps[..first.after].to_vec(), simpler, &mut fails)?;

    let mut repeated = tries(&short);
    let (mut again, _) = repeat(&mut referee, &short, repeated)?;
    if again == 0 {
        // Then it is a matter of luck, and it gets some more.
        (again, _) = repeat(&mut referee, &short, MORE)?;
        repeated += MORE;
    }
    let stock_is_right = repeat(&mut referee.on(stock), &short, tries(&short))?.0 == 0;
    let (Finding { differences, said, .. }, from) = (last, first.after);
    Ok(Found { steps: short, from, differences, said, repeated, again, stock_is_right })
}

/// How many more times to repeat what did not go wrong again.
const MORE: usize = 5;

/// Something that depends on the moment does not go wrong every time.
fn tries<E>(steps: &[Step<E>]) -> usize {
    if steps.iter().any(Step::depends_on_timing) { 3 } else { 1 }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::step::PATIENCE_MS;
    use crate::toy::{self, LATE, NEVER_AGAIN, TRUSTING, Toy};

    fn verdict(system: &System, stock: &System, steps: &[Step<u32>], every: usize) -> Verdict<u32> {
        let root = tempfile::tempdir().unwrap();
        let lab = Lab::new(root.path(), None, Duration::from_secs(60)).unwrap();
        hunt(&Toy, &lab, Rivals { stock, system }, steps, every, &mut |_| {}).unwrap()
    }

    fn hunted(system: &System, stock: &System, steps: &[Step<u32>], every: usize) -> Option<Found<u32>> {
        verdict(system, stock, steps, every).found
    }

    /// The kinds of the steps that are left of some of everything, but for what depends on the clock.
    fn found(system: &System) -> Option<Vec<&'static str>> {
        let during = |edit, then| Step::DuringBuild { edit, then, after_ms: PATIENCE_MS };
        let mut steps = vec![Step::Edit(1), Step::Disguised(2), Step::Switch, during(3, 4), Step::Clean];
        steps.extend([Step::Together(5), Step::Move, Step::Edit(1), Step::Damage(0), during(6, 7), Step::Switch]);
        let found = hunted(system, &toy::stock(), &steps, 1)?;
        assert!(found.from > 0 && found.stock_is_right && found.again > 0, "{found:?}");
        Some(found.steps.iter().map(Step::kind).collect())
    }

    #[test]
    fn it_accuses_nobody_who_is_right() {
        assert_eq!(found(&toy::cache("")), None);
    }

    #[test]
    fn it_leaves_only_the_step_that_does_it() {
        assert_eq!(found(&toy::cache(TRUSTING)).unwrap(), ["damage"]);
        assert_eq!(found(&toy::cache(LATE)).unwrap(), ["during-build"]);
    }

    #[test]
    fn it_says_how_much_was_kept() {
        let steps = [Step::Edit(1), Step::Clean];
        // Two numbers, each with its sum.
        assert_eq!(verdict(&toy::cache(""), &toy::stock(), &steps, 1).kept, 4);
        assert_eq!(verdict(&toy::stock(), &toy::stock(), &steps, 1).kept, 0);
    }

    #[test]
    fn what_the_tests_leave_behind_is_there_when_it_repeats_too() {
        // It never compiles again once it has been tested.
        let mut system = toy::system("toy", r#"[ -e "$STORE/tested" ] || compile > target/app; say"#);
        system.test = ["sh", "-c", r#": > "$STORE/tested"; cat target/app"#].map(Into::into).to_vec();
        let found = hunted(&system, &toy::stock(), &[Step::Edit(2), Step::Edit(1)], 1).unwrap();
        assert_eq!((found.steps, found.again), (vec![Step::Edit(2)], 1));
    }

    #[test]
    fn some_mistakes_need_two() {
        // One result for each half of the numbers, but for the first one.
        let halves =
            r#"key() { read -r number < number; [ $number = 0000 ] || number=$(( 1$number % 2 )); echo "$number"; }"#;
        let steps = [Step::Edit(1), Step::Clean, Step::Edit(2), Step::Edit(3), Step::Clean, Step::Edit(5)];
        let found = hunted(&toy::cache(halves), &toy::stock(), &steps, 4).unwrap();
        assert_eq!((found.steps, found.from), (vec![Step::Edit(1), Step::Edit(3)], 4));
        assert_eq!(found.differences[0].clean.as_deref(), Some("0003"));
        assert_eq!(found.differences[0].system.as_deref(), Some("0001"));
    }

    #[test]
    fn if_cargo_does_it_too_it_says_so() {
        let toy = toy::system("toy", NEVER_AGAIN);
        let found = hunted(&toy, &toy, &[Step::Edit(1), Step::Clean, Step::Edit(2)], 4).unwrap();
        assert_eq!((found.steps, found.stock_is_right), (vec![Step::Edit(2)], false));
    }

    #[test]
    fn what_depends_on_chance_gets_more_chances() {
        // One of every three times that it gets the number two, which it builds twice. The first one is the hunt itself.
        let memory = tempfile::tempdir().unwrap();
        let third = r#"
            read -r number < number; compile > target/app; say
            [ $number = 0002 ] || exit 0
            echo x >> TIMES; [ $(( $(wc -l < TIMES) % 6 )) != 1 ] || echo test oops ... 1 >> target/app
        "#;
        let third = third.replace("TIMES", &memory.path().join("times").to_string_lossy());
        let found = hunted(&toy::system("third", &third), &toy::stock(), &[Step::Edit(2)], 1).unwrap();
        assert_eq!((found.again, found.repeated), (2, 6));
    }

    #[test]
    fn what_happens_only_once_is_not_lost() {
        let memory = tempfile::tempdir().unwrap();
        let once = format!(
            "compile > target/app; [ $number = 0002 ] && mkdir {}/once && echo test oops ... 1 >> target/app; say",
            memory.path().display()
        );
        let once = once.replace("compile >", "read -r number < number; compile >");
        let steps = [Step::Edit(1), Step::Edit(2)];
        let found = hunted(&toy::system("once", &once), &toy::stock(), &steps, 4).unwrap();
        assert_eq!((found.steps.as_slice(), found.repeated, found.again), (&steps[..], 6, 0));
        assert_eq!(found.differences[0].what, "test oops");
    }
}
