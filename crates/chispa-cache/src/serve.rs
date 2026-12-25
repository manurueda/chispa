//! Does what a command line of rustc asks for: from the cache if it can, and with the compiler if not.

use std::ffi::OsStr;
use std::os::unix::process::ExitStatusExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, ExitStatus};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chispa_process::Looks;
use chispa_store::Flight;

use crate::alone;
use crate::apart;
use crate::are_text;
use crate::arguments::{self, Compile, Reason, Request};
use crate::behind;
use crate::cache::Cache;
use crate::clippy;
use crate::compiler::Compiler;
use crate::inputs::Environment;
use crate::journal::{Entry, Outcome, Waited};
use crate::linker;
use crate::question;
use crate::queue::{self, Build};
use crate::record::Record;
use crate::relink::RELINK_VARIABLE;
use crate::review;
use crate::room;
use crate::roots::Roots;
use crate::script;
use crate::search;
use crate::shared::Shared;
use crate::stamp::Moment;
use crate::started;
use crate::targets;
use crate::unit::{Checked, How, Miss, Unit};
use crate::worker::Worker;

/// Why a package is only for those who have it in the same place, and in another worktree it never is.
const OUTSIDE: &str = "it is not in the folder of its workspace, so it says where it is";

/// How a compile or a build script ended, for Cargo and for the journal.
pub(crate) struct Done {
    pub status: ExitStatus,
    pub outcome: Outcome,
    /// Why there was nothing to reuse.
    pub why: Option<Reason>,
    /// Why nobody else can use the result, or not everybody.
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
    let asked = match &parsed {
        Ok(Request::Compile(it)) => Some(it),
        _ => None,
    };
    let output = asked.map(|it| it.out_dir.as_path());
    let cache = Cache::open(&review::cache(place, output, environment)?, place)?;
    if let Ok(Request::Question(asked)) = &parsed {
        let answered = question::answer(compiler, args, asked, environment, &cache);
        return answered.map(|()| ExitCode::SUCCESS);
    }
    let here = std::env::current_dir().map_err(|error| format!("we are nowhere: {error}"))?;
    let mut looks = Looks::default();
    asked.iter().flat_map(|it| started::by_tests(it, environment)).for_each(|it| looks.at(it));
    let (what, done) = match &parsed {
        Ok(Request::Compile(it)) => {
            apart::separate(it, environment);
            let done = protected(|| compile(compiler, args, it, &here, environment, &cache, build));
            let is_ready = done.as_ref().is_ok_and(|it| it.status.success());
            if is_ready && Shared::new(environment).has_package(&here) {
                script::take_place(it, &here, environment, &cache);
            }
            (it.crate_name.as_str(), done)
        }
        Ok(Request::Question(_)) => unreachable!("it has its answer"),
        Err(why) => (queue::name(args), Err(why.clone())),
    };
    let done = done.or_else(|why| {
        let _first = first(compiler, args, &cache, build);
        leave_alone(words, build, why)
    });
    let made = asked.filter(|_| done.as_ref().is_ok_and(|it| it.status.success()));
    made.and_then(|it| started::made(it, environment)).into_iter().for_each(|it| looks.at(it));
    let _ = targets::see(args, &here, environment, build.priority);
    write_down(&cache, what, here, started, build.waited(), &done);
    // If this could not be kept for want of room, neither can the next one until somebody makes some.
    let _ = room::watch(place);
    done.map(|it| chispa_process::code(it.status).into())
}

/// Compiles what we cannot share, for this reason, and sees what it costs. It is an error if the compiler has not run.
fn leave_alone(words: &[String], build: &Build, why: Reason) -> Result<Done, Reason> {
    let Some(ended) = alone::compile(words, build) else { return Err(why) };
    let outcome = if ended.status.success() { Outcome::Alone } else { Outcome::Failed };
    let cost = (ended.cpu_seconds() * 1000.0) as u64;
    Ok(Done { status: ended.status, outcome, why: None, unshared: Some(why), cost, resumed: false })
}

/// Tells the journal how something went. It is a pity if it cannot be written, and nothing else.
pub(crate) fn write_down(
    cache: &Cache,
    what: &str,
    here: PathBuf,
    started: Instant,
    waited: Waited,
    done: &Result<Done, Reason>,
) {
    let (outcome, why, unshared, cost, resumed) = match done {
        Ok(done) => (done.outcome, done.why.clone(), done.unshared.clone(), done.cost, done.resumed),
        Err(why) => (Outcome::Alone, None, Some(why.clone()), 0, false),
    };
    let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let took = started.elapsed().as_millis() as u64;
    let what = what.into();
    let _ = cache.journal.add(&Entry { at, what, here, outcome, why, unshared, took, waited, cost, resumed });
}

/// Keeps what the compiler remembers after a command line that it has just been through, for other worktrees. The first
/// word says when it started.
pub(crate) fn keep_session(words: &[String], environment: &Environment, place: &Path) -> Result<(), Reason> {
    let (since, words) = words.split_first().ok_or("it does not say which compile")?;
    let since = Moment::from_word(since).ok_or("it does not say when that compile started")?;
    let here = std::env::current_dir().map_err(|error| format!("we are nowhere: {error}"))?;
    with_unit(words, &here, environment, place, Worker::default(), |unit, args, _| unit.keep_session(args, since))
}

/// Has the program of a command line there as the compiler would make it, without the compiler. It is an error if that
/// one may have to run, and then nobody has heard anything. The command line starts in `here`, and we can be anywhere.
pub(crate) fn link(
    words: &[String],
    here: &Path,
    environment: &Environment,
    place: &Path,
    build: &Build,
    worker: Worker,
) -> Result<(), Reason> {
    let started = Instant::now();
    with_unit(words, here, environment, place, worker, |unit, args, cache| {
        if !unit.can_link() {
            return Err("nobody can link it without the compiler".into());
        }
        // Two threads that do that for the same package would get in each other's way.
        if !apart::is_separate(unit.compile, environment) {
            return Err("its files have to be taken apart from those of another directory".into());
        }
        let known = || Some(before(unit, &unit.reuse().ok()?));
        let ready = unit.reuse_linked().map(Done::before).or_else(known);
        let done = ready.or_else(|| linked_again(unit, || build.turn(unit.program(), args)));
        let (what, done) = (&unit.compile.crate_name, Ok(done.ok_or("the compiler has to run")?));
        write_down(cache, what, here.into(), started, build.waited(), &done);
        Ok(())
    })
}

/// Does something with the compile of a command line that starts in `here`, what the compiler is told there and its
/// cache.
fn with_unit<T>(
    words: &[String],
    here: &Path,
    environment: &Environment,
    place: &Path,
    worker: Worker,
    work: impl FnOnce(&Unit, &[String], &Cache) -> Result<T, Reason>,
) -> Result<T, Reason> {
    let (compiler, args) = split(words, environment)?;
    let Request::Compile(compile) = understand(&compiler, args, environment)? else {
        return Err("it compiles nothing".into());
    };
    let is_here = std::env::current_dir().is_ok_and(|it| it == here);
    if !is_here && !is_same_from_anywhere(&compiler, &compile, environment) {
        return Err("it names something from where it starts, and we are somewhere else".into());
    }
    let cache = review::cache_from(Some(here), place, Some(&compile.out_dir), environment)?;
    let (cache, roots) = (Cache::open(&cache, place)?, roots(here, &compile, environment)?);
    // This process can be much older than the edit, so what others have seen since it started says nothing.
    work(&Unit::new(&compiler, &compile, &roots, environment, &cache, None, worker)?, args, &cache)
}

/// Whether somebody who is somewhere else finds the same with a command line and its variables. Of all that Cargo
/// names, only the source is from where rustc starts, and there is where we look for it.
fn is_same_from_anywhere(compiler: &Compiler, compile: &Compile, environment: &Environment) -> bool {
    let externs = compile.externs.iter().filter_map(|it| it.file.as_ref());
    let named = externs.chain(&compile.dependencies).chain(&compile.searched).chain([&compiler.program]);
    let variables = ["CARGO_HOME", "DEVELOPER_DIR", "HOME", "RUSTUP_HOME", "SDKROOT", RELINK_VARIABLE];
    let folders = variables.iter().filter_map(|it| environment.get(*it)).map(Path::new);
    let searched = search::folders(environment).chain(linker::folders(environment));
    named.map(PathBuf::as_path).chain(folders).chain(searched).all(Path::is_absolute)
}

/// The compiler of a command line, and what it is told there.
fn split<'a>(words: &'a [String], environment: &Environment) -> Result<(Compiler, &'a [String]), Reason> {
    let (compiler, args) = Compiler::split(words).ok_or("it does not say which compiler")?;
    Ok((compiler.find(environment).ok_or("there is no compiler")?, args))
}

/// What a compiler is asked for, there and wherever else it looks.
fn understand(compiler: &Compiler, args: &[String], environment: &Environment) -> Result<Request, Reason> {
    compiler.is_told(args)?;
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
    are_text(std::env::vars_os())?;
    let roots = roots(here, compile, environment)?;
    let unit = Unit::new(compiler, compile, &roots, environment, cache, Some(build), Worker::default())?;
    check(&unit, args, &compile.crate_name, here, cache, build)?;

    // This one comes first, because another program that does the same would have to run again.
    if let Some(cost) = unit.reuse_linked() {
        return Ok(Done::before(cost));
    }
    let Miss { why, result } = match unit.reuse() {
        Ok(record) => return Ok(before(&unit, &record)),
        Err(miss) => miss,
    };
    if let Some(record) = unit.reuse_same() {
        return Ok(before(&unit, &record));
    }
    let _first = first(compiler, args, cache, build);
    let _flight = build.flight(cache, result);
    build.end_if_unwanted();
    // Somebody may have finished it in the meantime.
    if let Ok(record) = unit.reuse() {
        return Ok(before(&unit, &record));
    }
    let turn = build.turn(&compiler.program, args);
    // And in this one too: whoever is more urgent does not wait for us.
    if turn.as_ref().is_some_and(|it| it.had_to_wait)
        && let Ok(record) = unit.reuse()
    {
        return Ok(before(&unit, &record));
    }
    if let Some(done) = linked_again(&unit, || ()) {
        return Ok(done);
    }
    let fresh = unit.compile(args, build, turn)?;
    if let Some(trouble) = fresh.trouble() {
        eprintln!("error: {trouble}");
        let (status, cost, resumed) = (ExitStatus::from_raw(1 << 8), fresh.cost(), fresh.resumed());
        return Ok(Done { status, outcome: Outcome::Failed, why: Some(why), unshared: None, cost, resumed });
    }
    // From here on the compiler has spoken, and whatever happens to us changes nothing.
    let (status, cost, resumed) = (fresh.status(), fresh.cost(), fresh.resumed());
    let (is_only_true_here, started) = (fresh.names_a_file(), fresh.started().to_word());
    let (outcome, unshared) = match status.success().then(|| protected(|| unit.keep(fresh, build))) {
        None => (Outcome::Failed, None),
        Some(Ok(None)) => (Outcome::Kept, unit.is_outside().then(|| OUTSIDE.into())),
        Some(Ok(tie)) => (Outcome::Tied, tie),
        Some(Err(why)) => (Outcome::Alone, Some(why)),
    };
    if status.success() && !is_only_true_here && unit.wants_session(cost) {
        let words = [behind::KEEP_SESSION, &started].map(OsStr::new).into_iter().chain(compiler.words());
        // It is a pity if it does not start, and nothing else.
        let _ = behind::start(words.chain(args.iter().map(OsStr::new)));
    }
    Ok(Done { status, outcome, why: Some(unit.explain(why)), unshared, cost, resumed })
}

/// Says what the compiler said when somebody did this, now that all of it is here.
fn before(unit: &Unit, record: &Record) -> Done {
    unit.say(&record.said);
    Done::before(record.said.cost)
}

/// The right to be the first that links a program, for as long as nobody knows how much memory that takes. If many
/// worktrees want to do it at once, the others wait until they know. If the first one fails or dies, the next one is
/// the first.
fn first(compiler: &Compiler, args: &[String], cache: &Cache, build: &Build) -> Option<Flight> {
    let unknown = || build.unknown_program(&compiler.program, args);
    build.flight(cache, unknown()?).filter(|_| unknown().is_some())
}

/// Links a program again in its `turn`, if that is enough.
fn linked_again<T>(unit: &Unit, turn: impl Fn() -> T) -> Option<Done> {
    let why = || Some("the code of its libraries changed".into());
    unit.link_again(turn).then(|| Done { outcome: Outcome::Linked, why: why(), ..Done::before(0) })
}

/// Compiles once more what is in the cache, if it is the turn of this one. It is an error if the cache is wrong. Then
/// the compiler says to Cargo what it makes, as if we were not here.
fn check(unit: &Unit, args: &[String], what: &str, here: &Path, cache: &Cache, build: &Build) -> Result<(), Reason> {
    let started = Instant::now();
    let Some(Checked { how, cost }) = unit.check(args, build) else { return Ok(()) };
    let (outcome, why) = match how {
        How::Same => (Outcome::Checked, None),
        How::Restless(what) => (Outcome::Restless, Some(what)),
        How::Wrong(what) => (Outcome::Wrong, Some(what)),
    };
    let done = Ok(Done { outcome, why, ..Done::before(cost) });
    write_down(cache, what, here.into(), started, build.waited(), &done);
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

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAM: &str = "--crate-name tool src/main.rs --error-format=json \
        --json=diagnostic-rendered-ansi,artifacts,future-incompat --crate-type bin --emit=dep-info,link \
        -C metadata=a30b -C extra-filename=-09aa --out-dir /w/target/debug/deps -L dependency=/w/target/debug/deps \
        --extern leaf=/w/target/debug/deps/libleaf-2bc6.rlib";

    #[test]
    fn only_what_does_not_depend_on_where_we_are_is_the_same_from_anywhere() {
        let is_same = |rustc: &str, line: &str, more: &[(&str, &str)]| {
            let environment = more.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
            let words: Vec<_> = [rustc].into_iter().chain(line.split_whitespace()).map(str::to_owned).collect();
            let (compiler, args) = Compiler::split(&words).unwrap();
            let Ok(Request::Compile(it)) = understand(&compiler, args, &environment) else { panic!("{line}") };
            is_same_from_anywhere(&compiler, &it, &environment)
        };
        let whole = [("PATH", "/usr/bin:/bin"), ("LIBRARY_PATH", "/opt/lib"), ("SDKROOT", "/sdk")];
        assert!(is_same("/bin/rustc", PROGRAM, &whole));
        assert!(!is_same("bin/rustc", PROGRAM, &whole));
        for (whole, short) in [("dependency=/w/target", "dependency=target"), ("leaf=/w/target", "leaf=target")] {
            assert!(!is_same("/bin/rustc", &PROGRAM.replace(whole, short), &[]), "{short}");
        }
        // An empty name is the folder where one is.
        for (name, value) in
            [("PATH", "/bin:bin"), ("LIBRARY_PATH", "/opt/lib:"), ("LIBRARY_PATH", "lib"), ("SDKROOT", "sdk")]
        {
            assert!(!is_same("/bin/rustc", PROGRAM, &[(name, value)]), "{name}={value}");
        }
    }
}
