//! Finds a mistake, makes the way to it as short as it can, and asks whether Cargo makes it too.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::facts::Difference;
use crate::lab::Lab;
use crate::project::Project;
use crate::replay::{Bytes, CannotJudge, Finding, Pace, Referee};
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
    /// Whether Cargo and rustc do the same steps well, if somebody has asked them. If not, the system may only be doing
    /// what they do.
    pub stock_is_right: Option<bool>,
    /// Whether we stopped looking for a shorter way before there was nothing else to try.
    #[serde(default)]
    pub may_be_shorter: bool,
}

/// What somebody hears while a hunt goes on.
#[derive(Debug)]
pub enum News<'a, E> {
    /// A step is over.
    Step(Pace),
    /// Something is wrong. What comes afterwards can take longer than finding it, and somebody may stop us. So this
    /// comes at once, and then again each time that we know more.
    Found(Bytes, &'a Found<E>),
}

/// How much to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effort {
    /// How many steps there are between two comparisons.
    pub every: usize,
    /// The longest that it may look for a shorter way to a mistake.
    pub patience: Duration,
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

/// Performs the steps, compares every few of them and at the end, and shrinks what goes wrong.
pub fn hunt<P: Project>(
    project: &P,
    lab: &Lab,
    rivals: Rivals<'_>,
    steps: &[Step<P::Edit>],
    effort: Effort,
    tell: &mut dyn FnMut(News<'_, P::Edit>),
) -> Result<Verdict<P::Edit>, CannotJudge> {
    let mut referee = Referee::new(project, lab, rivals.stock, rivals.system);
    let is_checked = |after: usize| after.is_multiple_of(effort.every.max(1)) || after == steps.len();
    let first = referee.replay_and_tell(steps, &is_checked, &mut |pace| tell(News::Step(pace)))?;
    let (bytes, judged, doubts) = (referee.bytes(), referee.judged(), referee.doubts().to_vec());
    let kept = lab.count();
    let found = first.map(|first| {
        let mut way = Way::new(referee, &steps[..first.after], first, effort.patience, tell);
        // Whatever goes wrong with us from here on, or whoever stops us, there is a mistake to tell.
        let _ = way.shorten(project).and_then(|()| way.repeat()).and_then(|()| way.ask(rivals.stock));
        way.found
    });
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

/// The way to a mistake, while it gets shorter.
struct Way<'a, 't, P: Project> {
    referee: Referee<'a, P>,
    found: Found<P::Edit>,
    /// The names of what was wrong the first time.
    names: Vec<String>,
    /// When there is no more time for it.
    until: Instant,
    tell: &'t mut dyn FnMut(News<'_, P::Edit>),
}

impl<'a, 't, P: Project> Way<'a, 't, P> {
    fn new(
        referee: Referee<'a, P>,
        steps: &[Step<P::Edit>],
        Finding { after, differences, said }: Finding,
        patience: Duration,
        tell: &'t mut dyn FnMut(News<'_, P::Edit>),
    ) -> Self {
        let names = differences.iter().map(|it| it.what.clone()).collect();
        let (repeated, again, stock_is_right, may_be_shorter) = (0, 0, None, true);
        let steps = steps.to_vec();
        let found = Found { steps, from: after, differences, said, repeated, again, stock_is_right, may_be_shorter };
        let mut way = Self { referee, found, names, until: Instant::now() + patience, tell };
        way.say();
        way
    }

    fn say(&mut self) {
        (self.tell)(News::Found(self.referee.bytes(), &self.found));
    }

    fn is_late(&self) -> bool {
        Instant::now() >= self.until
    }

    fn shorten(&mut self, project: &P) -> Result<(), CannotJudge> {
        let simpler = |step: &Step<P::Edit>| step.simpler(|edit| project.simpler(edit));
        let steps = self.found.steps.clone();
        self.found.steps = shrink(steps, simpler, &mut |steps: &[Step<P::Edit>]| self.goes_wrong(steps))?;
        self.found.may_be_shorter = self.is_late();
        Ok(())
    }

    /// Whether the same goes wrong after these steps too. If so, they are the shortest way for now.
    fn goes_wrong(&mut self, steps: &[Step<P::Edit>]) -> Result<bool, CannotJudge> {
        let any_will_do = steps.iter().any(Step::is_a_fault);
        for _ in 0..tries(steps) {
            if self.is_late() {
                return Ok(false);
            }
            match self.referee.replay(steps, &|after| after == steps.len()) {
                Ok(Some(finding)) if any_will_do || self.is_the_same(&finding) => {
                    self.found.steps = steps.to_vec();
                    (self.found.differences, self.found.said) = (finding.differences, finding.said);
                    self.say();
                    return Ok(true);
                }
                // A version that nobody can build is no way to a mistake.
                Ok(_) | Err(CannotJudge::Unclear(_)) => {}
                Err(broken) => return Err(broken),
            }
        }
        Ok(false)
    }

    /// Another mistake may be on the way to this one, and it is not the one we are looking for.
    fn is_the_same(&self, other: &Finding) -> bool {
        other.differences.iter().any(|it| self.names.contains(&it.what))
    }

    /// Goes that way again, to know whether it is a matter of luck. If it seems so, it gets some more chances.
    fn repeat(&mut self) -> Result<(), CannotJudge> {
        for more in [self.times(), MORE] {
            if self.found.again == 0 && (self.found.repeated == 0 || !self.is_late()) {
                self.found.again = repeat(&mut self.referee, &self.found.steps, more)?.0;
                self.found.repeated += more;
            }
        }
        self.say();
        Ok(())
    }

    /// Has Cargo alone go the same way.
    fn ask(&mut self, stock: &'a System) -> Result<(), CannotJudge> {
        let (bytes, times) = (self.referee.bytes(), self.times());
        self.referee.turn_to(stock);
        let wrong = repeat(&mut self.referee, &self.found.steps, times)?.0;
        self.found.stock_is_right = Some(wrong == 0);
        (self.tell)(News::Found(bytes, &self.found));
        Ok(())
    }

    /// How many times to go that way. Once, if there is no more time and it can still be long.
    fn times(&self) -> usize {
        if self.is_late() { 1 } else { tries(&self.found.steps) }
    }
}

/// How many more times to repeat what did not go wrong again.
const MORE: usize = 5;

/// Something that depends on the moment does not go wrong every time.
pub fn tries<E>(steps: &[Step<E>]) -> usize {
    if steps.iter().any(Step::depends_on_timing) { 3 } else { 1 }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::step::PATIENCE_MS;
    use crate::toy::{self, LATE, NEVER_AGAIN, TRUSTING, Toy};

    fn verdict(system: &System, stock: &System, steps: &[Step<u32>], every: usize) -> Verdict<u32> {
        told(system, stock, steps, Effort { every, patience: Duration::from_secs(600) }, &mut |_| {})
    }

    fn told(
        system: &System,
        stock: &System,
        steps: &[Step<u32>],
        effort: Effort,
        tell: &mut dyn FnMut(News<'_, u32>),
    ) -> Verdict<u32> {
        let root = tempfile::tempdir().unwrap();
        let lab = Lab::new(root.path(), Duration::from_secs(60)).unwrap();
        hunt(&Toy, &lab, Rivals { stock, system }, steps, effort, tell).unwrap()
    }

    fn hunted(system: &System, stock: &System, steps: &[Step<u32>], every: usize) -> Option<Found<u32>> {
        verdict(system, stock, steps, every).found
    }

    /// The kinds of the steps that are left of some of everything, but for what depends on the clock.
    fn found(system: &System) -> Option<Vec<&'static str>> {
        let during = |edit, then| Step::DuringBuild { edit, then, after_ms: PATIENCE_MS, disguised: false };
        let mut steps = vec![Step::Edit(1), Step::Disguised(2), Step::Switch, during(3, 4), Step::Clean];
        steps.extend([Step::Together(5), Step::Move, Step::Edit(1), Step::Damage(0), during(6, 7), Step::Switch]);
        let found = hunted(system, &toy::stock(), &steps, 1)?;
        assert!(found.from > 0 && found.stock_is_right == Some(true) && found.again > 0, "{found:?}");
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
        assert_eq!((found.steps, found.stock_is_right), (vec![Step::Edit(2)], Some(false)));
    }

    /// Every step takes it a while, and it is wrong after the last one.
    fn long_way() -> (System, Vec<Step<u32>>) {
        let steps = (1..=9).map(|number| if number % 3 == 0 { Step::Clean } else { Step::Edit(number) });
        (
            toy::system("toy", "sleep 0.05; [ $(cat number) = 0009 ] || compile > target/app; say"),
            steps.chain([Step::Edit(9)]).collect(),
        )
    }

    #[test]
    fn somebody_hears_of_each_step_and_of_a_mistake_at_once_and_then_of_each_shorter_way() {
        let (system, steps) = long_way();
        let (mut paces, mut found) = (vec![], vec![]);
        let effort = Effort { every: 1, patience: Duration::from_secs(600) };
        let verdict = told(&system, &toy::stock(), &steps, effort, &mut |news| match news {
            News::Step(pace) => paces.push(pace),
            News::Found(_, it) => found.push(it.clone()),
        });
        assert_eq!(paces.iter().map(|it| it.after).collect::<Vec<_>>(), (0..=10).collect::<Vec<_>>());
        assert!(paces.iter().all(|it| it.system > Duration::from_millis(50) && !it.judge.is_zero()), "{paces:?}");
        let first = &found[0];
        assert_eq!((&first.steps, first.from, first.repeated, first.stock_is_right), (&steps, 10, 0, None));
        assert!(first.may_be_shorter && first.differences[0].what == "test number", "{first:?}");
        // One step is enough, and the last thing that it heard is what comes out.
        assert_eq!(found[1].steps, [Step::Edit(9)]);
        assert_eq!(found.last(), verdict.found.as_ref());
        assert!(!found[found.len() - 1].may_be_shorter);
    }

    #[test]
    fn when_there_is_no_more_time_it_says_what_it_knows() {
        let (system, steps) = long_way();
        let effort = Effort { every: 1, patience: Duration::ZERO };
        let found = told(&system, &toy::stock(), &steps, effort, &mut |_| {}).found.unwrap();
        assert_eq!((found.steps, found.repeated, found.again), (steps, 1, 1));
        assert_eq!((found.stock_is_right, found.may_be_shorter), (Some(true), true));
    }

    #[test]
    fn what_depends_on_chance_gets_more_chances() {
        // One of every three times that it gets the number two, which it builds twice. The first one is the hunt
        // itself.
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
