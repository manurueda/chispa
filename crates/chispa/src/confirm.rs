//! Asks stock Rust about a source, in a copy where nobody types, and writes down what comes of it.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chispa_engine::{Answer, Cargo, NEVER_STARTED, Outcome, Question};
use chispa_permits::Priority;
use chispa_snapshot::{Environment, Error, Shadow};
use chispa_verdict::book::Book;
use chispa_verdict::compare::TestName;
use chispa_verdict::policy::Event;
use chispa_verdict::report;
use chispa_verdict::secrets::Secrets;
use chispa_verdict::trial::{Rerun, Ruling, judge};
use chispa_verdict::verdict::{Command, Digest, Stock, Subject, Verdict, Word};

use crate::ask::{Asker, Trouble, may_leave_some_out};
use crate::clean;
use crate::desk::{Desk, Source, nobody, now, question};
use crate::diary::{Line, TheCopy, last_time};
use crate::engines::{Engines, STOCK};
use crate::place::ForStock;
use crate::recorder::{self, Began};
use crate::sharing::{self, share};
use crate::show::some_of;
use crate::targets;
use crate::voice::text;

/// Why nobody can tell when that is [gone](End::Gone).
pub const GONE: &str = "the source has changed since, or the tools, or their settings";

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
    let the_copy = desk.diary.take_copy(|| stop.load(Ordering::Relaxed)).map_err(text)?;
    let Some(the_copy) = the_copy else { return Ok(End::Stopped) };
    // Somebody may have finished while we waited for the copy.
    let waiting = what(desk.known(source)?)?;
    // Whoever is looking sees that it hangs.
    let work = Work { engines, priority: Priority::Awaited, is_in_front: true, silence: Duration::MAX, stop };
    confirm(desk, &the_copy, source, waiting, &work, say)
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
    let began = Began::now();
    let snapshot = source.name();
    let seen = desk.diary.read().map_err(text)?;
    // What is about to be committed may not be what somebody asked about, and then it is not in the diary.
    let is_about_it = |it: &Event| matches!(it, Event::Answered { snapshot: it, .. } if *it == snapshot);
    let answered = seen.iter().map(|it| it.event).rfind(is_about_it);
    let add = |line: Line| if answered.is_some() { desk.diary.add(&line).map_err(text) } else { Ok(()) };
    let commands = commands(&waiting);
    let started = Event::Started { snapshot, expected: last_time(&seen, &source.tools(), &commands) };
    add(Line { commands, ..Line::new(source.tools(), started) })?;
    let mut changed = None;
    let end = chispa_process::unless_silent(work.silence, work.stop, |stop, is_alive| {
        let work = Work { stop, ..*work };
        let mut say = |line: &str| {
            is_alive();
            say(line);
        };
        try_to_confirm(desk, source, waiting, &work, &mut say, &mut changed).unwrap_or_else(End::Unknown)
    });
    let note = |event, why| add(Line { why, changed: changed.clone(), ..Line::new(source.tools(), event) });
    let end = match end {
        End::Stopped if !work.stop.load(Ordering::Relaxed) => End::Unknown(hangs(work.silence)),
        end => end,
    };
    match &end {
        End::Settled(_) => {
            note(Event::Settled { snapshot }, None)?;
            // For the diary that is the whole source, but somebody may have asked something else about it meanwhile. Or
            // the same, because our tests have left something.
            let is_open =
                |now: Source| now.name() == snapshot && desk.known(&now).is_ok_and(|it| it.iter().any(is_waiting));
            if let Some(again) = answered.filter(|_| desk.look_back().is_ok_and(is_open)) {
                note(again, None)?;
            }
        }
        End::NotInTheCopy(reason) => note(Event::Settled { snapshot }, Some(reason.clone()))?,
        End::Stopped => note(Event::Stopped, None)?,
        End::Gone => note(Event::Stopped, Some(GONE.into()))?,
        End::Unknown(reason) => note(Event::Failed, Some(reason.clone()))?,
    }
    recorder::confirmed(desk, snapshot, &end, &began);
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

/// If stock Rust [changes its mind](Court::begin_from_nothing), the report about it is in `changed`.
fn try_to_confirm(
    desk: &Desk,
    source: &Source,
    waiting: Vec<Verdict>,
    work: &Work,
    say: &mut dyn FnMut(&str),
    changed: &mut Option<String>,
) -> Result<End, String> {
    // Nobody waits for this one, and if we remember something wrong, here is where it ends.
    if !desk.has_tools_of(source)? {
        return Ok(End::Gone);
    }
    let mut copy = Shadow::open(&desk.home.copies(), &desk.worktree).map_err(|error| error.to_string())?;
    let (mut settled, mut unknown, mut not_here) = (Vec::new(), None, None);
    for verdict in waiting {
        // Each time, because the tests of the one before may have left something there.
        let (updated, copied) = desk.copy(source, |it| copy.update(it))?;
        let missing = match updated {
            Ok(updated) => updated.missing,
            Err(Error::Moved(_)) => return Ok(End::Gone),
            Err(error) => return Ok(End::Unknown(error.to_string())),
        };
        // If what is around the files has changed since somebody asked, stock Rust answers about what there is now, and
        // nobody else has said anything about that. But if it was our tests, they still go by what they were told.
        let (tools, left) = (copied.tools(), copied.left());
        let is_same = (tools, left) == (source.tools(), verdict.subject().left);
        let told = (!is_same && tools == source.tools()).then(|| verdict.clone().with_left(left));
        let verdict = if is_same { verdict } else { unanswered(&verdict, tools, left) };
        // Whoever asked about some packages has not said that they are enough for what came later.
        let is_enough = tools == source.tools() || !may_leave_some_out(desk, &verdict.subject().command);
        let verdict = if is_enough { verdict } else { verdict.unasked() };
        let command = &verdict.subject().command;
        let there = There::new(desk, &mut copy, &copied.environment, command, work, say);
        there.empty_tmp(STOCK)?;
        // What changes in the copy gets the date of now, but not what is behind a link that leads somewhere else.
        let (question, [_, build]) = (there.question(STOCK, command)?, there.places());
        ForStock::of(desk, &question, &copied.snapshot)?.forget_older(&build, work.stop, there.say)?;
        let mut court = Court { there, copied: &copied, told, missing: &missing, changed };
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
fn unanswered(verdict: &Verdict, environment: Digest, left: Option<Digest>) -> Verdict {
    let subject = Subject { environment, left, ..verdict.subject().clone() };
    Verdict::answered(subject, nobody("nobody has asked".into()), now()).asked_like(verdict)
}

/// Where stock Cargo builds by itself, if that is inside the copy. A project may look there for its own programs, so
/// then nothing changes. If it is not inside, the worktree uses the same place.
fn by_itself(copy: &Shadow, command: &Command) -> Option<[PathBuf; 2]> {
    let is_inside = |it: &PathBuf| it.starts_with(copy.root()) && !it.components().any(|it| it == Component::ParentDir);
    let args: Vec<_> = command.args.iter().map(OsString::from).collect();
    Cargo::places(&copy.root().join(&command.dir), &args).ok().filter(|it| it.iter().all(is_inside))
}

/// Where whoever works behind asks: in the copy of a worktree, where nobody types.
struct There<'a> {
    desk: &'a Desk,
    copy: &'a mut Shadow,
    /// The tools and the settings that it has.
    around: &'a Environment,
    /// Where stock Cargo builds there as it does [by itself](by_itself), if it can.
    by_itself: Option<[PathBuf; 2]>,
    work: &'a Work<'a>,
    say: &'a mut dyn FnMut(&str),
}

impl<'a> There<'a> {
    /// To ask this command there, or others in the same directory.
    fn new(
        desk: &'a Desk,
        copy: &'a mut Shadow,
        around: &'a Environment,
        command: &Command,
        work: &'a Work<'a>,
        say: &'a mut dyn FnMut(&str),
    ) -> Self {
        Self { desk, by_itself: by_itself(copy, command), copy, around, work, say }
    }

    /// Where stock Cargo builds: what somebody asked for, and all that it needs for that.
    fn places(&self) -> [PathBuf; 2] {
        self.by_itself.clone().unwrap_or_else(|| [(); 2].map(|()| self.copy.target(STOCK)))
    }

    /// Whether there is nothing that it has built.
    fn is_empty(&self) -> bool {
        self.places().iter().all(|it| targets::what_is_built(it, |it| self.copy.has(it)).is_empty())
    }

    /// Takes that away.
    fn empty(&self) -> Result<(), String> {
        let ours = self.desk.home.copies();
        let emptied = self.places().iter().try_for_each(|it| clean::empty(it, &ours, |it| self.copy.has(it)));
        emptied.map_err(|error| format!("stock Rust cannot begin from nothing in the copy: {error}"))
    }

    /// Takes away what tests have left in the folder that Cargo gives them for that, where the engine with this name
    /// builds.
    fn empty_tmp(&self, who: &str) -> Result<(), String> {
        let places: Vec<_> = if who == STOCK { self.places().into() } else { vec![self.copy.target(who)] };
        places.iter().try_for_each(|it| self.copy.empty_tmp(it)).map_err(|error| error.to_string())
    }

    /// The directory where a command runs.
    fn dir(&self, command: &Command) -> PathBuf {
        self.copy.root().join(&command.dir)
    }

    /// Asks the engine with this name.
    fn ask(&mut self, who: &str, command: &Command) -> Result<Answer, String> {
        let (engine, question) = (self.work.engines.named(who)?, self.question(who, command)?);
        Ok(sharing::ask(engine, &question, self.work.priority, &self.desk.home, self.work.stop, self.say))
    }

    /// What the engine with this name is asked.
    fn question(&self, who: &str, command: &Command) -> Result<Question, String> {
        // One that found what another one has built could take it for its own.
        let is_apart = who != STOCK || self.by_itself.is_none();
        let target_dir = is_apart.then(|| self.copy.target(who));
        let question = question(command, self.copy.root())?;
        let args = question.args.iter().map(|it| self.there(it)).collect();
        // What somebody remembers from before proves nothing now.
        let question = Question { target_dir, again: true, args, ..question };
        share(question, self.around, self.work.priority)
    }

    /// An argument as it is there. Programs name a package by its whole address, such as
    /// `path+file:///work/leaf#0.1.0`, and in the copy it has another one.
    fn there(&self, arg: &OsStr) -> OsString {
        let [from, to] = [self.desk.root(), self.copy.root()].map(|it| format!("file://{}", it.display()));
        let moved = |it: &str| {
            let (before, rest) = it.split_once(&from)?;
            // Another project can have a name that only starts like this one.
            (rest.is_empty() || rest.starts_with(['/', '#', '?'])).then(|| format!("{before}{to}{rest}").into())
        };
        arg.to_str().and_then(moved).unwrap_or_else(|| arg.into())
    }
}

/// Everybody who has something to say about a verdict.
struct Court<'a> {
    there: There<'a>,
    /// What the copy has.
    copied: &'a Source,
    /// What they were told, if that was before our tests [left](Source::left) what is there now.
    told: Option<Verdict>,
    /// What the copy does not have, and the source does.
    missing: &'a [PathBuf],
    /// Where it says what stock Rust [changed its mind](Self::begin_from_nothing) about, if it did.
    changed: &'a mut Option<String>,
}

impl Court<'_> {
    /// Finds out what a verdict is worth, and writes it down.
    ///
    /// Cargo can take an old program for a new one, and that one says the same each time. So nobody is blamed, neither
    /// the engine nor the place, before stock Rust has [begun from nothing](Self::begin_from_nothing).
    fn settle(&mut self, verdict: &Verdict) -> Result<Result<Verdict, End>, String> {
        let (desk, work, subject) = (self.there.desk, self.there.work, verdict.subject());
        let pinned = work.engines.named(STOCK)?.describe(&self.there.dir(&subject.command))?.version;
        let known = desk.flaky.known(now()).map_err(text)?;
        let moved = desk.stale.known(now()).map_err(text)?;
        let mut is_from_nothing = self.there.is_empty() || self.is_emptied_now_and_then();
        let mut first = self.stock(subject, &subject.command, &pinned)?;
        let who = verdict.engine().and_then(|it| it.engine.as_ref()).map_or(STOCK, |it| &it.engine);
        let mut reruns = Vec::new();
        loop {
            if work.stop.load(Ordering::Relaxed) {
                return Ok(Err(End::Stopped));
            }
            // Whoever compiles for us may have found something wrong, and then what they say does not count either. Nor
            // does what other tools say, or the same ones with other settings. It takes minutes, and Cargo reads them
            // each time.
            if !desk.trusts_cache_as(self.copied)? || !desk.still_has_tools_of(self.copied)? {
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
                Ruling::Settled { verdict, .. }
                    if !self.missing.is_empty() && verdict.last().outcome == Outcome::Failed =>
                {
                    return Ok(Err(End::Unknown(self.not_here(&subject.command))));
                }
                ruling if !is_from_nothing && let Some(why) = why_from_nothing(&ruling, &moved) => {
                    is_from_nothing = true;
                    first = self.begin_from_nothing(why, verdict, &first, &pinned)?;
                    reruns.clear();
                }
                Ruling::RunWhereAsked(tests) => {
                    // It may have passed in another place, and what is remembered from there would hide this from now
                    // on.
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
                Ruling::Settled { verdict: settled, flipped } => {
                    if let Some(told) = &self.told {
                        // As if they had heard it now, so if it is wrong there is an alarm.
                        desk.book.record_anew(told, desk.root()).map_err(text)?;
                    }
                    return write_down(desk, self.copied, &settled, &flipped).map(Ok);
                }
                Ruling::StillUnknown(reason) => return Ok(Err(End::Unknown(reason))),
            }
        }
    }

    fn say(&mut self, line: &str) {
        (self.there.say)(line);
    }

    /// An engine can miss the same as Cargo, and then they agree. So now and then stock Rust begins from nothing
    /// although nobody has a doubt, if nobody waits for it. If that is not possible, this one is like all the others.
    fn is_emptied_now_and_then(&mut self) -> bool {
        let is_background = self.there.work.priority == Priority::Background;
        if !is_background || !chispa_cache::is_one_to_check(&sharing::variables()) {
            return false;
        }
        self.say("    Now and then stock Rust does it all from nothing, and this is one of those times");
        self.there.empty().is_ok()
    }

    /// What stock Rust says when it begins from nothing. That takes the place of all that it has said before.
    fn begin_from_nothing(
        &mut self,
        why: &str,
        verdict: &Verdict,
        before: &Stock,
        pinned: &str,
    ) -> Result<Stock, String> {
        self.say(&format!("    {why}, so stock Rust does it all again from nothing, and that is what counts"));
        self.there.empty()?;
        self.tidy(verdict.subject(), STOCK)?;
        let now = self.stock(verdict.subject(), &verdict.subject().command, pinned)?;
        if let Some(report) = write_change(self.there.desk, verdict, before, &now)? {
            self.say(&format!("    It says something else now. What happened: {report}"));
            *self.changed = Some(report);
        }
        Ok(now)
    }

    /// Both sides once more, in the copy.
    fn both(&mut self, engine: &str, of: &Subject, command: &Command, pinned: &str) -> Result<Rerun, String> {
        self.tidy(of, engine)?;
        let engine = self.there.ask(engine, command)?;
        self.tidy(of, STOCK)?;
        Ok(Rerun { engine, stock: self.stock(of, command, pinned)?, where_asked: None })
    }

    /// Takes away what the last run has left in the copy, before `who` runs there. A test may pass only thanks to that.
    fn tidy(&mut self, of: &Subject, who: &str) -> Result<(), String> {
        let copy = &mut self.there.copy;
        let (updated, now) = self.there.desk.copy(self.copied, |it| copy.update(it))?;
        updated.map_err(|error| error.to_string())?;
        self.there.empty_tmp(who)?;
        // With this answer and the one before, nobody could say what they are about.
        let is_same = (now.tools(), now.left()) == (of.environment, of.left);
        if is_same { Ok(()) } else { Err("what is around the source has changed since stock Rust began".into()) }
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
        if !self.is_here(subject)? {
            return Ok(None);
        }
        let answer = match asker.once_more(self.copied, subject, engine, self.there.say) {
            Ok(answer) => answer,
            Err(Trouble::Stopped) => nobody("somebody stopped it".into()),
            Err(Trouble::Wrong(why) | Trouble::NotHere(why)) => return Err(why),
        };
        Ok(self.is_here(subject)?.then_some(answer))
    }

    /// Whether what this is about is still what there is where somebody works.
    fn is_here(&self, of: &Subject) -> Result<bool, String> {
        let now = self.there.desk.look_back()?;
        Ok((now.name(), now.tools(), now.left()) == (of.snapshot, of.environment, of.left))
    }

    /// Why a failure in the copy proves nothing, and who can tell.
    fn not_here(&self, command: &Command) -> String {
        format!(
            "it fails in the copy where nobody types, and that may be because it does not have these files: {}. {}",
            some_of(self.missing),
            who_can_tell(command)
        )
    }
}

/// Why what stock Rust has built before proves nothing now, if that is so.
fn why_from_nothing(ruling: &Ruling, moved: &BTreeSet<TestName>) -> Option<&'static str> {
    match ruling {
        // Nobody can clean the copy by hand.
        Ruling::StillUnknown(why) if why.contains(NEVER_STARTED) => Some("A test program did not start"),
        ruling => is_in_dispute(ruling, moved).then_some("They do not agree"),
    }
}

/// Whether the engine or the place would get the blame now. Of the tests that have [`moved`](Desk::stale) we know
/// already that it is the place.
fn is_in_dispute(ruling: &Ruling, moved: &BTreeSet<TestName>) -> bool {
    let is_news = |tests: &[TestName]| tests.iter().any(|it| !moved.contains(it));
    match ruling {
        Ruling::Settled { verdict, .. } => {
            verdict.word() == Word::Contradicted || is_news(verdict.failed_only_in_copy())
        }
        Ruling::RunWhereAsked(tests) => is_news(tests),
        _ => false,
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
pub fn write_down(desk: &Desk, source: &Source, verdict: &Verdict, flipped: &[TestName]) -> Result<Verdict, String> {
    // First what nobody can lose.
    let record = if source.is_whole() { Book::record } else { Book::record_anew };
    let known = record(&desk.book, verdict, desk.root()).map_err(text)?;
    if verdict.comparison().is_none() {
        return Ok(known);
    }
    desk.ledger.record(&desk.repository, verdict).map_err(text)?;
    desk.flaky.remember(flipped, now()).map_err(text)?;
    // What depends on the place does not change its mind. But that it passed says nothing about another place.
    for tests in [&verdict.badly_remembered()[..], verdict.failed_only_in_copy()] {
        desk.stale.remember(tests, now()).map_err(text)?;
    }
    write_report(desk, verdict)?;
    Ok(known)
}

/// Writes the report of a verdict, if it is a contradiction.
fn write_report(desk: &Desk, verdict: &Verdict) -> Result<(), String> {
    let report = report::of(verdict, &secrets(desk));
    report.map_or(Ok(()), |it| write(desk, &report_about(desk, verdict), &it))
}

/// The same if stock Rust says something else when it begins from nothing, whatever comes of this verdict. Gives where
/// it is.
fn write_change(desk: &Desk, verdict: &Verdict, before: &Stock, now: &Stock) -> Result<Option<String>, String> {
    let Some(report) = report::of_change(before, now, &secrets(desk)) else { return Ok(None) };
    // The other one is for the authors of an engine.
    let file = report_about(desk, verdict).with_extension("stock.txt");
    write(desk, &file, &report).map(|()| Some(file.display().to_string()))
}

/// What stays out of every report.
fn secrets(desk: &Desk) -> Secrets {
    let variables = std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value)));
    let variables = variables.map(|(name, value)| (name, value.to_string_lossy().into_owned()));
    Secrets::new(desk.root(), &std::env::home_dir().unwrap_or_default(), variables)
}

fn write(desk: &Desk, file: &Path, report: &str) -> Result<(), String> {
    // Only this directory. If the one where it goes is not there, somebody has taken Chispa away, and the next step
    // says so.
    _ = DirBuilder::new().mode(0o700).create(reports(desk));
    fs::write(file, report).map_err(text)
}

/// Where the report of a contradiction is, for whoever wants to send it to the authors of the engine.
pub fn report_about(desk: &Desk, verdict: &Verdict) -> PathBuf {
    let Subject { snapshot, environment, left, command } = verdict.subject();
    let name = blake3::hash(format!("{snapshot} {environment} {left:?} {command}").as_bytes());
    reports(desk).join(format!("{}.txt", &name.to_hex()[..16]))
}

/// The directory where all of them are.
pub(crate) fn reports(desk: &Desk) -> PathBuf {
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

#[cfg(test)]
mod tests {
    use chispa_engine::Action;

    use super::*;
    use crate::desk::{self, nobody};

    #[test]
    fn what_hangs_where_nobody_looks_is_over_and_says_why() {
        let (desk, _project, _home) = desk::of_a_new_project();
        let source = desk.look().unwrap();
        let answered = Event::Answered { snapshot: source.name(), risky: false, every: 1 };
        desk.diary.add(&Line::new(source.tools(), answered)).unwrap();
        let subject = desk.subject(&source, Action::Test, &[]).unwrap();
        let waiting = vec![Verdict::answered(subject, nobody("it cannot tell".into()), now())];

        let (engines, stop) = (&Engines::of_nobody(), &AtomicBool::new(false));
        let work = Work { engines, priority: Priority::Background, is_in_front: false, silence: Duration::ZERO, stop };
        let the_copy = desk.diary.take_copy(|| false).unwrap().unwrap();
        let end = confirm(&desk, &the_copy, &source, waiting, &work, &mut |_| ()).unwrap();
        assert!(matches!(&end, End::Unknown(why) if why.contains("it said nothing for 0 minutes")), "{end:?}");
        let last = desk.diary.read().unwrap().pop().unwrap();
        assert_eq!(last.event, Event::Failed, "so that nobody tries again at once");
        assert!(last.why.unwrap().contains("`chispa wait`"));
    }

    /// What is outside may be of somebody, and before a run from nothing all that is there goes.
    #[test]
    fn stock_rust_builds_by_itself_only_inside_the_copy() {
        // Cargo would go by that before all that we say here.
        if std::env::var_os("CARGO_TARGET_DIR").is_some() {
            return;
        }
        let (desk, _project, _home) = desk::of_a_new_project();
        let mut copy = Shadow::open(&desk.home.copies(), &desk.worktree).unwrap();
        copy.update(&desk.look().unwrap().snapshot).unwrap();
        let places = |target: &str| {
            let config = format!("build.target-dir='{target}'");
            let args = ["test", "--config", &config].map(str::to_owned).into();
            by_itself(&copy, &Command { dir: String::new(), args })
        };
        assert_eq!(places("out").map(|it| it[0].clone()), Some(copy.root().join("out")));
        assert_eq!(places("../out"), None);
        assert_eq!(places(desk.root().join("out").to_str().unwrap()), None);
    }

    fn work<'a>(engines: &'a Engines, stop: &'a AtomicBool) -> Work<'a> {
        Work { engines, priority: Priority::Awaited, is_in_front: true, silence: Duration::MAX, stop }
    }

    #[test]
    fn an_address_in_the_worktree_is_one_in_the_copy() {
        let (desk, _project, _home) = desk::of_a_new_project();
        let source = desk.look().unwrap();
        let command = desk.subject(&source, Action::Test, &[]).unwrap().command;
        let mut copy = Shadow::open(&desk.home.copies(), &desk.worktree).unwrap();
        let (from, to) = (desk.root(), copy.root().to_owned());
        let (engines, stop) = (Engines::of_nobody(), AtomicBool::new(false));
        let (work, mut say) = (work(&engines, &stop), |_: &str| ());
        let there = There::new(&desk, &mut copy, &source.environment, &command, &work, &mut say);
        let address = |root: &Path, rest: &str| OsString::from(format!("path+file://{}{rest}", root.display()));
        for rest in ["", "/leaf#0.1.0", "#0.1.0", "?branch=main"] {
            assert_eq!(there.there(&address(from, rest)), address(&to, rest));
        }
        for other in [address(from, "-other/leaf#0.1.0"), "leaf".into()] {
            assert_eq!(there.there(&other), other);
        }
    }

    /// If it is not, what an engine says there now is about something else, and can confirm nothing.
    #[test]
    fn a_source_is_here_as_long_as_it_is_the_same_with_all_that_is_around() {
        let (desk, project, _home) = desk::of_a_new_project();
        project.write(".gitignore", "/target\n/secret\n/made\n");
        project.write("secret", "1");
        let source = desk.look().unwrap();
        let subject = desk.subject(&source, Action::Test, &[]).unwrap();
        let mut copy = Shadow::open(&desk.home.copies(), &desk.worktree).unwrap();
        let (engines, stop) = (Engines::of_nobody(), AtomicBool::new(false));
        let (work, mut say, mut changed) = (work(&engines, &stop), |_: &str| (), None);
        let there = There::new(&desk, &mut copy, &source.environment, &subject.command, &work, &mut say);
        let court = Court { there, copied: &source, told: None, missing: &[], changed: &mut changed };
        let is_here = || court.is_here(&subject).unwrap();
        assert!(is_here());
        project.write("secret", "2");
        assert!(!is_here());
        project.write("secret", "1");
        assert!(is_here());
        project.write("made", "");
        desk.leave(&source).unwrap();
        assert!(!is_here(), "our tests have left something");
        fs::remove_file(project.root().join("made")).unwrap();
        project.write("leaf/src/lib.rs", "");
        assert!(!is_here());
    }
}
