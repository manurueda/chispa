//! Answers a question about the source as it is now.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{fs, thread};

use chispa_cache::undo_relinks;
use chispa_engine::{
    Action, Answer, Cargo, Description, Engine, Outcome, Question, Quick, date_metadata, forget_older, options,
    profiles,
};
use chispa_permits::Priority;
use chispa_process::until;
use chispa_snapshot::Snapshot;
use chispa_verdict::compare::TestName;
use chispa_verdict::ledger::Candidate;
use chispa_verdict::policy::{Event, is_risky};
use chispa_verdict::time::Time;
use chispa_verdict::trial::{Ruling, judge};
use chispa_verdict::verdict::{Command, Digest, Stock, Subject, Verdict, Word};

use crate::ahead;
use crate::answers::{self, Turn};
use crate::cli::Ask;
use crate::confirm::{is_waiting, write_down};
use crate::confirmer;
use crate::desk::{After, Desk, Source, nobody, now, question};
use crate::diary::Line;
use crate::engines::{Engines, STOCK};
use crate::place::{self, ForStock};
use crate::sharing::{self, may_be_because_of_relinking, relink, share};
use crate::show::{ago, some_of};
use crate::surroundings::throughout;
use crate::voice::text;

/// Where Cargo writes which versions it has chosen.
const LOCK: &str = "Cargo.lock";
/// How often we look whether something is over.
const LOOK: Duration = Duration::from_millis(20);

/// Why there is no verdict.
#[derive(Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Somebody stopped it.
    Stopped,
    /// What was asked makes no sense, for this reason.
    Wrong(String),
    /// We cannot do it here, for this reason. Cargo can.
    NotHere(String),
}

impl From<String> for Trouble {
    fn from(why: String) -> Self {
        Self::NotHere(why)
    }
}

/// Why an answer does not count, or why there is none.
enum Change {
    /// These files of the source are not as they were.
    Files(Vec<PathBuf>),
    /// Cargo has chosen other versions, and these files are not as they were.
    Versions(Vec<PathBuf>),
    /// Somebody has chosen other tools, or other settings for them. These files may not be as they were either.
    Tools(Vec<PathBuf>),
    /// Only what is around them.
    Around,
}

/// Why it begins again. Without any files it was the tools.
fn has_changed(files: Option<&[PathBuf]>) -> String {
    let of_files = |it| format!("the source changed meanwhile: {}", some_of(it));
    files.map_or_else(|| "the tools, or their settings, changed meanwhile".into(), of_files)
}

/// Why nobody can tell, if the same happens again.
fn always_changes(files: Option<&[PathBuf]>) -> String {
    let of_files = |it| {
        format!(
            "the source changes while this runs: {}. If a test writes that each time, it belongs where Git ignores it",
            some_of(it)
        )
    };
    files.map_or_else(|| "the tools, or their settings, change while this runs".into(), of_files)
}

/// Whoever wants to know something.
#[derive(Clone, Copy)]
pub struct Asker<'a> {
    /// Where they work.
    pub desk: &'a Desk,
    /// Those who can answer.
    pub engines: &'a Engines,
    /// Whether they want colors.
    pub color: bool,
    /// Whether nobody has asked yet, and this only gets the answer ready.
    pub is_ahead: bool,
    /// When somebody sets it, it does not matter any more.
    pub stop: &'a AtomicBool,
}

impl Asker<'_> {
    /// Answers a question. If somebody is told something that needs it, leaves somebody behind to confirm it.
    pub fn ask(&self, ask: &Ask, say: &mut dyn FnMut(&str)) -> Result<(Source, Verdict), Trouble> {
        let desk = self.desk;
        // Stock Rust repeats them in a copy.
        let args = desk.worktree.arguments(&desk.dir(), &ask.args).map_err(|error| error.to_string())?;
        let ask = &Ask { args, ..ask.clone() };
        let who = candidates(ask, self.engines)?;
        place::prepare(desk);
        let (mut moved_before, mut had_other_versions) = (None::<Vec<PathBuf>>, false);
        loop {
            let (source, end) = self.try_once(ask, &who, moved_before.as_deref(), say)?;
            let are_tools = matches!(end, Err(Change::Tools(_)));
            let (moved, are_others) = match end {
                Ok(verdict) => return Ok((source, verdict)),
                Err(Change::Around) => continue,
                Err(Change::Files(moved) | Change::Tools(moved)) => (moved, false),
                Err(Change::Versions(moved)) => (moved, true),
            };
            let files = (!are_tools).then_some(&*moved);
            // Cargo chooses versions once, and before anything runs. So that is not the one time that we start again.
            let is_free = are_others && !had_other_versions;
            if moved_before.is_some() && !is_free {
                let subject = desk.subject(&source, ask.action, &ask.args)?;
                return Ok((source, Verdict::answered(subject, nobody(always_changes(files)), now())));
            }
            say(&format!("   Starting again, because {}", has_changed(files)));
            if is_free {
                had_other_versions = true;
            } else {
                moved_before = Some(moved);
            }
        }
    }

    /// Answers it about the source as it is now, unless that changes meanwhile. The files that changed the last time
    /// are `before`, if there was one.
    fn try_once(
        &self,
        ask: &Ask,
        who: &[&str],
        before: Option<&[PathBuf]>,
        say: &mut dyn FnMut(&str),
    ) -> Result<(Source, Result<Verdict, Change>), Trouble> {
        let desk = self.desk;
        // Everything that takes a moment, at the same time.
        let (source, who) = thread::scope(|scope| {
            let who = scope.spawn(|| describe(desk, self.engines, who));
            (desk.look(), who.join())
        });
        let (source, who) = (source?, who.map_err(|_| "asking the engines who they are failed".to_owned())??);
        let subject = desk.subject(&source, ask.action, &ask.args)?;
        let name = answers::name(&subject, ask, self.color);
        if !self.is_ahead {
            ahead::asked(desk, &name, self.color).map_err(text)?;
        }
        if let Some(verdict) = self.reuse(ask, &source, &subject, &name, say)? {
            return Ok((source, Ok(verdict)));
        }

        // They may have heard it before our tests left something, and then it is still the last that they know.
        let known = desk.known(&source)?.into_iter().find(|it| it.subject().command == subject.command);
        let answer = match desk.answers.take_turn(&name, self.stop, say).map_err(text)? {
            Turn::Stopped => return Err(Trouble::Stopped),
            Turn::Theirs(at) => self.take_theirs(ask, &source, at)?,
            Turn::Ours(mut pen) => {
                let say = &mut |line: &str| {
                    pen.say(line);
                    say(line);
                };
                let answer = self
                    .while_versions_stay(say, |it, say| it.answer(ask, &source, &subject, &who, known.as_ref(), say))?;
                let answer = self.keep(&source, &subject, answer, before, say)?;
                if let Ok(verdict) = &answer {
                    pen.end(verdict);
                }
                answer
            }
        };
        let answer = match answer {
            Ok(verdict) => Ok(self.tell(&source, verdict, &name, say)?),
            Err(change) => Err(change),
        };
        Ok((source, answer))
    }

    /// What somebody else has answered at this moment. Their tests may have left something, and then it is about what
    /// is there now.
    fn take_theirs(&self, ask: &Ask, source: &Source, at: Time) -> Result<Result<Verdict, Change>, Trouble> {
        let subject = self.desk.subject(&self.desk.look()?, ask.action, &ask.args)?;
        let theirs = self.desk.book.ask(&subject, self.desk.root()).map_err(text)?;
        if let Some(verdict) = theirs.filter(|it| it.answered_at() == at) {
            // They may have begun before a change that nobody sees. What an engine says will be confirmed with what is
            // there by then, and this would not.
            let may_be_old = verdict.stock().is_some() && !source.is_whole();
            return Ok(if may_be_old { Err(Change::Around) } else { Ok(verdict) });
        }
        let moved = source.snapshot.changed_since().map_err(|error| error.to_string())?;
        Ok(Err(if moved.is_empty() { Change::Around } else { Change::Files(moved) }))
    }

    /// Writes down what somebody has just answered here, if the source has stayed as it was. Without an answer, Cargo
    /// has chosen other versions.
    fn keep(
        &self,
        source: &Source,
        subject: &Subject,
        answer: Option<(Verdict, Vec<TestName>)>,
        before: Option<&[PathBuf]>,
        say: &mut dyn FnMut(&str),
    ) -> Result<Result<Verdict, Change>, Trouble> {
        let desk = self.desk;
        // Nobody confirms in a copy what stock Rust says here, so for that a file that came and went counts too. And so
        // do the tools: Cargo reads the settings when it starts, and that can be long after we have looked. Whoever
        // confirms in a copy looks at them there.
        let is_final = answer.as_ref().is_some_and(|(it, _)| it.stock().is_some());
        let look_around = || -> Result<_, String> {
            let folders = source.snapshot.folders_moved_since().map_err(|error| error.to_string())?;
            Ok((folders, desk.still_has_tools_of(source)?))
        };
        let (after, around) = thread::scope(|scope| {
            let around = is_final.then(|| scope.spawn(look_around));
            let failed = |_| Err("looking at the tools failed".to_owned());
            (desk.leave(source), around.map(|it| it.join().unwrap_or_else(failed)))
        });
        let After { mut moved, mut saved, left } = after?;
        let (folders, has_tools) = around.transpose()?.unwrap_or((Vec::new(), true));
        moved.extend(folders);
        // Of what Git ignores, a server may write in another file each time, and that is no reason not to answer.
        if before.is_none() {
            moved.append(&mut saved);
        }
        let Some((verdict, flipped)) = answer else {
            if moved.is_empty() {
                // Git ignores it.
                moved.push(LOCK.into());
            }
            return Ok(Err(Change::Versions(moved)));
        };
        if !has_tools {
            return Ok(Err(Change::Tools(moved)));
        }
        if !moved.is_empty() {
            // Tests that write next to the source, and always the same, change nothing that matters. For what a copy
            // confirms, it is enough that they have done it before.
            let habits = match before {
                Some(before) => before.iter().cloned().collect(),
                None if is_final => BTreeSet::new(),
                None => desk.habits(),
            };
            if !moved.iter().all(|it| habits.contains(it)) || desk.look()?.name() != source.name() {
                return Ok(Err(Change::Files(moved)));
            }
            if before.is_some() {
                desk.remember_habits(moved);
            }
        }
        if is_final && !saved.is_empty() {
            // But nobody finds this answer later, and no engine was wrong because of it.
            let files = some_of(&saved);
            say(&format!("   Changed meanwhile, and nobody knows whether stock Rust read it before or after: {files}"));
            return Ok(Ok(verdict));
        }
        Ok(Ok(write_down(desk, source, &with_what_is_left(verdict, subject, left), &flipped)?))
    }

    /// Does something until Cargo writes other versions in its lock file, and then there is nothing. Cargo chooses them
    /// before it compiles, so whatever comes later is about another source, and nobody would believe it.
    fn while_versions_stay<T>(
        &self,
        say: &mut dyn FnMut(&str),
        work: impl FnOnce(&Asker, &mut dyn FnMut(&str)) -> Result<T, Trouble>,
    ) -> Result<Option<T>, Trouble> {
        let (dir, root) = (self.desk.dir(), self.desk.root());
        let versions = || -> Vec<_> {
            let above = dir.ancestors().take_while(|it| it.starts_with(root));
            above.map(|it| fs::read(it.join(LOCK)).ok()).collect()
        };
        let (before, are_others) = (versions(), &AtomicBool::new(false));
        let is_stopped = |stop: &AtomicBool| stop.load(Ordering::Relaxed);
        let is_over = || is_stopped(self.stop) || is_stopped(are_others);
        let done = until(LOOK, is_over, |stop| {
            let mut are_chosen = false;
            let mut say = |line: &str| {
                let is_later = |it: &&str| line.starts_with(it);
                if !are_chosen && ["   Compiling ", "    Checking ", "    Finished "].iter().any(is_later) {
                    are_chosen = true;
                    are_others.store(versions() != before, Ordering::Relaxed);
                    // Whoever hears this line may start the tests.
                    while is_stopped(are_others) && !is_stopped(stop) {
                        thread::sleep(Duration::from_millis(1));
                    }
                }
                say(line);
            };
            work(&Asker { stop, ..*self }, &mut say)
        });
        match done {
            Err(Trouble::Stopped) if !is_stopped(self.stop) => Ok(None),
            done => done.map(Some),
        }
    }

    /// Says again what is known already, if that is enough of an answer.
    fn reuse(
        &self,
        ask: &Ask,
        source: &Source,
        subject: &Subject,
        name: &str,
        say: &mut dyn FnMut(&str),
    ) -> Result<Option<Verdict>, Trouble> {
        let Some(known) = self.desk.book.ask(subject, self.desk.root()).map_err(text)? else { return Ok(None) };
        let Some(printed) = self.what_to_repeat(ask, source, &known, name)? else { return Ok(None) };
        let ago = ago(now().since(known.answered_at()));
        say(&format!("      Reused the answer from {ago}, about this same source"));
        printed.iter().for_each(|line| say(line));
        self.tell(source, known, name, say).map(Some)
    }

    /// What there is to print with a verdict that is known already. Nothing if that is not enough of an answer.
    fn what_to_repeat(
        &self,
        ask: &Ask,
        source: &Source,
        known: &Verdict,
        name: &str,
    ) -> Result<Option<Vec<String>>, Trouble> {
        // Whoever chose an engine does not want to know what another one said, unless it was stock Rust.
        let is_theirs = || ask.engine.is_none() || ask.engine.as_deref() == who_answered(known);
        // It is there only if nobody has read it.
        let printed = || self.desk.answers.read(name, known).map_err(text);
        Ok(match known.word() {
            _ if self.is_ahead => Some(Vec::new()),
            _ if ask.again || wants_programs(ask) => None,
            // An engine finds out what each test reads, wherever that is.
            _ if !source.is_whole() => None,
            _ if wants_words(ask) => printed()?,
            // Cargo repeats what the compiler warns about, and here that is what people want to read.
            Word::ConfirmedPass if ask.action != Action::Test && known.last().warnings > 0 => printed()?,
            Word::ConfirmedPass => Some(Vec::new()),
            Word::ProvisionalPass if is_theirs() => Some(Vec::new()),
            // Whoever sees a failure wants to read it too.
            _ => printed()?,
        })
    }

    /// What there is to say, and which tests have changed their mind. If nobody has asked it yet and it may leave some
    /// tests out, it says so.
    fn answer(
        &self,
        ask: &Ask,
        source: &Source,
        subject: &Subject,
        who: &Present,
        known: Option<&Verdict>,
        say: &mut dyn FnMut(&str),
    ) -> Result<(Verdict, Vec<TestName>), Trouble> {
        let (verdict, flipped) = self.ask_them(ask, source, subject, who, known, say)?;
        let is_unasked =
            self.is_ahead && known.is_none_or(Verdict::is_unasked) && may_leave_some_out(self.desk, &subject.command);
        Ok((if is_unasked { verdict.unasked() } else { verdict }, flipped))
    }

    /// Asks an engine, and stock Rust too if the engine cannot tell or if it said something else before.
    fn ask_them(
        &self,
        ask: &Ask,
        source: &Source,
        subject: &Subject,
        who: &Present,
        known: Option<&Verdict>,
        say: &mut dyn FnMut(&str),
    ) -> Result<(Verdict, Vec<TestName>), Trouble> {
        let asking = self.asking(source, subject, ask.again || wants_words(ask), &who.pinned)?;
        let engine = choose(self.desk, ask, &who.others)?;
        let verdict = asking.first(engine, self.engines, say)?;
        // That it passes here is no news, so it does not make anybody forget that stock Rust has seen it fail. Unless
        // nobody can tell whether it would fail there now.
        let passes = engine != STOCK && verdict.last().outcome == Outcome::Passed;
        if let Some(known) = known.filter(|it| passes && source.is_whole() && it.only_fails_in_copy()) {
            return Ok((known.clone(), Vec::new()));
        }
        let said = known.and_then(Verdict::stock).map(|it| &it.outcome);
        if engine == STOCK || !is_open(&verdict) && said.is_none_or(|it| *it == verdict.last().outcome) {
            return Ok((verdict, Vec::new()));
        }
        let why = match &verdict.last().outcome {
            Outcome::Unanswered(why) => format!("cannot tell: {why}"),
            _ => "says something else now".into(),
        };
        say(&format!("     Asking stock Rust, because {engine} {why}"));
        asking.second(&verdict, self.engines, say)
    }

    /// What an engine says if somebody asks the same here again. That is not an answer for anybody.
    pub fn once_more(
        &self,
        source: &Source,
        subject: &Subject,
        engine: &str,
        say: &mut dyn FnMut(&str),
    ) -> Result<Answer, Trouble> {
        // Only what stock Rust says needs its version.
        self.asking(source, subject, false, "")?.one(engine, self.engines, say)
    }

    fn asking<'a>(
        &'a self,
        source: &'a Source,
        subject: &'a Subject,
        again: bool,
        pinned: &'a str,
    ) -> Result<Asking<'a>, String> {
        let question = question(&subject.command, self.desk.root())?;
        let question = Question { again, color: self.color, around: self.desk.around(source), ..question };
        let priority = if self.is_ahead { Priority::Awaited } else { Priority::Answer };
        let question = share(question, &source.environment, priority)?;
        Ok(Asking { desk: self.desk, snapshot: &source.snapshot, subject, question, priority, pinned, stop: self.stop })
    }

    /// Somebody is going to read this answer, unless nobody has asked yet. Gives it as it counts from then on.
    fn tell(
        &self,
        source: &Source,
        verdict: Verdict,
        name: &str,
        say: &mut dyn FnMut(&str),
    ) -> Result<Verdict, Trouble> {
        if self.is_ahead {
            return Ok(verdict);
        }
        self.desk.answers.forget(name).map_err(text)?;
        if let Err(error) = self.desk.has_answered(source) {
            say(&format!("warning: in another terminal nobody will hear what is not the same there: {error}"));
        }
        let verdict = self.desk.book.asked(verdict).map_err(text)?;
        take_note(self.desk, source, &verdict, say);
        Ok(verdict)
    }
}

/// Those who may answer first, by name. Stock Rust is always the first of the list.
fn candidates<'a>(ask: &'a Ask, engines: &'a Engines) -> Result<Vec<&'a str>, Trouble> {
    match &ask.engine {
        Some(name) => {
            engines.named(name).map_err(Trouble::Wrong)?;
            Ok([STOCK].into_iter().chain((name != STOCK).then_some(name.as_str())).collect())
        }
        None if ask.action == Action::Test => Ok(engines.names().collect()),
        // Without tests to run there is little to gain, and this way the answer is final.
        None => Ok(vec![STOCK]),
    }
}

/// What an engine says that it is, by its name here.
type Introduced<'a> = Result<(&'a str, Description), String>;

/// Who is here to answer.
struct Present<'a> {
    /// The version of stock Rust.
    pinned: String,
    others: Vec<Introduced<'a>>,
}

/// Asks them who they are, all at once. If stock Rust is not here, whatever another one says would never be confirmed.
fn describe<'a>(desk: &Desk, engines: &'a Engines, names: &[&'a str]) -> Result<Present<'a>, Trouble> {
    let dir = &desk.dir();
    let mut asked = thread::scope(|scope| {
        let ask = |name: &'a str| scope.spawn(move || Ok((name, engines.named(name)?.describe(dir)?)));
        let asked: Vec<_> = names.iter().map(|name| ask(name)).collect();
        let answers = asked.into_iter().map(|it| it.join().unwrap_or_else(|_| Err("it failed".into())));
        answers.collect::<Vec<Introduced>>()
    });
    let (_, stock) = asked.remove(0).map_err(Trouble::NotHere)?;
    Ok(Present { pinned: stock.version, others: asked })
}

/// Whoever has earned the most trust in this repository. If nobody can be trusted now, stock Rust.
fn choose<'a>(desk: &Desk, ask: &Ask, others: &[Introduced<'a>]) -> Result<&'a str, Trouble> {
    if ask.engine.is_some() {
        // If somebody wants this one, what was wrong before does not matter: it will be confirmed too.
        return match others.last() {
            None => Ok(STOCK),
            Some(it) => it.as_ref().map(|it| it.0).map_err(|why| Trouble::Wrong(why.clone())),
        };
    }
    let able: Vec<_> = others.iter().flatten().filter(|it| it.1.runs_tests).collect();
    let candidates: Vec<_> = able.iter().map(|it| candidate(desk, &it.1)).collect();
    let best = desk.ledger.choose(&candidates).map_err(|error| error.to_string())?;
    let best = best.and_then(|best| candidates.iter().position(|it| it == best));
    Ok(best.map_or(STOCK, |it| able[it].0))
}

/// The name of an engine in the ledger, for this repository.
pub fn candidate(desk: &Desk, who: &Description) -> Candidate {
    Candidate { engine: who.engine.clone(), version: who.version.clone(), repository: desk.repository.clone() }
}

/// Whether somebody wants what is built, and not only to know that it can be. Another worktree may have the answer, and
/// what it built is there.
fn wants_programs(ask: &Ask) -> bool {
    ask.action == Action::Build || options::has(&ask.args, "--no-run")
}

/// Whether somebody wants to read what the tests print, also if they pass. Agents often ask the same twice, and look
/// for something else in it the second time.
fn wants_words(ask: &Ask) -> bool {
    const SAY_MORE: [&str; 5] = ["--nocapture", "--no-capture", "--show-output", "--list", "--help"];
    options::of_programs(&ask.args).iter().any(|it| SAY_MORE.iter().any(|name| it.has(name)))
}

/// An answer to what was `asked`, now that we know what the tests have `left`. An engine thinks the same with that,
/// until stock Rust says something. What stock Rust says is only about what was there all the time.
fn with_what_is_left(verdict: Verdict, asked: &Subject, left: Option<Digest>) -> Verdict {
    if verdict.subject() != asked {
        // They knew it from before.
        return verdict;
    }
    let left = if verdict.stock().is_some() { throughout(asked.left, left) } else { left };
    verdict.with_left(left)
}

/// Whether somebody could commit after this command although it may not be about every package. If Cargo does not say
/// which ones there are, it may not.
pub fn may_leave_some_out(desk: &Desk, command: &Command) -> bool {
    let args: Vec<_> = command.args.iter().map(OsString::from).collect();
    let takes_all = || Cargo::takes_all(&desk.root().join(&command.dir), &args).ok();
    command.runs_every_test() && command.is_about_all().or_else(takes_all) != Some(true)
}

/// Whether nobody knows, though stock Rust might.
fn is_open(verdict: &Verdict) -> bool {
    verdict.word() == Word::Unanswered && is_waiting(verdict)
}

/// The name of the engine that answered first.
fn who_answered(verdict: &Verdict) -> Option<&str> {
    verdict.engine().and_then(|it| it.engine.as_ref()).map(|it| it.engine.as_str())
}

/// One question, asked here and now.
struct Asking<'a> {
    desk: &'a Desk,
    snapshot: &'a Snapshot,
    subject: &'a Subject,
    question: Question,
    priority: Priority,
    /// The version of stock Rust, as it said before anybody ran anything.
    pinned: &'a str,
    stop: &'a AtomicBool,
}

impl Asking<'_> {
    fn first(&self, name: &str, engines: &Engines, say: &mut dyn FnMut(&str)) -> Result<Verdict, Trouble> {
        let answer = self.one(name, engines, say)?;
        if name == STOCK {
            return Ok(Verdict::by_stock(self.stock(answer)?, now()));
        }
        Ok(Verdict::answered(self.subject.clone(), answer, now()))
    }

    /// What the engine with this name says. Each one has a directory of its own to build in, except stock Cargo
    /// if nobody else builds in that of the project.
    fn one(&self, name: &str, engines: &Engines, say: &mut dyn FnMut(&str)) -> Result<Answer, Trouble> {
        let engine = engines.named(name)?;
        if name == STOCK {
            let (places, counts) = thread::scope(|scope| {
                let counts = scope.spawn(|| ForStock::of(self.desk, &self.question, self.snapshot));
                (place::of_stock(self.desk, &self.question), counts.join())
            });
            let (built, apart) = places?;
            if let Some(build) = built {
                let counts = counts.map_err(|_| "looking at what counts in the source failed".to_owned())??;
                counts.forget_older(&build, self.stop, say)?;
            }
            let question = Question { target_dir: apart.as_deref().map(Path::to_owned), ..self.question.clone() };
            return self.run(engine, &question, say);
        }
        let place = place::find(self.desk, name)?;
        place::fits(self.desk, &self.question, &place, self.snapshot, self.stop, say)?;
        let question = Question { target_dir: Some(place.to_path_buf()), ..self.question.clone() };
        match name {
            Quick::NAME => self.quick(engine, question, &place, say),
            _ => {
                // It may be a Cargo too. In a directory of its own there is nobody to ask, so nothing to remember.
                let (packages, older) = (self.snapshot.packages(), self.snapshot.older());
                let ignored = self.snapshot.older_ignored().map_err(|error| error.to_string())?.into_iter();
                date_metadata(&place);
                forget_older(&question.root, &profiles(&place), packages, older, ignored, None);
                self.run(engine, &question, say)
            }
        }
    }

    /// Asks our own engine. It builds in this directory, which nobody else uses, and there it takes for granted that
    /// most edits change nothing for the crates above. If that does not work, it builds again without it.
    fn quick(
        &self,
        engine: &dyn Engine,
        question: Question,
        place: &Path,
        say: &mut dyn FnMut(&str),
    ) -> Result<Answer, Trouble> {
        let seen = place.join("relink");
        let question = relink(Question { doubtful: self.desk.doubtful().map_err(text)?, ..question }, &seen);
        // What may be our fault waits until we know, and so does whatever comes after it.
        let mut held = Vec::new();
        let answer = self.run(engine, &question, &mut |line| {
            if held.is_empty() && !may_be_because_of_relinking(line) { say(line) } else { held.push(line.to_owned()) }
        })?;
        if !held.is_empty() && undo_relinks(&seen).map_err(text)? {
            say("    Building again, because the edits did change something for the crates above");
            return self.run(engine, &question, say);
        }
        held.iter().for_each(|line| say(line));
        Ok(answer)
    }

    /// What stock Rust says about the first answer, and the tests that changed their mind.
    fn second(
        &self,
        first: &Verdict,
        engines: &Engines,
        say: &mut dyn FnMut(&str),
    ) -> Result<(Verdict, Vec<TestName>), Trouble> {
        let stock = self.stock(self.one(STOCK, engines, say)?)?;
        let known = self.desk.flaky.known(now()).map_err(|error| error.to_string())?;
        match judge(first, &stock, &[], &known, now()) {
            Ok(Ruling::Settled { verdict, flipped }) => Ok((verdict, flipped)),
            // One run of each proves nothing against an engine. For whoever asked, stock Rust is what counts.
            _ => Ok((Verdict::by_stock(stock, now()), Vec::new())),
        }
    }

    fn run(&self, engine: &dyn Engine, question: &Question, say: &mut dyn FnMut(&str)) -> Result<Answer, Trouble> {
        let answer = sharing::ask(engine, question, self.priority, &self.desk.home, self.stop, say);
        if self.stop.load(Ordering::Relaxed) { Err(Trouble::Stopped) } else { Ok(answer) }
    }

    fn stock(&self, answer: Answer) -> Result<Stock, Trouble> {
        Stock::new(self.subject.clone(), answer, self.pinned).map_err(|error| Trouble::NotHere(error.to_string()))
    }
}

/// Writes down what somebody was told, and sends for somebody to confirm it if nobody has.
fn take_note(desk: &Desk, source: &Source, verdict: &Verdict, say: &mut dyn FnMut(&str)) {
    if let Err(error) = try_to_take_note(desk, source, verdict) {
        say(&format!("warning: nobody will confirm this: {error}"));
    }
}

fn try_to_take_note(desk: &Desk, source: &Source, verdict: &Verdict) -> Result<(), String> {
    let snapshot = source.name();
    let add = |event| desk.diary.add(&Line::new(source.tools(), event)).map_err(text);
    match (verdict.word(), verdict.engine().and_then(|it| it.engine.as_ref())) {
        (Word::ProvisionalPass | Word::ProvisionalFail, Some(who)) => {
            let every = desk.ledger.trust(&candidate(desk, who)).map_err(text)?.confirm_every();
            add(Event::Answered { snapshot, risky: is_risky_edit(desk, source)?, every })?;
            confirmer::send_for(desk, &desk.dir(), &source.tools()).map_err(text)
        }
        // Only tests: whoever checks has not said that it works.
        (Word::ConfirmedPass | Word::ConfirmedFail | Word::Contradicted, _) if verdict.subject().command.is_test() => {
            if desk.known(source)?.iter().any(is_waiting) {
                Ok(())
            } else {
                add(Event::Settled { snapshot })
            }
        }
        _ => Ok(()),
    }
}

/// Whether what changed since stock Rust had the last word is of the kind where engines are often wrong.
fn is_risky_edit(desk: &Desk, source: &Source) -> Result<bool, String> {
    let lines = desk.diary.read().map_err(|error| error.to_string())?;
    let settled = lines.iter().rev().find(|it| matches!(it.event, Event::Settled { .. }));
    let Some(settled) = settled else { return Ok(true) };
    let changed = source.snapshot.changed_after(settled.at.into());
    Ok(changed.iter().any(|it| is_risky(it, &fs::read_to_string(desk.root().join(it)).unwrap_or_default())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk;

    /// The diary goes by sources, and not by commands.
    #[test]
    fn a_source_is_not_settled_while_something_else_about_it_waits() {
        let (desk, _project, _home) = desk::of_a_new_project();
        let source = desk.look().unwrap();
        let about = |test: &str| desk.subject(&source, Action::Test, &[OsString::from(test)]).unwrap();
        let answer = Answer { outcome: Outcome::Passed, ..nobody(String::new()) };
        let confirmed = Verdict::by_stock(Stock::new(about("one"), answer, "1").unwrap(), now());
        let is_settled = || {
            try_to_take_note(&desk, &source, &confirmed).unwrap();
            desk.diary.read().unwrap().iter().any(|it| matches!(it.event, Event::Settled { .. }))
        };
        let waits = Verdict::answered(about("two"), nobody("it cannot tell".into()), now());
        desk.book.record(&waits, desk.root()).unwrap();
        assert!(!is_settled(), "nobody would confirm the other one");
        let known = Answer { exit_code: Some(101), ..nobody("no such option".into()) };
        desk.book.record_anew(&Verdict::answered(about("two"), known, now()), desk.root()).unwrap();
        assert!(is_settled());
    }

    #[test]
    fn an_edit_where_engines_are_often_wrong_is_confirmed_sooner() {
        let (desk, project, _home) = desk::of_a_new_project();
        let edit = |text: &str| {
            thread::sleep(LOOK);
            project.write("leaf/src/lib.rs", text);
            let source = desk.look().unwrap();
            let is_risky = is_risky_edit(&desk, &source).unwrap();
            thread::sleep(LOOK);
            desk.diary.add(&Line::new(source.tools(), Event::Settled { snapshot: source.name() })).unwrap();
            is_risky
        };
        assert!(edit("pub fn one() {}"), "stock Rust has not said anything yet");
        assert!(!edit("pub fn two() {}"));
        assert!(edit("pub unsafe fn three() {}"));
    }
}
