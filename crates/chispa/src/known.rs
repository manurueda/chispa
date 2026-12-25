//! What is known about the source as it is now, and making sure of it.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use chispa_engine::{Action, Outcome};
use chispa_verdict::policy::Event;
use chispa_verdict::verdict::{Subject, Verdict, Word};

use crate::confirm::{End, GONE, confirm_in_front, is_waiting};
use crate::confirmer;
use crate::desk::{Desk, Source, nobody, now};
use crate::diary::Line;
use crate::engines::Engines;
use crate::show::ago;

/// What is known about the source as it is now. If several things were asked about it, the one that matters most.
pub fn status(desk: &Desk) -> Result<(Source, Verdict), String> {
    let source = desk.look_back()?;
    let verdict = what_matters(desk, &source)?;
    Ok((source, verdict))
}

/// Confirms what was asked about the source as it is now, for as long as `patience` says. The source that comes with
/// the answer is the one that is there at the end, and the answer may be about an older one.
///
/// Whoever has no patience at all has finished a step and goes on with the next one: it is confirmed now, and behind.
pub fn wait(
    desk: &Desk,
    engines: &Engines,
    patience: Option<Duration>,
    stop: &AtomicBool,
    say: &mut dyn FnMut(&str),
) -> Result<(Source, Verdict), String> {
    let text = |error: std::io::Error| error.to_string();
    let source = desk.look_back()?;
    let waiting = |known: Vec<Verdict>| -> Vec<_> {
        known.into_iter().map(|it| by_now(&source, it)).filter(is_waiting).collect()
    };
    if waiting(desk.known(&source)?).is_empty() {
        let verdict = what_matters(desk, &source)?;
        return Ok((source, verdict));
    }
    // Whoever goes on behind, if we do not finish, has to know that somebody wanted it.
    let is_step = patience == Some(Duration::ZERO);
    let event = if is_step { Event::Step } else { Event::Asked };
    desk.diary.add(&Line::new(source.tools(), event)).map_err(text)?;
    let what = |known| Ok(waiting(known));
    let mut confirm = |stop: &AtomicBool| confirm_in_front(desk, &source, engines, what, stop, say);
    let end = match patience {
        // If somebody is confirming it already, they would stop for whoever comes in front.
        _ if is_step => Ok(End::Stopped),
        None => confirm(stop),
        Some(patience) => chispa_process::within(patience, stop, confirm),
    };
    let (settled, why) = match end? {
        End::Settled(settled) => (settled, None),
        End::Stopped => {
            confirmer::send_for(desk, &desk.dir(), &source.tools()).map_err(text)?;
            (Vec::new(), None)
        }
        End::Gone => (Vec::new(), Some(GONE.into())),
        End::Unknown(why) | End::NotInTheCopy(why) => (Vec::new(), Some(why)),
    };
    let verdict = what_is_left(desk, &source, settled, why)?;
    Ok((desk.look()?, verdict))
}

/// What matters now that some of it is settled. If there is a reason why the rest is not, it says so.
fn what_is_left(desk: &Desk, source: &Source, settled: Vec<Verdict>, why: Option<String>) -> Result<Verdict, String> {
    // What Git ignores may have changed since they asked. Then stock Rust has answered about what there is now. And if
    // nobody can tell whether it has, nothing counts but this.
    let is_same = |it: &Subject| (it.environment, it.left) == (source.tools(), source.left());
    let is_news = |it: &Verdict| !source.is_whole() || !is_same(it.subject());
    let news = settled.into_iter().filter(is_news);
    let worst = worst(news).map_or_else(|| what_matters(desk, source), Ok)?;
    Ok(match why {
        // If something fails for sure, what nobody knows matters less.
        Some(why) if is_waiting(&worst) => Verdict::answered(worst.subject().clone(), nobody(why), now()),
        _ => worst,
    })
}

/// How bad the news is. Whatever keeps the source from being committed goes before what does not.
fn gravity(verdict: &Verdict) -> u8 {
    let passes = verdict.last().outcome == Outcome::Passed;
    match verdict.word() {
        Word::Contradicted if !passes => 7,
        Word::ConfirmedFail => 6,
        Word::ProvisionalFail => 5,
        // Cargo did not understand the command, so it says nothing about the source.
        Word::Unanswered if !is_waiting(verdict) => 0,
        Word::Unanswered => 4,
        Word::ProvisionalPass => 3,
        Word::Contradicted => 2,
        Word::ConfirmedPass => 1,
        Word::Superseded => 0,
    }
}

/// The worst news. Among equals the one that is enough for a commit, if there is one, and then the newest.
fn worst(known: impl IntoIterator<Item = Verdict>) -> Option<Verdict> {
    let is_enough = |it: &Verdict| it.allows_commit(&it.subject().snapshot);
    known.into_iter().max_by_key(|it| (gravity(it), is_enough(it), it.answered_at()))
}

/// The worst news about a source. If it turns out to be wrong, whoever is in this worktree will know.
fn what_matters(desk: &Desk, source: &Source) -> Result<Verdict, String> {
    let known = desk.known(source)?.into_iter().map(|it| by_now(source, it));
    if let Some(worst) = worst(known) {
        let told = desk.book.ask(worst.subject(), desk.root()).map_err(|error| error.to_string())?;
        return Ok(told.map_or(worst, |it| by_now(source, it)));
    }
    let subject = desk.subject(source, Action::Test, &[])?;
    Ok(Verdict::answered(subject, nobody(desk.why_unknown(source)), now()))
}

/// What a verdict says about its source as it is now. If nobody can look at all that is around the files, the name
/// stays the same when that changes. Then only stock Rust can tell whether what it said is still so.
fn by_now(source: &Source, verdict: Verdict) -> Verdict {
    if source.is_whole() || verdict.stock().is_none() {
        return verdict;
    }
    let answered = ago(now().since(verdict.settled_at().unwrap_or(verdict.answered_at())));
    let why = format!(
        "stock Rust answered {answered}, and nobody can tell whether what Git ignores is as it was then: there are too \
         many files, or a link leads to another repository"
    );
    Verdict::answered(verdict.subject().clone(), nobody(why), verdict.answered_at()).asked_like(&verdict)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use chispa_engine::{Answer, Description};
    use chispa_verdict::verdict::Stock;

    use super::*;
    use crate::desk;
    use crate::engines::STOCK;

    #[test]
    fn what_nobody_knows_is_worse_than_a_pass_and_better_than_a_failure() {
        let (desk, _project, _home) = desk::of_a_new_project();
        let source = desk.look().unwrap();
        let about = |test: &str| desk.subject(&source, Action::Test, &[OsString::from(test)]).unwrap();
        let by_stock = |test: &str, outcome| {
            let (engine, version) = (STOCK.into(), "1".into());
            let who = Description { engine, version, checks_borrows: true, runs_tests: true, targets: Vec::new() };
            let answer = Answer { engine: Some(who), outcome, ..nobody(String::new()) };
            Verdict::by_stock(Stock::new(about(test), answer, "1").unwrap(), now())
        };
        let nobody_knows = |exit_code| {
            let answer = Answer { exit_code, ..nobody("it cannot tell".into()) };
            Verdict::answered(about("two"), answer, now())
        };
        let (passes, fails) = (by_stock("one", Outcome::Passed), by_stock("three", Outcome::Failed));
        let word = |known: [&Verdict; 2]| worst(known.map(Clone::clone)).unwrap().word();
        assert_eq!(word([&passes, &nobody_knows(None)]), Word::Unanswered);
        assert_eq!(word([&nobody_knows(None), &fails]), Word::ConfirmedFail);
        assert_eq!(word([&passes, &nobody_knows(Some(101))]), Word::ConfirmedPass, "Cargo refuses that command");
        let (enough, newer) = (by_stock("--workspace", Outcome::Passed), by_stock("one", Outcome::Passed));
        assert_eq!(worst([enough.clone(), newer]), Some(enough), "with that they can commit, and with the other not");

        let left = || what_is_left(&desk, &source, Vec::new(), Some("it hangs".into())).unwrap();
        desk.book.record(&nobody_knows(None), desk.root()).unwrap();
        assert_eq!(left().last().outcome, Outcome::Unanswered("it hangs".into()));
        desk.book.record(&fails, desk.root()).unwrap();
        assert_eq!(left().word(), Word::ConfirmedFail, "that one is sure");
    }
}
