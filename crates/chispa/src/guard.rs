//! Decides whether what is about to be committed may be, and remembers what was committed without that.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use chispa_engine::{Action, Outcome};
use chispa_verdict::journal;
use chispa_verdict::time::Time;
use chispa_verdict::verdict::Verdict;
use serde::{Deserialize, Serialize};

use crate::confirm::{End, confirm_in_front, is_waiting};
use crate::desk::{Desk, Source, nobody, now};
use crate::engines::Engines;
use crate::show::some_of;

/// How long a commit that nobody had confirmed is remembered.
const MEMORY: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// What the guard says.
#[derive(Debug)]
pub enum Ruling {
    /// Stock Rust ran the tests of exactly this, and they pass.
    Go,
    /// It may not be committed, because of these verdicts or for this reason.
    Stay(Vec<Verdict>, String),
}

/// Looks at what a commit would contain. If nobody has confirmed it yet, that happens now.
pub fn guard(
    desk: &Desk,
    engines: &Engines,
    stop: &AtomicBool,
    say: &mut dyn FnMut(&str),
) -> Result<(Source, Ruling), String> {
    let source = desk.look_at_commit()?;
    let is_enough = |it: &Verdict| it.allows_commit(&source.name());
    // Whatever somebody was told about exactly this, and every test at least once. After a failure nothing matters.
    let missing = |known: Vec<Verdict>| {
        if known.iter().any(fails) {
            return Ok(Vec::new());
        }
        let will_do = |it: &Verdict| is_enough(it) || is_waiting(it) && it.subject().command.runs_every_test();
        let everything = (!known.iter().any(will_do))
            .then(|| desk.subject(&source, Action::Test, &["--workspace".into()]))
            .transpose()?
            .map(|it| Verdict::answered(it, nobody("nobody has asked".into()), now()));
        Ok(known.into_iter().filter(is_waiting).chain(everything).collect::<Vec<_>>())
    };
    let (mut settled, mut trouble) = (Vec::new(), None);
    if !missing(desk.known(&source)?)?.is_empty() {
        say("Asking stock Rust about what you are about to commit. `git commit --no-verify` skips this.");
        trouble = match confirm_in_front(desk, &source, engines, missing, stop, say)? {
            End::Settled(these) => {
                settled = these;
                None
            }
            End::Stopped => Some("it was stopped".into()),
            End::Gone => Some("the files change while they are copied".into()),
            End::Unknown(why) | End::NotInTheCopy(why) => Some(why),
        };
    }
    // What Git ignores may have changed meanwhile, and then they have another name.
    let known: Vec<_> = desk.known(&source)?.into_iter().chain(settled).collect();
    let wrong: Vec<_> = known.iter().filter(|it| fails(it)).cloned().collect();
    if wrong.is_empty() {
        return Ok(match trouble {
            None if known.iter().any(is_enough) => (source, Ruling::Go),
            why => (source, Ruling::Stay(wrong, why.unwrap_or_else(|| "stock Rust has not run every test".into()))),
        });
    }
    let different = desk.look()?.snapshot.difference(&source.snapshot);
    let why = if different.is_empty() {
        "stock Rust says that this does not work".into()
    } else {
        let files = some_of(&different);
        format!("stock Rust says that what you have added does not work. Your files are different: {files}")
    };
    Ok((source, Ruling::Stay(wrong, why)))
}

/// A commit that nobody had confirmed when it was made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unconfirmed {
    /// When we saw it.
    pub at: Time,
    /// Its name in Git.
    pub commit: String,
}

/// Looks at the commit that somebody has just made. If they did not let the guard say that it may be, and it may not,
/// writes that down and says which one it is.
pub fn look_back(desk: &Desk) -> Result<Option<Unconfirmed>, String> {
    let (commit, how) = desk.worktree.last_step().map_err(|error| error.to_string())?;
    // Git does not ask the guard about what it does by itself, as in a rebase. That says nothing about anybody.
    if !how.starts_with("commit") {
        return Ok(None);
    }
    let source = desk.look_at_last_commit()?;
    let known = desk.known(&source)?;
    if known.iter().any(|it| it.allows_commit(&source.name())) && !known.iter().any(fails) {
        return Ok(None);
    }
    let unconfirmed = Unconfirmed { at: now(), commit };
    journal::append(&trace(desk), &unconfirmed).map_err(|error| error.to_string())?;
    Ok(Some(unconfirmed))
}

/// The commits of this repository that nobody had confirmed, in the last month.
pub fn unconfirmed(desk: &Desk) -> Result<Vec<Unconfirmed>, String> {
    let all = journal::read::<Unconfirmed>(&trace(desk)).map_err(|error| error.to_string())?;
    Ok(all.into_iter().filter(|it| now().since(it.at) <= MEMORY).collect())
}

fn trace(desk: &Desk) -> PathBuf {
    desk.home.state.join("unconfirmed").join(&desk.repository)
}

/// Whether stock Rust says that something is wrong.
fn fails(verdict: &Verdict) -> bool {
    verdict.stock().is_some_and(|it| it.outcome == Outcome::Failed)
}
