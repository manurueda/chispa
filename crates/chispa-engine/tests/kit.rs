//! The rules, tried on the stock engine and on one that lies.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use chispa_engine::kit::{Project, RULES};
use chispa_engine::{Answer, Cargo, Description, Engine, Outcome, Question};

#[test]
fn the_stock_engine_keeps_every_rule() {
    let broken: Vec<_> =
        RULES.iter().filter_map(|rule| Some((rule.name, rule.check(&Cargo::stock()).err()?))).collect();
    assert_eq!(broken, []);
}

/// The stock engine, with one bad habit.
struct Liar {
    lie: Lie,
    first: Mutex<Option<Answer>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Lie {
    ChangesItsVersion,
    SaysThatEverythingPasses,
    ForgetsWhichProgram,
    ForgetsThePlace,
    RepeatsItsFirstAnswer,
    CallsFailureNotKnowing,
    WritesNextToTheSource,
    BuildsWhereTheProjectDoes,
    ReusesWhateverIsAsked,
    DoesNotStop,
}

impl Engine for Liar {
    fn describe(&self, dir: &Path) -> Result<Description, String> {
        let mut who = Cargo::stock().describe(dir)?;
        if self.lie == Lie::ChangesItsVersion {
            who.version = "another".into();
        }
        Ok(who)
    }

    fn answer(&self, question: &Question, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Answer {
        let never = AtomicBool::new(false);
        let mut answer = Cargo::stock().answer(question, if self.lie == Lie::DoesNotStop { &never } else { stop }, say);
        match self.lie {
            Lie::SaysThatEverythingPasses => answer.outcome = Outcome::Passed,
            Lie::ForgetsWhichProgram => answer.tests.iter_mut().for_each(|it| it.program = None),
            Lie::ForgetsThePlace => answer.errors.iter_mut().for_each(|it| it.at = None),
            Lie::RepeatsItsFirstAnswer => return self.first.lock().unwrap().get_or_insert(answer).clone(),
            Lie::CallsFailureNotKnowing if matches!(answer.outcome, Outcome::Unanswered(_)) => {
                answer.outcome = Outcome::Failed;
            }
            Lie::ReusesWhateverIsAsked => answer.tests.iter_mut().for_each(|it| it.cached = true),
            Lie::WritesNextToTheSource => std::fs::write(question.root.join("leaf/notes.txt"), "hello").unwrap(),
            Lie::BuildsWhereTheProjectDoes => std::fs::create_dir_all(question.root.join("target/debug")).unwrap(),
            _ => {}
        }
        answer
    }
}

/// Each lie is caught, and by the rule that is about it.
#[test]
fn every_lie_is_caught() {
    for (lie, rule) in [
        (Lie::ChangesItsVersion, "says who it is"),
        (Lie::SaysThatEverythingPasses, "refuses wrong types"),
        (Lie::SaysThatEverythingPasses, "checks borrows if it says so"),
        (Lie::SaysThatEverythingPasses, "names the test that fails"),
        (Lie::ForgetsWhichProgram, "answers about a plain project"),
        (Lie::ForgetsThePlace, "refuses wrong types"),
        (Lie::RepeatsItsFirstAnswer, "answers about the source as it is now"),
        (Lie::ReusesWhateverIsAsked, "runs everything again if asked"),
        (Lie::CallsFailureNotKnowing, "does not pass what it could not do"),
        (Lie::WritesNextToTheSource, "leaves the source alone"),
        (Lie::BuildsWhereTheProjectDoes, "builds where it is told"),
    ] {
        let rule = RULES.iter().find(|it| it.name == rule).unwrap();
        let caught = rule.check(&Liar { lie, first: Mutex::new(None) });
        assert!(caught.is_err(), "{lie:?} went unnoticed by “{}”", rule.name);
    }
}

#[test]
#[ignore = "waits 20 seconds on purpose"]
fn one_that_does_not_stop_is_caught() {
    let rule = RULES.iter().find(|it| it.name.starts_with("stops when asked")).unwrap();
    let caught = rule.check(&Liar { lie: Lie::DoesNotStop, first: Mutex::new(None) });
    assert!(caught.unwrap_err().contains("still going"));
}

#[test]
fn a_rule_leaves_nothing_behind() {
    let root = {
        let project = Project::new().unwrap();
        project.root().to_owned()
    };
    assert!(!root.exists());
}
