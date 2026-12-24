//! Does what a command line of rustc asks for: from the cache if it can, and with the compiler if not.

use std::ffi::OsStr;
use std::iter;
use std::os::unix::process::ExitStatusExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, ExitStatus};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::alone;
use crate::arguments::{self, Compile, Reason, Request};
use crate::behind;
use crate::cache::Cache;
use crate::clippy;
use crate::compiler::{Compiler, code};
use crate::inputs::Environment;
use crate::journal::{Entry, Outcome};
use crate::question;
use crate::queue::Build;
use crate::review;
use crate::room;
use crate::roots::Roots;
use crate::script;
use crate::shared::Shared;
use crate::unit::{Checked, How, Miss, Unit};

/// How a compile or a build script ended, for Cargo and for the journal.
pub(crate) struct Done {
    pub status: ExitStatus,
    pub outcome: Outcome,
    /// Why there was nothing to reuse.
    pub why: Option<Reason>,
    /// Why nobody else can use the result.
    pub unshared: Option<Reason>,
    pub cost: u64,
    pub resumed: bool,
}

impl Done {
    /// Nothing had to be done, because somebody did it before. That took them so much processor time.
    pub fn before(cost: u64) -> Self {
        let status = ExitStatus::default();
        Self { status, outcome: Outcome::Reused, why: None, unshared: None, cost, resumed: false }
    }
}

/// Serves a command line. `place` is the cache of everybody. It is an error if the compiler has not run: whoever asks
/// has to run it, as if we were not here.
pub(crate) fn serve(
    words: &[String],
    environment: &Environment,
    place: &Path,
    build: &Build,
) -> Result<ExitCode, Reason> {
    let started = Instant::now();
    let (compiler, args) = &split(words, environment)?;
    let parsed = understand(compiler, args, environment);
    let output = match &parsed {
        Ok(Request::Compile(it)) => Some(it.out_dir.as_path()),
        _ => None,
    };
    let cache = Cache::open(&review::cache(place, output, environment)?, place)?;
    if let Ok(Request::Question { target }) = &parsed {
        let answered = question::answer(compiler, args, target.as_deref(), environment, &cache.store);
        return answered.map(|()| ExitCode::SUCCESS);
    }
    let here = std::env::current_dir().map_err(|error| format!("we are nowhere: {error}"))?;
    let (what, done) = match &parsed {
        Ok(Request::Compile(it)) => {
            let done = protected(|| compile(compiler, args, it, &here, environment, &cache, build));
            let is_ready = done.as_ref().is_ok_and(|it| it.status.success());
            if is_ready && Shared::new(environment).has_package(&here) {
                script::take_place(it, &here, environment, &cache);
            }
            (it.crate_name.as_str(), done)
        }
        Ok(Request::Question { .. }) => unreachable!("it has its answer"),
        Err(why) => (alone::name(args), Err(why.clone())),
    };
    let done = done.or_else(|why| leave_alone(words, build, why));
    write_down(&cache, what, here, started, &done);
    // If this could not be kept for want of room, neither can the next one until somebody makes some.
    let _ = room::watch(place);
    done.map(|it| code(it.status))
}

/// Compiles what we cannot share, for this reason, and sees what it costs. It is an error if the compiler has not run.
fn leave_alone(words: &[String], build: &Build, why: Reason) -> Result<Done, Reason> {
    let Some(ended) = alone::compile(words, build) else { return Err(why) };
    let outcome = if ended.status.success() { Outcome::Alone } else { Outcome::Failed };
    let cost = (ended.cpu_seconds() * 1000.0) as u64;
    Ok(Done { status: ended.status, outcome, why: None, unshared: Some(why), cost, resumed: false })
}

/// Tells the journal how something went. It is a pity if it cannot be written, and nothing else.
pub(crate) fn write_down(cache: &Cache, what: &str, here: PathBuf, started: Instant, done: &Result<Done, Reason>) {
    let (outcome, why, unshared, cost, resumed) = match done {
        Ok(done) => (done.outcome, done.why.clone(), done.unshared.clone(), done.cost, done.resumed),
        Err(why) => (Outcome::Alone, None, Some(why.clone()), 0, false),
    };
    let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let took = started.elapsed().as_millis() as u64;
    let _ = cache.journal.add(&Entry { at, what: what.into(), here, outcome, why, unshared, took, cost, resumed });
}

/// Keeps what the compiler remembers after a command line that it has just been through, for other worktrees.
pub(crate) fn keep_session(words: &[String], environment: &Environment, place: &Path) -> Result<(), Reason> {
    let (compiler, args) = split(words, environment)?;
    let Request::Compile(compile) = understand(&compiler, args, environment)? else {
        return Err("it compiles nothing".into());
    };
    let here = std::env::current_dir().map_err(|error| format!("we are nowhere: {error}"))?;
    let cache = Cache::open(&review::cache(place, Some(&compile.out_dir), environment)?, place)?;
    let roots = roots(&here, &compile, environment)?;
    Unit::new(&compiler, &compile, &roots, environment, &cache)?.keep_session(args)
}

/// The compiler of a command line, and what it is told there.
fn split<'a>(words: &'a [String], environment: &Environment) -> Result<(Compiler, &'a [String]), Reason> {
    let (compiler, args) = Compiler::split(words).ok_or("it does not say which compiler")?;
    Ok((compiler.find(environment).ok_or("there is no compiler")?, args))
}

/// What a compiler is asked for, there and wherever else it looks.
fn understand(compiler: &Compiler, args: &[String], environment: &Environment) -> Result<Request, Reason> {
    let more = compiler.is_clippy().then(|| clippy::options(environment)).into_iter().flatten();
    arguments::parse(&args.iter().cloned().chain(more).collect::<Vec<_>>())
}

fn roots(here: &Path, compile: &Compile, environment: &Environment) -> Result<Roots, Reason> {
    Roots::new(here, compile, &Shared::new(environment))
}

fn compile(
    compiler: &Compiler,
    args: &[String],
    compile: &Compile,
    here: &Path,
    environment: &Environment,
    cache: &Cache,
    build: &Build,
) -> Result<Done, Reason> {
    let roots = roots(here, compile, environment)?;
    let unit = Unit::new(compiler, compile, &roots, environment, cache)?;
    check(&unit, args, &compile.crate_name, here, cache, build)?;

    // This one comes first, because another program that does the same would have to run again.
    if let Some(cost) = unit.reuse_linked() {
        return Ok(Done::before(cost));
    }
    let Miss { why, result } = match unit.reuse() {
        Ok(record) => return Ok(Done::before(record.said.cost)),
        Err(miss) => miss,
    };
    if let Some(record) = unit.reuse_same() {
        return Ok(Done::before(record.said.cost));
    }
    let _flight = cache.flight(result, build.priority);
    build.end_if_unwanted();
    // Somebody may have finished it in the meantime.
    if let Ok(record) = unit.reuse() {
        return Ok(Done::before(record.said.cost));
    }
    let turn = build.turn(&compile.crate_name);
    // And in this one too: whoever is more urgent does not wait for us.
    if turn.as_ref().is_some_and(|it| it.had_to_wait)
        && let Ok(record) = unit.reuse()
    {
        return Ok(Done::before(record.said.cost));
    }
    if unit.link_again() {
        let why = Some("the code of its libraries changed".into());
        return Ok(Done { outcome: Outcome::Linked, why, ..Done::before(0) });
    }
    let fresh = unit.compile(args, build, turn)?;
    if let Some(trouble) = fresh.trouble() {
        eprintln!("error: {trouble}");
        let (status, cost, resumed) = (ExitStatus::from_raw(1 << 8), fresh.cost(), fresh.resumed());
        return Ok(Done { status, outcome: Outcome::Failed, why: Some(why), unshared: None, cost, resumed });
    }
    // From here on the compiler has spoken, and whatever happens to us changes nothing.
    let (status, cost, resumed) = (fresh.status(), fresh.cost(), fresh.resumed());
    let is_only_true_here = fresh.names_a_file();
    let (outcome, unshared) = match status.success().then(|| protected(|| unit.keep(fresh, build))) {
        None => (Outcome::Failed, None),
        Some(Ok(None)) => (Outcome::Kept, None),
        Some(Ok(tie)) => (Outcome::Tied, tie),
        Some(Err(why)) => (Outcome::Alone, Some(why)),
    };
    if status.success() && !is_only_true_here && unit.wants_session(cost) {
        let words = iter::once(OsStr::new(behind::KEEP_SESSION)).chain(compiler.words());
        // It is a pity if it does not start, and nothing else.
        let _ = behind::start(words.chain(args.iter().map(OsStr::new)));
    }
    Ok(Done { status, outcome, why: Some(unit.explain(why)), unshared, cost, resumed })
}

/// Compiles once more what is in the cache, if it is the turn of this one. It is an error if the cache is wrong. Then the
/// compiler says to Cargo what it makes, as if we were not here.
fn check(unit: &Unit, args: &[String], what: &str, here: &Path, cache: &Cache, build: &Build) -> Result<(), Reason> {
    let started = Instant::now();
    let Some(Checked { how, cost }) = unit.check(args, build) else { return Ok(()) };
    let (outcome, why) = match how {
        How::Same => (Outcome::Checked, None),
        How::Restless(what) => (Outcome::Restless, Some(what)),
        How::Wrong(what) => (Outcome::Wrong, Some(what)),
    };
    write_down(cache, what, here.into(), started, &Ok(Done { outcome, why, ..Done::before(cost) }));
    if outcome == Outcome::Wrong { Err("the cache is wrong about this package".into()) } else { Ok(()) }
}

/// Our mistakes are reasons not to share something, and nothing worse.
pub(crate) fn protected<T>(work: impl FnOnce() -> Result<T, Reason>) -> Result<T, Reason> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let what = panic.downcast_ref::<String>().cloned();
        let what = what.or_else(|| panic.downcast_ref::<&str>().map(|it| it.to_string()));
        Err(format!("we made a mistake: {}", what.unwrap_or_default()))
    })
}
