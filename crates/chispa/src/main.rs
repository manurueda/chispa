//! Fast Rust answers you can trust. `chispa help` says what it can do.
#![warn(clippy::print_stdout, clippy::print_stderr, reason = "they panic if nobody reads any more")]

use std::any::Any;
use std::io::{self, IsTerminal};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use chispa::ask::{Asker, Trouble};
use chispa::cache::{Reader, contents, size};
use chispa::cli::{self, Ahead, Ask, Request};
use chispa::confirm::report_about;
use chispa::desk::{Desk, Source};
use chispa::doctor::{self, Here, Level};
use chispa::engines::{Engines, Places};
use chispa::explain::explain;
use chispa::guard::{self, Ruling};
use chispa::home::Home;
use chispa::past::Shared;
use chispa::recorder::{self, Began};
use chispa::reserve::reserve;
use chispa::show::{News, without_what_passed};
use chispa::standing::{standings, trust_again};
use chispa::voice::{List, print, say, show};
use chispa::{ahead, clean, cleaning, confirmer, hook, known, plain, review, sharing, targets, updates};
use chispa_engine::kit::RULES;
use chispa_engine::{Engine, Outcome, Past, Rustc};
use chispa_snapshot::Key;
use chispa_verdict::message::Message;
use chispa_verdict::verdict::Verdict;
use serde_json::{Value, json};

/// We could not do what was asked, for a reason of ours.
const TROUBLE: u8 = 2;
/// Somebody pressed Ctrl-C, as shells say it.
const STOPPED: u8 = 130;

fn main() -> ExitCode {
    // Cargo may have started us in the place of a test or of rustc, and rustc in the place of the linker. Then there is
    // nothing else to do.
    chispa_engine::quick_helper();
    let words: Vec<_> = std::env::args_os().collect();
    if chispa_cache::is_for_us(&words) {
        return chispa_cache::stand_in(&words);
    }
    let done = cli::parse(words.into_iter().skip(1)).and_then(|(request, json)| {
        // By itself a panic ends with the code of tests that fail.
        let done = catch_unwind(AssertUnwindSafe(|| run(request, json))).unwrap_or_else(|panic| Err(broken(&*panic)));
        if let (true, Err(error)) = (json, &done) {
            _ = print(json!({ "schema": 1, "error": error }));
        }
        done
    });
    ExitCode::from(done.unwrap_or_else(|error| {
        say(format!("error: {error}"));
        TROUBLE
    }))
}

/// What somebody hears after a panic, such as the one that there is if the system has no thread for us.
fn broken(panic: &(dyn Any + Send)) -> String {
    let words = panic.downcast_ref::<String>().map(String::as_str).or_else(|| panic.downcast_ref::<&str>().copied());
    format!("something of ours is broken: {}", words.unwrap_or("nobody knows what"))
}

fn run(request: Request, json: bool) -> Result<u8, String> {
    let began = Began::now();
    let dir = std::env::current_dir().map_err(|error| format!("where are we? {error}"))?;
    let stop = &*chispa_process::stop_when_asked().map_err(|error| error.to_string())?;
    let open = |dir: &Path| Desk::open(dir, home()?);
    let open_again = |dir: &Path| Desk::open_again(dir, home()?);
    // Some only do something. People hear a sentence, if there is anything to say, and programs hear in any case.
    let done = |facts: Value, sentence: &str| match (json, sentence) {
        (true, _) => print(facts),
        (false, "") => Ok(true),
        (false, sentence) => print(sentence),
    };
    match request {
        Request::Help => _ = print(cli::HELP.trim_end())?,
        Request::Version => _ = print(concat!("chispa ", env!("CARGO_PKG_VERSION")))?,
        Request::Ask(question) => {
            let (desk, engines) = open_with_engines(|| open(&dir))?;
            return answer(&desk, &engines, &with_engine(question), json, stop, &began);
        }
        Request::Edited => {
            // Where there is nothing to do, people hear nothing about it: whoever edits did not ask anything.
            let facts = match open(&dir) {
                Ok(desk) => ahead::edited(&desk).map(|()| json!({ "schema": 1, "done": true })),
                Err(why) => Ok(json!({ "schema": 1, "done": false, "why": why })),
            };
            done(facts.map_err(|error| error.to_string())?, "")?;
        }
        Request::Ahead(it) => {
            let question = with_engine(it.question);
            ahead::run(&open_again(&dir)?, &engines()?, Ahead { question, ..it }, stop)?;
        }
        Request::Status => {
            let desk = open(&dir)?;
            let (source, verdict) = known::status(&desk)?;
            // Programs ask this all the time, so it does not mean that somebody has read it.
            tell(&desk, &source, &verdict, Command::Before, json)?;
        }
        Request::Wait(patience) => {
            let desk = open(&dir)?;
            let mut unsaid = Vec::new();
            let (source, verdict) =
                known::wait(&desk, &engines()?, patience, stop, &mut |line| unsaid.push(line.to_owned()))?;
            if stop.load(Ordering::Relaxed) {
                recorder::waited(&desk, patience, None, &began);
                return Ok(STOPPED);
            }
            if verdict.last().outcome != Outcome::Passed {
                without_what_passed(&unsaid).for_each(say);
            }
            tell_and_forget(&desk, &source, &verdict, Command::Before, json)?;
            recorder::waited(&desk, patience, Some(&verdict), &began);
            let is_about_now = verdict.subject().snapshot == source.name();
            return Ok(if is_about_now && verdict.stock().is_some() { exit_code(&verdict) } else { TROUBLE });
        }
        Request::Guard => return guard(&open(&dir)?, json, stop, &began),
        Request::Committed => {
            if let Some(it) = guard::look_back(&open(&dir)?)? {
                say(format!("chispa: stock Rust has not confirmed what is in this commit, {}", it.commit));
                say("chispa: `chispa explain` remembers it");
            }
        }
        Request::Confirm(dir) => confirmer::run(&open_again(&dir)?, &engines()?, stop)?,
        Request::Tidy => {
            // Nobody waits for this.
            _ = rustix::process::nice(10);
            cleaning::tidy(&home()?)?;
        }
        Request::Doctor => {
            let usable = home().and_then(|it| it.writable());
            let (home, unusable) = usable.map_or_else(|why| (None, Some(why)), |it| (Some(it), None));
            let wrapper = chispa_snapshot::wrapper(&dir).ok().flatten();
            let wrong = home.iter().flat_map(Home::caches).map(chispa_cache::wrong).collect::<io::Result<Vec<_>>>();
            let wrong = wrong.map_err(|error| error.to_string())?.concat();
            let unshared = home.as_ref().and_then(|it| sharing::unshared(&dir, it));
            let found = doctor::examine(&Here { dir: &dir, wrapper, wrong, unshared, unusable });
            let worst = found.iter().map(|it| it.level).max();
            show(&List("findings", &found), json)?;
            return Ok(u8::from(worst == Some(Level::Problem)));
        }
        Request::Update => {
            let update = updates::update()?;
            show(&update, json)?;
            return Ok(u8::from(!update.is_done()));
        }
        Request::Hook { install: true } => {
            let hook = hook::install(&dir)?.display().to_string();
            done(json!({ "schema": 1, "done": true, "hook": hook }), &format!("The guard is in {hook}"))?;
        }
        Request::Hook { install: false } => {
            let was_there = hook::remove(&dir)?;
            let sentence = if was_there { "The guard is gone." } else { "There was no guard." };
            done(json!({ "schema": 1, "done": was_there }), sentence)?;
        }
        Request::Engines => {
            // Outside a repository nobody has earned anything, and the list is the same.
            let standings = standings(open(&dir).ok().as_ref(), &dir, &engines()?)?;
            show(&List("engines", &standings), json)?;
        }
        Request::Explain => {
            show(&explain(&open(&dir)?)?, json)?;
        }
        Request::Trust(name) => {
            trust_again(&open(&dir)?, &engines()?, &name)?;
            done(json!({ "schema": 1, "done": true }), "")?;
        }
        Request::Reserve(command) => {
            let cache = find_home()?.cache;
            return Ok(reserve(&command, &cache, stop, &mut |line| say(line))?.unwrap_or(STOPPED));
        }
        Request::Try(name) => return try_engine(engines()?.named(&name)?, json, stop),
        Request::Cache { clear, names } => {
            // Outside a repository there is the one of everybody.
            let home = open(&dir).map_or_else(|_| home(), |it| Ok(it.home))?;
            if clear {
                let freed = chispa_cache::clear(&home.cache).map_err(|error| error.to_string())?;
                let sentence = format!("It is empty. That was {}.", size(freed));
                done(json!({ "schema": 1, "done": true, "freed": freed }), &sentence)?;
            } else {
                let reader = if names {
                    let used = sharing::who(&dir, home.is_under_review());
                    Reader::Owner { dir: home.cache.clone(), used }
                } else {
                    let here = Here { dir: &dir, wrapper: None, wrong: Vec::new(), unshared: None, unusable: None };
                    Reader::Other { versions: doctor::versions(&here) }
                };
                show(&contents(&home, reader)?, json)?;
            }
        }
        Request::Clean { days, yes } => {
            let home = home()?;
            let mut say = |line: &str| say(line);
            let mut report = clean::look(&home, days.unwrap_or(targets::DAYS), &mut say)?;
            if yes {
                report = report.take_away(&home, stop, &mut say);
            }
            if report.has_freed() {
                // Nobody waits for it, and whoever compiles next sends for it too.
                _ = chispa_cache::make_room();
            }
            show(&report, json)?;
            return Ok(if stop.load(Ordering::Relaxed) { STOPPED } else { u8::from(report.is_unfinished()) });
        }
        Request::Review { begin: true } => {
            review::begin(&dir, home()?)?;
            done(json!({ "schema": 1, "done": true }), review::BEGUN)?;
        }
        Request::Review { begin: false } => {
            let was_on = review::end(&dir)?;
            let sentence = if was_on { review::ENDED } else { "It was not under review." };
            done(json!({ "schema": 1, "done": was_on }), sentence)?;
        }
    }
    Ok(0)
}

/// The same question, for the engine that this person always wants, if they did not name one.
fn with_engine(question: Ask) -> Ask {
    let always = || std::env::var("CHISPA_ENGINE").ok().filter(|it| !it.is_empty());
    Ask { engine: question.engine.or_else(always), ..question }
}

/// Opens the worktree, and looks for the engines meanwhile. Neither needs the other, and until Git has said where we
/// are there is nothing else to do.
fn open_with_engines(
    open: impl FnOnce() -> Result<Desk, String> + Send,
) -> Result<(Result<Desk, String>, Engines), String> {
    let (desk, engines) = thread::scope(|scope| {
        let desk = scope.spawn(open);
        let engines = engines();
        (desk.join(), engines)
    });
    Ok((desk.unwrap_or_else(|_| Err("we could not open this worktree".into())), engines?))
}

fn answer(
    desk: &Result<Desk, String>,
    engines: &Engines,
    question: &Ask,
    json: bool,
    stop: &AtomicBool,
    began: &Began,
) -> Result<u8, String> {
    let color = question.color.unwrap_or_else(|| io::stderr().is_terminal());
    let mut unsaid = Vec::new();
    let answered = desk.as_ref().map_err(|why| Trouble::NotHere(why.clone())).and_then(|desk| {
        let asker = Asker { desk, engines, color, is_ahead: false, stop };
        let asked = asker.ask(question, &mut |line| {
            if question.quiet { unsaid.push(line.to_owned()) } else { say(line) }
        });
        asked.map(|(source, verdict)| (desk, source, verdict))
    });
    let stopped = || {
        desk.iter().for_each(|desk| recorder::asked(desk, question.action, None, began));
        Ok(STOPPED)
    };
    match answered {
        Ok((desk, source, verdict)) => {
            if verdict.last().outcome != Outcome::Passed {
                without_what_passed(&unsaid).for_each(say);
            }
            tell_and_forget(desk, &source, &verdict, Command::JustNow, json)?;
            updates::news(desk.home.of_everybody()).iter().for_each(say);
            recorder::asked(desk, question.action, Some(&verdict), began);
            Ok(exit_code(&verdict))
        }
        Err(Trouble::Stopped) => stopped(),
        // Ctrl-C ends the Git that we have just asked too, and that does not mean that there is no repository.
        Err(_) if stop.load(Ordering::Relaxed) => stopped(),
        Err(Trouble::Wrong(why)) => Err(why),
        Err(Trouble::NotHere(why)) => {
            say(format!("chispa: {why}\nchispa: this is plain Cargo, and nobody will confirm it"));
            desk.iter().for_each(|it| it.is_plain(&why));
            if json {
                let next = "Nobody confirms this. Read the exit code and what Cargo printed.";
                // With what every message has, because programs look at the alarms first.
                print(json!({
                    "schema": 1, "verdict": "unanswered", "may_commit": false, "next": next, "alarms": [], "why": why,
                }))?;
            }
            Err(format!("cargo did not start: {}", plain::cargo(question, json)))
        }
    }
}

fn guard(desk: &Desk, json: bool, stop: &AtomicBool, began: &Began) -> Result<u8, String> {
    let (source, ruling) = guard::guard(desk, &engines()?, stop, &mut |line| say(line))?;
    let is_stopped = stop.load(Ordering::Relaxed);
    recorder::guarded(desk, source.name(), (!is_stopped).then_some(&ruling), began);
    if is_stopped {
        return Ok(STOPPED);
    }
    let Ruling::Stay(wrong, why) = ruling else {
        if json {
            print(json!({ "schema": 1, "may_commit": true }))?;
        }
        return Ok(0);
    };
    for verdict in &wrong {
        tell_and_forget(desk, &source, verdict, Command::Before, json)?;
    }
    if json && wrong.is_empty() {
        print(json!({ "schema": 1, "may_commit": false, "why": why }))?;
    }
    say(format!("chispa: this commit has to wait, because {why}"));
    say("chispa: `git commit --no-verify` commits it anyway, and that leaves a trace");
    Ok(1)
}

/// When somebody typed the command that a verdict is about.
#[derive(Clone, Copy, PartialEq)]
enum Command {
    JustNow,
    /// There may have been others since, so we have to say which one it was.
    Before,
}

/// Says a verdict to somebody who asked for it, with whatever turned out to be wrong before. That is not said again.
fn tell_and_forget(
    desk: &Desk,
    source: &Source,
    verdict: &Verdict,
    command: Command,
    json: bool,
) -> Result<(), String> {
    let Some(heard) = tell(desk, source, verdict, command, json)? else { return Ok(()) };
    let noted = desk.told_mistakes(source);
    let noted = noted.and_then(|()| desk.book.heard(desk.root(), &heard).map_err(|error| error.to_string()));
    // The answer is out, and it is the same with or without a note. Another object after it would hide it.
    if let Err(error) = noted {
        say(format!("warning: you will hear this again, because we could not write down that you have: {error}"));
    }
    Ok(())
}

/// Says a verdict, with whatever turned out to be wrong before. Returns which answers those were, if somebody may have
/// read it.
fn tell(
    desk: &Desk,
    source: &Source,
    verdict: &Verdict,
    command: Command,
    json: bool,
) -> Result<Option<Vec<Verdict>>, String> {
    let text = |error: io::Error| error.to_string();
    let alarms = desk.book.alarms(desk.root()).map_err(text)?;
    // This one is being told right now.
    let others: Vec<_> = alarms.iter().filter(|it| it.subject() != verdict.subject()).cloned().collect();
    let output = Some(desk.diary.output()).filter(|it| (!others.is_empty() || wrong_now(verdict)) && it.exists());
    let reports = others.iter().chain([verdict]).map(|it| report_about(desk, it)).filter(|it| it.exists()).collect();
    let message = Message::new(verdict, &source.name(), source.lacks_files(), &others);
    let (names_command, under_review) = (command == Command::Before, desk.home.is_under_review());
    let news = News { message, names_command, under_review, output, reports, mistakes: desk.untold_mistakes(source) };
    Ok(show(&news, json)?.then_some(alarms))
}

/// Whether stock Rust said behind that something is wrong, so that nobody has seen what it printed.
fn wrong_now(verdict: &Verdict) -> bool {
    verdict.engine().is_some() && verdict.stock().is_some_and(|it| it.outcome == Outcome::Failed)
}

/// What Cargo would end with, and never a number that means that all went well when it did not.
fn exit_code(verdict: &Verdict) -> u8 {
    let last = verdict.last();
    let code = last.exit_code.and_then(|it| u8::try_from(it).ok()).filter(|it| *it != 0);
    match last.outcome {
        Outcome::Passed => 0,
        Outcome::Failed => code.unwrap_or(101),
        Outcome::Unanswered(_) => code.unwrap_or(TROUBLE),
    }
}

/// Puts an engine through every rule.
fn try_engine(engine: &dyn Engine, json: bool, stop: &AtomicBool) -> Result<u8, String> {
    let mut broken = 0;
    for rule in RULES {
        if stop.load(Ordering::Relaxed) {
            return Ok(STOPPED);
        }
        let why = rule.check(engine).err();
        broken += usize::from(why.is_some());
        match (json, why) {
            (true, why) => print(json!({ "schema": 1, "rule": rule.name, "broken": why }))?,
            (false, None) => print(format!("ok      {}", rule.name))?,
            (false, Some(why)) => print(format!("BROKEN  {}: {why}", rule.name))?,
        };
    }
    Ok(u8::from(broken > 0))
}

fn engines() -> Result<Engines, String> {
    let home = std::env::home_dir().unwrap_or_default();
    let rustup = std::env::var_os("RUSTUP_HOME").map_or_else(|| home.join(".rustup"), PathBuf::from);
    let ourselves = std::env::current_exe().map_err(|error| format!("which program are we? {error}"))?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let (rustc, past) = (rustc(), past());
    Ok(Engines::find(&Places { path: &path, rustup: &rustup, home: &home, ourselves: &ourselves, rustc, past }))
}

/// Who remembers what test programs said, unless somebody wants no cache.
fn past() -> Arc<dyn Past> {
    match chispa_cache::place(&sharing::variables()).and_then(Shared::new) {
        Some(shared) => Arc::new(shared),
        None => Arc::new(()),
    }
}

/// Where our things are, unless others can change them.
fn home() -> Result<Home, String> {
    find_home()?.checked()
}

fn find_home() -> Result<Home, String> {
    Home::find(|name| std::env::var_os(name))
}

/// Who knows what stock rustc says of itself, unless there is nowhere to remember it.
fn rustc() -> Option<Arc<Rustc>> {
    let key = Key::open(&home().ok()?.state).ok()?;
    Some(Arc::new(move |dir: &Path| chispa_snapshot::rustc(dir, &key).map_err(|error| error.to_string())))
}
