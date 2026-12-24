//! Asks stock Rust about a source, in a copy where nobody types, and writes down what comes of it.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Component, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chispa_engine::{Answer, Cargo, Outcome, Question};
use chispa_permits::Priority;
use chispa_snapshot::{Environment, Error, Shadow};
use chispa_verdict::compare::TestName;
use chispa_verdict::policy::Event;
use chispa_verdict::report::Report;
use chispa_verdict::secrets::Secrets;
use chispa_verdict::smaller::Search;
use chispa_verdict::trial::{Rerun, Ruling, judge};
use chispa_verdict::verdict::{Command, Digest, Stock, Subject, Verdict, Word};

use crate::ask::{Asker, Trouble};
use crate::desk::{Desk, Source, nobody, now, question};
use crate::diary::{Line, TheCopy, last_time};
use crate::engines::{Engines, STOCK};
use crate::reducer;
use crate::sharing::{self, share};
use crate::show::some_of;

/// What came of trying to confirm something.
#[derive(Debug)]
pub enum End {
    /// Stock Rust has the last word on all of it.
    Settled(Vec<Verdict>),
    /// Somebody stopped it.
    Stopped,
    /// The files, or the tools, are not the same any more.
    Gone,
    /// Nobody can tell from the copy, for this reason, and trying there again is of no use.
    NotInTheCopy(String),
    /// We know as much as before, for this reason.
    Unknown(String),
}

/// Who does the work of a confirmation, how urgent it is, and until when.
pub struct Work<'a> {
    /// The engines that may have to run again.
    pub engines: &'a Engines,
    /// Against everything else that wants to use this machine.
    pub priority: Priority,
    /// Whether somebody waits for it here. Behind, nothing runs where they work.
    pub is_in_front: bool,
    /// How long it can go without a word. Then it hangs, and it is over.
    pub silence: Duration,
    /// When somebody sets it, it is over.
    pub stop: &'a AtomicBool,
}

/// Confirms something here and now, because somebody is waiting for it. Whoever was doing it behind lets go.
///
/// `what` says what has to be confirmed, when it knows what is known about this source.
pub fn confirm_in_front(
    desk: &Desk,
    source: &Source,
    engines: &Engines,
    what: impl FnOnce(Vec<Verdict>) -> Result<Vec<Verdict>, String>,
    stop: &AtomicBool,
    say: &mut dyn FnMut(&str),
) -> Result<End, String> {
    let _in_front = desk.diary.wait_in_front().map_err(text)?;
    let Some(the_copy) = desk.diary.take_copy(stop).map_err(text)? else { return Ok(End::Stopped) };
    // Somebody may have finished while we waited for the copy.
    let waiting = what(desk.known(source)?)?;
    // Whoever is looking sees that it hangs.
    let work = Work { engines, priority: Priority::Awaited, is_in_front: true, silence: Duration::MAX, stop };
    let end = confirm(desk, &the_copy, source, waiting, &work, say)?;
    // If nobody does it, the report stays as it is.
    _ = reducer::send_for(desk, the_copy, &end);
    Ok(end)
}

/// Confirms what is `waiting`, which has to be about this source, and leaves a note in the diary.
pub fn confirm(
    desk: &Desk,
    _the_copy: &TheCopy,
    source: &Source,
    waiting: Vec<Verdict>,
    work: &Work,
    say: &mut dyn FnMut(&str),
) -> Result<End, String> {
    if waiting.is_empty() {
        return Ok(End::Settled(waiting));
    }
    let snapshot = source.name();
    let seen = desk.diary.read().map_err(text)?;
    // What is about to be committed may not be what somebody asked about, and then it is not in the diary.
    let is_about_it = |it: &Event| matches!(it, Event::Answered { snapshot: it, .. } if *it == snapshot);
    let answered = seen.iter().map(|it| it.event).rfind(is_about_it);
    let add = |line: Line| if answered.is_some() { desk.diary.add(&line).map_err(text) } else { Ok(()) };
    let note = |event, why| add(Line { why, ..Line::new(source.tools(), event) });
    let commands = commands(&waiting);
    let started = Event::Started { snapshot, expected: last_time(&seen, &source.tools(), &commands) };
    add(Line { commands, ..Line::new(source.tools(), started) })?;
    let end = chispa_process::unless_silent(work.silence, work.stop, |stop, is_alive| {
        let work = Work { stop, ..*work };
        let mut say = |line: &str| {
            is_alive();
            say(line);
        };
        try_to_confirm(desk, source, waiting, &work, &mut say).unwrap_or_else(End::Unknown)
    });
    let end = match end {
        End::Stopped if !work.stop.load(Ordering::Relaxed) => End::Unknown(hangs(work.silence)),
        end => end,
    };
    match &end {
        End::Settled(_) => {
            note(Event::Settled { snapshot }, None)?;
            // For the diary that is the whole source, but somebody may have asked something else about it meanwhile.
            if let Some(again) = answered.filter(|_| desk.known(source).is_ok_and(|it| it.iter().any(is_waiting))) {
                note(again, None)?;
            }
        }
        End::NotInTheCopy(reason) => note(Event::Settled { snapshot }, Some(reason.clone()))?,
        End::Stopped | End::Gone => note(Event::Stopped, None)?,
        End::Unknown(reason) => note(Event::Failed, Some(reason.clone()))?,
    }
    Ok(end)
}

fn hangs(silence: Duration) -> String {
    let minutes = silence.as_secs() / 60;
    format!("it said nothing for {minutes} minutes, so it was stopped. With `chispa wait` you can see where it hangs")
}

/// What was asked in all of these.
pub fn commands(verdicts: &[Verdict]) -> Vec<Command> {
    verdicts.iter().map(|it| it.subject().command.clone()).collect()
}

fn try_to_confirm(
    desk: &Desk,
    source: &Source,
    waiting: Vec<Verdict>,
    work: &Work,
    say: &mut dyn FnMut(&str),
) -> Result<End, String> {
    // Nobody waits for this one, and if we remember something wrong, here is where it ends.
    if !desk.has_tools_of(source)? {
        return Ok(End::Gone);
    }
    let mut copy = Shadow::open(&desk.home.copies(), &desk.worktree).map_err(|error| error.to_string())?;
    let (updated, tools) = desk.tools_while(source, || copy.update(&source.snapshot))?;
    let missing = match updated {
        Ok(updated) => updated.missing,
        Err(Error::Moved(_)) => return Ok(End::Gone),
        Err(error) => return Ok(End::Unknown(error.to_string())),
    };
    // If what Git ignores has changed since somebody asked, stock Rust answers about what there is now, and nobody else
    // has said anything about that.
    let is_same = tools == source.tools();
    let waiting = waiting.into_iter().map(|it| if is_same { it } else { unanswered(&it, tools) });
    let (mut settled, mut unknown, mut not_here) = (Vec::new(), None, None);
    for verdict in waiting {
        let there = There::new(desk, &copy, &source.environment, &verdict.subject().command, work, say);
        let mut court = Court { there, source, missing: &missing };
        let before = chispa_process::cpu_of_children();
        let end = court.settle(&verdict);
        let word = end.iter().flatten().next().map(Verdict::word);
        let spent = (chispa_process::cpu_of_children() - before).as_secs_f64();
        // If this is lost, nobody loses an answer.
        _ = desk.costs.add(&desk.repository, &verdict, word, spent, now());
        let about = |why| Some(format!("`{}`: {why}", verdict.subject().command));
        match end? {
            Ok(verdict) => settled.push(verdict),
            // The others may have an answer.
            Err(End::Unknown(why)) => unknown = about(why),
            Err(End::NotInTheCopy(why)) => not_here = about(why),
            Err(end) => return Ok(end),
        }
    }
    let is_open = unknown.map(End::Unknown).or(not_here.map(End::NotInTheCopy));
    Ok(is_open.unwrap_or(End::Settled(settled)))
}

/// The same command, with something else around the source.
fn unanswered(verdict: &Verdict, environment: Digest) -> Verdict {
    let subject = Subject { environment, ..verdict.subject().clone() };
    Verdict::answered(subject, nobody("nobody has asked".into()), now())
}

/// Whether stock Cargo can build in the copy where it does by itself. A project may look there for its own programs, so
/// nothing changes if it is inside the copy. If not, the worktree uses the same place.
fn is_inside(copy: &Shadow, command: &Command) -> bool {
    let is_inside = |it: &PathBuf| it.starts_with(copy.root()) && !it.components().any(|it| it == Component::ParentDir);
    Cargo::places(&copy.root().join(&command.dir)).is_ok_and(|it| it.iter().all(is_inside))
}

/// Where whoever works behind asks: in the copy of a worktree, where nobody types.
pub struct There<'a> {
    desk: &'a Desk,
    copy: &'a Shadow,
    /// The tools and the settings that it has.
    around: &'a Environment,
    /// Whether stock Cargo builds there as it does by itself.
    is_inside: bool,
    work: &'a Work<'a>,
    say: &'a mut dyn FnMut(&str),
}

impl<'a> There<'a> {
    /// To ask this command there, or others in the same directory.
    pub fn new(
        desk: &'a Desk,
        copy: &'a Shadow,
        around: &'a Environment,
        command: &Command,
        work: &'a Work<'a>,
        say: &'a mut dyn FnMut(&str),
    ) -> Self {
        Self { desk, copy, around, is_inside: is_inside(copy, command), work, say }
    }

    /// The directory where a command runs.
    pub fn dir(&self, command: &Command) -> PathBuf {
        self.copy.root().join(&command.dir)
    }

    /// Asks the engine with this name.
    pub fn ask(&mut self, who: &str, command: &Command) -> Result<Answer, String> {
        let engine = self.work.engines.named(who)?;
        // One that found what another one has built could take it for its own.
        let is_apart = who != STOCK || !self.is_inside;
        let target_dir = is_apart.then(|| self.copy.target(who));
        // What somebody remembers from before proves nothing now.
        let question = Question { target_dir, again: true, ..question(command, self.copy.root())? };
        let question = share(question, self.around, self.work.priority);
        Ok(sharing::ask(engine, &question, self.work.priority, &self.desk.home, self.work.stop, self.say))
    }
}

/// Everybody who has something to say about a verdict.
struct Court<'a> {
    there: There<'a>,
    source: &'a Source,
    /// What the copy does not have, because it is too large. The source does.
    missing: &'a [PathBuf],
}

impl Court<'_> {
    /// Finds out what a verdict is worth, and writes it down.
    fn settle(&mut self, verdict: &Verdict) -> Result<Result<Verdict, End>, String> {
        let (desk, work, subject) = (self.there.desk, self.there.work, verdict.subject());
        let pinned = work.engines.named(STOCK)?.describe(&self.there.dir(&subject.command))?.version;
        let known = desk.flaky.known(now()).map_err(|error| error.to_string())?;
        let first = self.stock(subject, &subject.command, &pinned)?;
        let who = verdict.engine().and_then(|it| it.engine.as_ref()).map_or(STOCK, |it| &it.engine);
        let mut reruns = Vec::new();
        loop {
            if work.stop.load(Ordering::Relaxed) {
                return Ok(Err(End::Stopped));
            }
            // Whoever compiles for us may have found something wrong, and then what they say does not count either.
            if !desk.trusts_cache_as(self.source)? {
                return Ok(Err(End::Gone));
            }
            match judge(verdict, &first, &reruns, &known, now()).map_err(|error| error.to_string())? {
                Ruling::RunAgain(tests) => {
                    self.say(&format!("    Doubtful {}, so both sides run it again", list(&tests)));
                    reruns.push(self.both(who, subject, &subject.command.only(&tests), &pinned)?);
                }
                Ruling::RunAllAgain(tests) => {
                    let tests = list(&tests);
                    self.say(&format!("    On its own it ends in another way, so everything runs again: {tests}"));
                    reruns.push(self.both(who, subject, &subject.command, &pinned)?);
                }
                Ruling::RunWhereAsked(tests) => {
                    // It may have passed in another place, and what is remembered from there would hide this from now on.
                    desk.stale.remember(&tests, now()).map_err(text)?;
                    let end = |next: &str| Ok(Err(End::NotInTheCopy(fails_here(&tests, next))));
                    if !work.is_in_front {
                        return end("`chispa wait` runs it where you work again");
                    }
                    self.say(&format!("    It passes in the copy, so everything runs here again: {}", list(&tests)));
                    let Some(answer) = self.where_asked(who, subject)? else {
                        return end("Your files are not the same any more");
                    };
                    reruns.last_mut().into_iter().for_each(|it| it.where_asked = Some(answer.clone()));
                }
                Ruling::DependsOnThePlace(tests) => {
                    let next = who_can_tell(&subject.command);
                    return Ok(Err(End::NotInTheCopy(fails_here(&tests, &next))));
                }
                Ruling::Settled { verdict, .. }
                    if !self.missing.is_empty() && verdict.last().outcome == Outcome::Failed =>
                {
                    return Ok(Err(End::Unknown(self.not_here(&subject.command))));
                }
                Ruling::Settled { verdict, flipped } => return write_down(desk, &verdict, &flipped).map(Ok),
                Ruling::StillUnknown(reason) => return Ok(Err(End::Unknown(reason))),
            }
        }
    }

    fn say(&mut self, line: &str) {
        (self.there.say)(line);
    }

    /// Both sides once more, in the copy.
    fn both(&mut self, engine: &str, of: &Subject, command: &Command, pinned: &str) -> Result<Rerun, String> {
        let engine = self.there.ask(engine, command)?;
        Ok(Rerun { engine, stock: self.stock(of, command, pinned)?, where_asked: None })
    }

    fn stock(&mut self, of: &Subject, command: &Command, pinned: &str) -> Result<Stock, String> {
        let answer = self.there.ask(STOCK, command)?;
        let subject = Subject { command: command.clone(), ..of.clone() };
        Stock::new(subject, answer, pinned).map_err(|error| error.to_string())
    }

    /// What an engine says where somebody works, as when they asked. Nothing if there is another source by now.
    fn where_asked(&mut self, engine: &str, subject: &Subject) -> Result<Option<Answer>, String> {
        let (desk, work) = (self.there.desk, self.there.work);
        let asker = Asker { desk, engines: work.engines, color: false, is_ahead: false, stop: work.stop };
        if !self.is_here()? {
            return Ok(None);
        }
        let answer = match asker.once_more(self.source, subject, engine, self.there.say) {
            Ok(answer) => answer,
            Err(Trouble::Stopped) => nobody("somebody stopped it".into()),
            Err(Trouble::Wrong(why) | Trouble::NotHere(why)) => return Err(why),
        };
        Ok(self.is_here()?.then_some(answer))
    }

    /// Whether this source is still what there is where somebody works.
    fn is_here(&self) -> Result<bool, String> {
        let now = self.there.desk.look_back()?;
        Ok(now.name() == self.source.name() && now.tools() == self.source.tools())
    }

    /// Why a failure in the copy proves nothing, and who can tell.
    fn not_here(&self, command: &Command) -> String {
        format!(
            "it fails in the copy where nobody types, and that may be because these files are too large for it: {}. {}",
            some_of(self.missing),
            who_can_tell(command)
        )
    }
}

/// How to know what stock Rust says where somebody works.
fn who_can_tell(command: &Command) -> String {
    let (action, args) = command.args.split_first().map_or(("", &[][..]), |(it, args)| (it, args));
    let words: Vec<_> =
        ["chispa", action, "--engine", STOCK].into_iter().chain(args.iter().map(String::as_str)).collect();
    format!("`{}` runs it where you work", words.join(" "))
}

/// Why what happens in the copy proves nothing about these, and what to do.
fn fails_here(tests: &[TestName], next: &str) -> String {
    format!("this fails where you work and passes in the copy: {}. {next}", list(tests))
}

fn list(tests: &[TestName]) -> String {
    tests.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
}

/// Writes down what is known now, with everything that follows from comparing two answers.
pub fn write_down(desk: &Desk, verdict: &Verdict, flipped: &[TestName]) -> Result<Verdict, String> {
    // First what nobody can lose.
    let known = desk.book.record(verdict, desk.root()).map_err(text)?;
    if verdict.comparison().is_none() {
        return Ok(known);
    }
    desk.ledger.record(&desk.repository, verdict).map_err(text)?;
    desk.flaky.remember(flipped, now()).map_err(text)?;
    // What depends on the place does not change its mind. But that it passed says nothing about another place.
    for tests in [&verdict.badly_remembered()[..], verdict.failed_only_in_copy()] {
        desk.stale.remember(tests, now()).map_err(text)?;
    }
    write_report(desk, verdict, None)?;
    Ok(known)
}

/// Writes the report of a verdict, if it is a contradiction. `search` is what came of looking for a smaller command,
/// once somebody has.
pub fn write_report(desk: &Desk, verdict: &Verdict, search: Option<&Search>) -> Result<(), String> {
    let variables = std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value)));
    let variables = variables.map(|(name, value)| (name, value.to_string_lossy().into_owned()));
    let home = std::env::home_dir().unwrap_or_default();
    let secrets = Secrets::new(desk.root(), &home, variables);
    let Some(report) = Report::new(verdict, search, &secrets) else { return Ok(()) };
    // Only this directory. If the one where it goes is not there, somebody has taken Chispa away, and the next step says
    // so.
    _ = DirBuilder::new().mode(0o700).create(reports(desk));
    fs::write(report_about(desk, verdict), report.text).map_err(text)
}

/// Where the report of a contradiction is, for whoever wants to send it to the authors of the engine.
pub fn report_about(desk: &Desk, verdict: &Verdict) -> PathBuf {
    let subject = verdict.subject();
    let name = blake3::hash(format!("{} {} {}", subject.snapshot, subject.environment, subject.command).as_bytes());
    reports(desk).join(format!("{}.txt", &name.to_hex()[..16]))
}

fn reports(desk: &Desk) -> PathBuf {
    desk.home.state.join("reports")
}

/// Whether nobody has the last word on this yet. If Cargo does not even understand the command, nobody ever will.
pub fn is_waiting(verdict: &Verdict) -> bool {
    match verdict.word() {
        Word::ProvisionalPass | Word::ProvisionalFail => true,
        Word::Unanswered => verdict.last().exit_code.is_none(),
        Word::ConfirmedPass | Word::ConfirmedFail | Word::Contradicted | Word::Superseded => false,
    }
}

fn text(error: io::Error) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::Path;
    use std::sync::Arc;

    use chispa_engine::Action;
    use chispa_engine::kit::Project;

    use super::*;
    use crate::desk::nobody;
    use crate::engines::Places;
    use crate::home::Home;

    #[test]
    fn what_hangs_where_nobody_looks_is_over_and_says_why() {
        let (project, home) = (Project::new().unwrap(), tempfile::tempdir().unwrap());
        let git = std::process::Command::new("git").args(["init", "-q"]).current_dir(project.root()).status();
        assert!(git.unwrap().success());
        let home = Home::new(home.path().join("state"), home.path().join("cache"));
        let desk = Desk::open(project.root(), home).unwrap();
        let source = desk.look().unwrap();
        let answered = Event::Answered { snapshot: source.name(), risky: false, every: 1 };
        desk.diary.add(&Line::new(source.tools(), answered)).unwrap();
        let subject = desk.subject(&source, Action::Test, &[]).unwrap();
        let waiting = vec![Verdict::answered(subject, nobody("it cannot tell".into()), now())];

        let (nowhere, path, stop) = (Path::new("/nowhere"), OsStr::new(""), &AtomicBool::new(false));
        let past = Arc::new(());
        let places = Places { path, rustup: nowhere, home: nowhere, ourselves: nowhere, rustc: None, past };
        let engines = &Engines::find(&places);
        let work = Work { engines, priority: Priority::Background, is_in_front: false, silence: Duration::ZERO, stop };
        let the_copy = desk.diary.take_copy(stop).unwrap().unwrap();
        let end = confirm(&desk, &the_copy, &source, waiting, &work, &mut |_| ()).unwrap();
        assert!(matches!(&end, End::Unknown(why) if why.contains("it said nothing for 0 minutes")), "{end:?}");
        let last = desk.diary.read().unwrap().pop().unwrap();
        assert_eq!(last.event, Event::Failed, "so that nobody tries again at once");
        assert!(last.why.unwrap().contains("`chispa wait`"));
    }
}
