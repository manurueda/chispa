//! What rustc has already compiled, reused in every worktree.
//!
//! This same program is what Cargo runs in the place of rustc, so there is nothing else to install.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use std::{io, process};

use chispa_engine::{Answer, Cargo, Engine, Question};
use chispa_permits::{Permit, Priority, Request, Turn};
use chispa_snapshot::{Environment, chosen, wrapper};

use crate::desk::nobody;
use crate::home::Home;
use crate::voice::text;

/// How Cargo and the test programs of Rust hear how many things they may do at once.
const THREADS: [&str; 2] = ["CARGO_BUILD_JOBS", "RUST_TEST_THREADS"];

/// The same question, so that what it compiles is shared and waits for its turn with this `priority`. If somebody has
/// already put another program in the place of rustc, that one stays, and so does what they think of warnings.
///
/// For both we look where Cargo will build. What is confirmed is in the copy, and the files of the worktree may say
/// something else by now.
pub fn share(question: Question, around: &Environment, priority: Priority) -> Result<Question, String> {
    let is_taken = wrapper(&question.dir).map_err(text)?.is_some();
    let ours = std::env::current_exe().ok().filter(|_| !is_taken);
    // Without it, it is as urgent as it can be.
    let priority = Some(priority).filter(|it| *it != Priority::Answer);
    let priority = priority.map(|it| (chispa_cache::PRIORITY_VARIABLE.into(), it.name().into()));
    let variables = question.variables.into_iter().chain(priority).collect();
    let warnings = chosen(&question.dir, &question.args, "warnings").map_err(text)?;
    let denies_warnings = around.knows_warnings() && warnings.is_some_and(|it| it == "deny");
    Ok(Question { rustc_wrapper: ours, variables, denies_warnings, ..question })
}

/// Asks an engine, with this `priority`. If its compilers do not ask for a turn, it counts as one build on this machine
/// while it works, and it hears how many threads there are for it when it starts.
pub fn ask(
    engine: &dyn Engine,
    question: &Question,
    priority: Priority,
    home: &Home,
    stop: &AtomicBool,
    say: &mut dyn FnMut(&str),
) -> Answer {
    if let Err(error) = forget_mistakes(question, home) {
        return nobody(format!("what the shared cache was wrong about cannot be looked at or taken away: {error}"));
    }
    if engine.takes_wrapper() {
        return engine.answer(question, stop, say);
    }
    let mut question = question.clone();
    let (threads, _turn) = portion(&question.root, priority, home);
    // Whoever has chosen how many has chosen.
    for name in THREADS.iter().filter(|it| std::env::var_os(it).is_none()) {
        question.variables.extend(threads.map(|it| (name.into(), it.to_string().into())));
    }
    engine.answer(&question, stop, say)
}

/// Has Cargo build again whatever may have come from the shared cache and be wrong, where it builds for this question.
fn forget_mistakes(question: &Question, home: &Home) -> io::Result<()> {
    // Asking Cargo takes a moment, and this happens to hardly anybody.
    let wrong = home.caches().map(chispa_cache::wrong).collect::<io::Result<Vec<_>>>()?;
    if wrong.iter().all(Vec::is_empty) {
        return Ok(());
    }
    // If Cargo cannot say where, it will not answer either.
    let by_itself = || Cargo::places(&question.dir, &question.args).map(Vec::from).unwrap_or_default();
    let places = question.target_dir.clone().map_or_else(by_itself, |it| vec![it]);
    places.iter().try_for_each(|target| home.caches().try_for_each(|it| chispa_cache::forget_wrong(it, target)))
}

/// How many threads there are for a build of this worktree, if others are at work. It counts for them until what comes
/// with that is dropped.
fn portion(root: &Path, priority: Priority, home: &Home) -> (Option<u32>, Option<Permit>) {
    let name = root.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let request = Request { name, client: process::id(), cores: 1, bytes: Some(0), priority };
    match chispa_cache::permits(&home.of_everybody().cache).and_then(|it| it.ask(request, Duration::ZERO)) {
        Ok(Turn::Now(permit)) => (permit.threads(), Some(permit)),
        // There is no room at all, and somebody wants the answer.
        Ok(Turn::NotYet(_)) => (Some(1), None),
        // Without permits it is as if there were nobody else.
        Err(_) => (None, None),
    }
}

/// The same question, for an answer that somebody confirms later. What shows the same to others does not have them
/// compiled again. `directory` is where to remember that, for one target directory that nobody else uses.
pub fn relink(mut question: Question, directory: &Path) -> Question {
    question.variables.push((chispa_cache::RELINK_VARIABLE.into(), directory.into()));
    question
}

/// Whether something that Cargo said can be because of [`relink`].
pub fn may_be_because_of_relinking(line: &str) -> bool {
    ["linking with `", "possibly newer version of crate", "but was not found in this form"]
        .iter()
        .any(|it| line.contains(it))
}

/// The variables of whoever started us, as the cache wants them.
pub fn variables() -> BTreeMap<String, String> {
    std::env::vars_os().filter_map(|(name, value)| name.into_string().ok().zip(value.into_string().ok())).collect()
}

/// Whether a program that Cargo runs in the place of rustc is one of ours.
pub fn is_ours(wrapper: &Path) -> bool {
    wrapper.file_stem().is_some_and(|it| it == "chispa" || it == "chispa-rustc")
}

/// Why nobody else can use the last thing that Cargo compiled in this directory, if that is so.
pub fn unshared(dir: &Path, home: &Home) -> Option<String> {
    let is_here = |here: &Path| here.starts_with(dir) || dir.starts_with(here);
    chispa_cache::Journal::new(&home.cache).entries().into_iter().rfind(|it| is_here(&it.here))?.unshared
}

/// Who shares what is compiled in this directory, in a sentence.
pub fn who(dir: &Path, is_under_review: bool) -> String {
    match wrapper(dir).ok().flatten() {
        _ if chispa_cache::place(&variables()).is_none() => "CHISPA_CACHE says that nothing is shared.".into(),
        Some(other) if !is_ours(&other) => {
            format!("Here `{}` is in our place, so this cache is not used.", other.display())
        }
        _ if is_under_review => "This worktree is under review, so nobody else uses it.".into(),
        Some(_) => "Every Cargo uses it here.".into(),
        None => "Whatever runs through `chispa` uses it. With `RUSTC_WRAPPER=chispa`, every Cargo does.".into(),
    }
}
