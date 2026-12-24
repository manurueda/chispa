//! Fast Rust answers you can trust. `chispa help` says what it can do.
#![warn(clippy::print_stdout, clippy::print_stderr, reason = "they panic if nobody reads any more")]

use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chispa::ask::{Asker, Trouble};
use chispa::cache::{contents, size};
use chispa::cli::{self, Ahead, Ask, Request};
use chispa::confirm::report_about;
use chispa::desk::{Desk, Source};
use chispa::doctor::{self, Here, Level};
use chispa::engines::{Engines, Places};
use chispa::explain::explain;
use chispa::guard::{self, Ruling};
use chispa::home::Home;
use chispa::past::Shared;
use chispa::reducer;
use chispa::reserve::reserve;
use chispa::show::News;
use chispa::standing::{standings, trust_again};
use chispa::voice::{List, print, say, show};
use chispa::{ahead, confirmer, hook, known, plain, review, sharing, updates};
use chispa_engine::kit::RULES;
use chispa_engine::{Engine, Outcome, Past, Rustc};
use chispa_snapshot::Key;
use chispa_verdict::message::Message;
use chispa_verdict::verdict::Verdict;
use serde_json::json;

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
    let done = cli::parse(words.into_iter().skip(1)).and_then(|(request, json)| run(request, json));
    ExitCode::from(done.unwrap_or_else(|error| {
        say(format!("error: {error}"));
        TROUBLE
    }))
}

fn run(request: Request, json: bool) -> Result<u8, String> {
    let dir = std::env::current_dir().map_err(|error| format!("where are we? {error}"))?;
    let stop = &*chispa_process::stop_when_asked().map_err(|error| error.to_string())?;
    let open = |dir: &Path| Desk::open(dir, home()?);
    let open_again = |dir: &Path| Desk::open_again(dir, home()?);
    match request {
        Request::Help => _ = print(cli::HELP.trim_end())?,
        Request::Version => _ = print(concat!("chispa ", env!("CARGO_PKG_VERSION")))?,
        Request::Ask(question) => return answer(&open(&dir), &with_engine(question), json, stop),
        Request::Edited => {
            // Where there is nothing to do, there is nothing to say either: whoever edits did not ask anything.
            if let Ok(desk) = open(&dir) {
                ahead::edited(&desk).map_err(|error| error.to_string())?;
            }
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
                return Ok(STOPPED);
            }
            if verdict.last().outcome != Outcome::Passed {
                unsaid.iter().for_each(say);
            }
            tell_and_forget(&desk, &source, &verdict, Command::Before, json)?;
            let is_about_now = verdict.subject().snapshot == source.name();
            return Ok(if is_about_now && verdict.stock().is_some() { exit_code(&verdict) } else { TROUBLE });
        }
        Request::Guard => return guard(&open(&dir)?, json, stop),
        Request::Committed => {
            if let Some(it) = guard::look_back(&open(&dir)?)? {
                say(format!("chispa: stock Rust has not confirmed what is in this commit, {}", it.commit));
                say("chispa: `chispa explain` remembers it");
            }
        }
        Request::Confirm(dir) => confirmer::run(&open_again(&dir)?, &engines()?, stop)?,
        Request::Reduce(dir, subject) => reducer::run(&open_again(&dir)?, &engines()?, &subject, stop)?,
        Request::Doctor => {
            let home = home().ok();
            let around = home.as_ref().and_then(|it| sharing::around(&dir, it));
            let wrapper = around.and_then(|it| it.wrapper().map(Into::into));
            let wrong = home.iter().flat_map(Home::caches).flat_map(chispa_cache::wrong).collect();
            let found = doctor::examine(&Here { dir: &dir, wrapper, wrong });
            let worst = found.iter().map(|it| it.level).max();
            show(&List("findings", &found), json)?;
            return Ok(u8::from(worst == Some(Level::Problem)));
        }
        Request::Update => {
            let update = updates::update(&home()?)?;
            show(&update, json)?;
            return Ok(u8::from(!update.is_done()));
        }
        Request::Hook { install: true } => {
            print(format!("The guard is in {}", hook::install(&dir)?.display()))?;
        }
        Request::Hook { install: false } => {
            print(if hook::remove(&dir)? { "The guard is gone." } else { "There was no guard." })?;
        }
        Request::Engines => {
            // Outside a repository nobody has earned anything, and the list is the same.
            let standings = standings(open(&dir).ok().as_ref(), &dir, &engines()?)?;
            show(&List("engines", &standings), json)?;
        }
        Request::Explain => {
            show(&explain(&open(&dir)?)?, json)?;
        }
        Request::Trust(name) => trust_again(&open(&dir)?, &engines()?, &name)?,
        Request::Reserve(command) => {
            let cache = find_home()?.cache;
            return Ok(reserve(&command, &cache, stop, &mut |line| say(line))?.unwrap_or(STOPPED));
        }
        Request::Try(name) => return try_engine(engines()?.named(&name)?, json),
        Request::Cache { clear } => {
            // Outside a repository there is the one of everybody.
            let home = open(&dir).map_or_else(|_| home(), |it| Ok(it.home))?;
            if clear {
                let freed = chispa_cache::clear(&home.cache).map_err(|error| error.to_string())?;
                print(format!("It is empty. That was {}.", size(freed)))?;
            } else {
                let used = sharing::who(sharing::around(&dir, &home).as_ref(), home.is_under_review());
                show(&contents(&home, used)?, json)?;
            }
        }
        Request::Review { begin: true } => {
            review::begin(&dir, home()?)?;
            print(review::BEGUN)?;
        }
        Request::Review { begin: false } => {
            print(if review::end(&dir)? { review::ENDED } else { "It was not under review." })?;
        }
    }
    Ok(0)
}

/// The same question, for the engine that this person always wants, if they did not name one.
fn with_engine(question: Ask) -> Ask {
    let always = || std::env::var("CHISPA_ENGINE").ok().filter(|it| !it.is_empty());
    Ask { engine: question.engine.or_else(always), ..question }
}

fn answer(desk: &Result<Desk, String>, question: &Ask, json: bool, stop: &AtomicBool) -> Result<u8, String> {
    let color = io::stderr().is_terminal();
    let mut unsaid = Vec::new();
    let engines = engines()?;
    let answered = desk.as_ref().map_err(|why| Trouble::NotHere(why.clone())).and_then(|desk| {
        let asker = Asker { desk, engines: &engines, color, is_ahead: false, stop };
        let asked = asker.ask(question, &mut |line| {
            if question.quiet { unsaid.push(line.to_owned()) } else { say(line) }
        });
        asked.map(|(source, verdict)| (desk, source, verdict))
    });
    match answered {
        Ok((desk, source, verdict)) => {
            if verdict.last().outcome != Outcome::Passed {
                unsaid.iter().for_each(say);
            }
            tell_and_forget(desk, &source, &verdict, Command::JustNow, json)?;
            updates::news(desk.home.of_everybody()).iter().for_each(say);
            Ok(exit_code(&verdict))
        }
        Err(Trouble::Stopped) => Ok(STOPPED),
        Err(Trouble::Wrong(why)) => Err(why),
        Err(Trouble::NotHere(why)) => {
            say(format!("chispa: {why}\nchispa: this is plain Cargo, and nobody will confirm it"));
            if json {
                let next = "Nobody confirms this. Read the exit code and what Cargo printed.";
                let verdict = "unanswered";
                print(json!({ "schema": 1, "verdict": verdict, "may_commit": false, "next": next, "why": why }))?;
            }
            Err(format!("cargo did not start: {}", plain::cargo(question, json)))
        }
    }
}

fn guard(desk: &Desk, json: bool, stop: &AtomicBool) -> Result<u8, String> {
    let (source, ruling) = guard::guard(desk, &engines()?, stop, &mut |line| say(line))?;
    if stop.load(Ordering::Relaxed) {
        return Ok(STOPPED);
    }
    let Ruling::Stay(wrong, why) = ruling else { return Ok(0) };
    for verdict in &wrong {
        tell_and_forget(desk, &source, verdict, Command::Before, json)?;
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
    desk.told_mistakes(source)?;
    desk.book.heard(desk.root(), &heard).map_err(|error| error.to_string())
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
    let message = Message::new(verdict, &source.name(), &others);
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
fn try_engine(engine: &dyn Engine, json: bool) -> Result<u8, String> {
    let mut broken = 0;
    for rule in RULES {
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
    match chispa_cache::place(&sharing::variables()) {
        Some(cache) => Arc::new(Shared::new(cache)),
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
