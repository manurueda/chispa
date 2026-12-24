//! Builds as the last time, without Cargo.
//!
//! What Cargo would do is in a [`Plan`]. Here we see whether it is still right, and [make](super::make) what somebody
//! has edited. If it is not right, or if we cannot be sure, there is a [`Reason`], and [Cargo builds](super::by_cargo).
//! Then there is a [`Lesson`] for the next time.

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use super::apart::Apart;
use super::asked;
use super::build::{Build, Ready};
use super::by_cargo::Did;
use super::files::Files;
use super::launch::{Launch, Variables};
use super::lock::Lock;
use super::make::Work;
use super::part::Part;
use super::plan::{self, Plan, Written};
use super::reason::Reason;
use super::recipe::Recipe;
use super::tell::Teller;
use super::unit::Moment;
use crate::Question;
use crate::cargo::Heard;

/// Gives what Cargo would give. If only Cargo can, it says why. Most of the times that is before anything has started,
/// and if not, people read twice what has been said until then. What has been made is not lost if whoever is in the
/// place of rustc remembers it.
pub(super) fn build(
    question: &Question,
    files: &Files,
    stop: &AtomicBool,
    hear: &mut dyn FnMut(Heard),
) -> Result<Build, Reason> {
    let begin = Instant::now();
    let (plan, apart) = (Plan::read(&asked::file(question)?)?, Apart::new(question)?);
    plan.check(files, &apart)?;
    // Until here nobody has looked at what was built. From here on nobody else can change it.
    let _lock = Lock::take(&plan.places).ok_or(Reason::Busy)?;
    let before = plan.before()?;
    let starts = plan.starts(&asked::variables_of_tests(question)).ok_or(Reason::New)?;
    let now = Moment { world: asked::world(question, &plan::settings(files))?, apart: &apart, files };
    let ours = asked::variables(question);
    let work = Work::new(&plan.parts, before, &now, |part| launch(part, &plan.parts, &now.world, &ours));
    // Cargo is going to run, so this is the moment.
    let work = work.inspect_err(|_| _ = question.rustc_wrapper.as_ref().map(|_| make_known(&plan.parts)))?;
    let mut teller = Teller::new(&plan.words, question, begin, work.kept(), hear);
    let done = work.run(asked::jobs(question), stop, &mut |it| teller.news(it))?;
    if !done.is_whole {
        return Ok(Build::Over(teller.over(done.cpu_seconds)));
    }
    if done.units.aside() != plan.aside {
        return Err(Reason::Aside);
    }
    Ok(Build::Ready(Ready { starts, warnings: teller.finished(), cpu_seconds: done.cpu_seconds }))
}

/// How to make one of these parts, or why only Cargo can.
fn launch(part: &Part, all: &[Part], world: &str, ours: &Variables) -> Result<Launch, Reason> {
    if part.is_script() {
        return Err(Reason::Script(part.name()));
    }
    // If nobody knows what one of them is made with, it can be with this one.
    let unknown = all.iter().find(|it| it.below.is_none());
    let recipe = if unknown.is_none() { Recipe::read(&part.home) } else { None };
    recipe.and_then(|it| it.launch(world, ours)).ok_or_else(|| Reason::Edited(unknown.unwrap_or(part).name()))
}

/// Has Cargo make again what was there before anybody could hear how it is made: somebody has built here without us, or
/// with another version of us. If not, it would stay like that for as long as nobody edits it, and whatever people edit
/// would need Cargo. With the cache it costs little.
fn make_known(parts: &[Part]) {
    let unknown = parts.iter().filter(|it| Recipe::read(&it.home).is_none());
    unknown.filter(|it| Recipe::expect(&it.home).is_ok()).for_each(|it| _ = it.clear());
}

/// What there is to remember of a build by Cargo, so that the next one can do without it.
pub(super) struct Lesson<'a> {
    question: &'a Question,
    did: Did,
    /// How to start the tests, if everything has been built.
    starts: Option<Vec<Written>>,
}

impl<'a> Lesson<'a> {
    pub fn new(question: &'a Question, did: Did, built: &Build) -> Self {
        let ours = asked::variables_of_tests(question);
        let starts = match built {
            Build::Ready(ready) => ready.starts.iter().map(|it| Written::new(it, &ours)).collect(),
            Build::Over(_) => None,
        };
        Self { question, did, starts }
    }

    /// Writes it down, given the worktree as it was before Cargo began. If something of it cannot be written, Cargo
    /// builds the next time too.
    pub fn learn(self, files: &Files) {
        let Ok(apart) = Apart::new(self.question) else { return };
        let then = plan::settled(files).and_then(|it| asked::world(self.question, &it));
        let then = then.map(|world| Moment { world, apart: &apart, files });
        if let Ok(then) = &then {
            let ours = asked::variables(self.question);
            self.did.compiles.iter().for_each(|it| Recipe::write(it, &then.world, &ours));
        }
        if let (Some(starts), Ok(file)) = (self.starts, asked::file(self.question)) {
            _ = Plan::write(&file, &then.and_then(|then| Plan::learn(&self.did, starts, &then)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::part::testing::{Place, above};
    use super::*;

    /// If it were made again, the tests of the other one could go on with what was there before.
    #[test]
    fn nothing_is_made_again_while_nobody_knows_who_uses_it() {
        let (place, ours) = (Place::new(), Variables::new());
        let args = ["--out-dir".into(), place.path("debug/build/leaf/1/out").into()].into();
        let cargo = Launch { program: "rustc".into(), args, dir: "/".into(), variables: Variables::new() };
        let edited = above(&[], place.library("debug/build/leaf/1"));
        Recipe::write(&cargo, "today", &ours);
        let mut all = [edited, above(&[], place.library("debug/build/leaf/2"))];
        assert_eq!(launch(&all[0], &all, "today", &ours).unwrap(), cargo);
        all[1].below = None;
        assert!(matches!(launch(&all[0], &all, "today", &ours), Err(Reason::Edited(_))));
    }
}
