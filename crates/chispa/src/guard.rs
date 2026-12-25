//! Decides whether what is about to be committed may be, and remembers what was committed without that.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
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
    let missing = |known| what_is_missing(desk, &source, known);
    let (mut settled, mut trouble) = (Vec::new(), None);
    if !missing(desk.known(&source)?)?.is_empty() {
        say("Asking stock Rust about what you are about to commit. `git commit --no-verify` skips this.");
        trouble = match confirm_in_front(desk, &source, engines, missing, stop, say)? {
            End::Settled(these) => {
                settled = these;
                None
            }
            End::Stopped => Some("it was stopped".into()),
            End::Gone => Some("the files or the tools changed meanwhile. Commit again, and it asks again".into()),
            End::Unknown(why) | End::NotInTheCopy(why) => Some(why),
        };
    }
    let mut known = desk.known(&source)?;
    for verdict in settled {
        // What Git ignores may have changed meanwhile, and then it has another name.
        if !known.iter().any(|it| it.subject() == verdict.subject()) {
            known.push(verdict);
        }
    }
    let ruling = if known.iter().any(fails) {
        let here = desk.look()?.snapshot;
        let why = what_fails(&here.difference(&source.snapshot), &here.absent().collect());
        Ruling::Stay(known.into_iter().filter(fails).collect(), why)
    } else if let Some(why) = trouble {
        Ruling::Stay(Vec::new(), why)
    } else if known.iter().any(|it| it.allows_commit(&source.name())) {
        agree(desk, &source)?
    } else {
        Ruling::Stay(Vec::new(), "stock Rust has not run every test".into())
    };
    Ok((source, ruling))
}

/// Says yes, if what is staged is still what we have asked about. While a hook runs, Git lets others add files, and it
/// commits those too.
///
/// From here until Git reads the index there are some milliseconds that no hook can close. What somebody adds then is
/// committed, and [`look_back`] tells them that nobody had confirmed it. For `-a`, or for the names of some files, Git
/// makes another index and says to its hooks where. The desk has found it when it was opened, so this looks at the
/// same.
fn agree(desk: &Desk, source: &Source) -> Result<Ruling, String> {
    let now = desk.worktree.staged().map_err(|error| error.to_string())?;
    if now.id() == source.snapshot.id() {
        return Ok(Ruling::Go);
    }
    let why =
        "what is staged changed while the guard asked about it. Commit again, and it asks about what is there now";
    Ok(Ruling::Stay(Vec::new(), why.into()))
}

/// What stock Rust has to say before a commit: whatever somebody was told about exactly this, and every test at least
/// once. After a failure nothing matters. What was answered [before anybody asked](Verdict::unasked) has to be right,
/// and is not enough by itself. Nor is anything that somebody was told where Git leaves files out: a commit has those
/// too, so that was about something else.
fn what_is_missing(desk: &Desk, source: &Source, known: Vec<Verdict>) -> Result<Vec<Verdict>, String> {
    if known.iter().any(fails) {
        return Ok(Vec::new());
    }
    let has_every_test = |it: &Verdict| it.allows_commit(&source.name()) || is_waiting(it) && it.has_every_test();
    let is_covered = known.iter().any(has_every_test);
    let mut missing: Vec<_> = known.into_iter().filter(is_waiting).collect();
    if !is_covered {
        let everything = desk.subject(source, Action::Test, &["--workspace".into()])?;
        missing.push(Verdict::answered(everything, nobody("nobody has asked".into()), now()));
    }
    Ok(missing)
}

/// Why a commit with failures has to stay. Its files may be others than those where somebody works, and those that are
/// `absent` there somebody cannot even see.
fn what_fails(different: &[PathBuf], absent: &BTreeSet<&Path>) -> String {
    if different.is_empty() {
        return "stock Rust says that this does not work".into();
    }
    let mut why = "stock Rust says that what you have added does not work".to_owned();
    let (absent, others): (Vec<_>, Vec<_>) = different.iter().partition(|it| absent.contains(it.as_path()));
    for (what, files) in [("Your files are different", others), ("Git leaves these out of your worktree", absent)] {
        if !files.is_empty() {
            why += &format!(". {what}: {}", some_of(&files));
        }
    }
    why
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

/// The file with those of this repository.
pub(crate) fn trace(desk: &Desk) -> PathBuf {
    desk.home.state.join("unconfirmed").join(&desk.repository)
}

/// Whether stock Rust says that something is wrong.
fn fails(verdict: &Verdict) -> bool {
    verdict.stock().is_some_and(|it| it.outcome == Outcome::Failed)
}
