//! What is known about the source as it is now, and making sure of it.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use chispa_engine::{Action, Outcome};
use chispa_verdict::policy::Event;
use chispa_verdict::verdict::{Verdict, Word};

use crate::confirm::{End, confirm_in_front, is_waiting};
use crate::confirmer;
use crate::desk::{Desk, Source, nobody, now};
use crate::diary::Line;
use crate::engines::Engines;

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
    if desk.known(&source)?.iter().any(is_waiting) {
        // Whoever goes on behind, if we do not finish, has to know that somebody wanted it.
        let is_step = patience == Some(Duration::ZERO);
        let event = if is_step { Event::Step } else { Event::Asked };
        desk.diary.add(&Line::new(source.tools(), event)).map_err(text)?;
        let waiting = |known: Vec<Verdict>| Ok(known.into_iter().filter(is_waiting).collect());
        let mut confirm = |stop: &AtomicBool| confirm_in_front(desk, &source, engines, waiting, stop, say);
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
            End::Gone => (Vec::new(), Some("the source has changed since, or the tools have".into())),
            End::Unknown(why) | End::NotInTheCopy(why) => (Vec::new(), Some(why)),
        };
        // What Git ignores may have changed since they asked. Then stock Rust has answered about what there is now.
        let others = settled.into_iter().filter(|it| it.subject().environment != source.tools());
        let worst = worst(others).map_or_else(|| what_matters(desk, &source), Ok)?;
        let verdict = match why {
            // If something fails for sure, what nobody knows matters less.
            Some(why) if is_waiting(&worst) => Verdict::answered(worst.subject().clone(), nobody(why), now()),
            _ => worst,
        };
        return Ok((desk.look()?, verdict));
    }
    let verdict = what_matters(desk, &source)?;
    Ok((source, verdict))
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

/// The worst news, and among equals the newest.
fn worst(known: impl IntoIterator<Item = Verdict>) -> Option<Verdict> {
    known.into_iter().max_by_key(|it| (gravity(it), it.answered_at()))
}

/// The worst news about a source. If it turns out to be wrong, whoever is in this worktree will know.
fn what_matters(desk: &Desk, source: &Source) -> Result<Verdict, String> {
    if let Some(worst) = worst(desk.known(source)?) {
        let told = desk.book.ask(worst.subject(), desk.root()).map_err(|error| error.to_string())?;
        return Ok(told.unwrap_or(worst));
    }
    let subject = desk.subject(source, Action::Test, &[])?;
    Ok(Verdict::answered(subject, nobody("nobody has asked about this source yet".into()), now()))
}
