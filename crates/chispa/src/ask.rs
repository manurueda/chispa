//! Answers a question about the source as it is now.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{fs, io, thread};

use chispa_cache::undo_relinks;
use chispa_engine::{Action, Answer, Description, Engine, Outcome, Question, Quick};
use chispa_permits::Priority;
use chispa_process::until;
use chispa_verdict::compare::TestName;
use chispa_verdict::ledger::Candidate;
use chispa_verdict::policy::{Event, is_risky};
use chispa_verdict::trial::{Ruling, judge};
use chispa_verdict::verdict::{Stock, Subject, Verdict, Word};

use crate::ahead;
use crate::answers::{self, Turn};
use crate::cli::Ask;
use crate::confirm::{is_waiting, write_down};
use crate::confirmer;
use crate::desk::{Desk, Source, nobody, now, question};
use crate::diary::Line;
use crate::engines::{Engines, STOCK};
use crate::place;
use crate::sharing::{self, may_be_because_of_relinking, relink, share};
use crate::show::{ago, some_of};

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
        let mut moved_before = None::<Vec<PathBuf>>;
        loop {
            // Everything that takes a moment, at the same time.
            let (source, who) = thread::scope(|scope| {
                let who = scope.spawn(|| describe(desk, self.engines, &who));
                (desk.look(), who.join())
            });
            let (source, who) = (source?, who.map_err(|_| "asking the engines who they are failed".to_owned())??);
            let subject = desk.subject(&source, ask.action, &ask.args)?;
            let name = answers::name(&subject, ask.engine.as_deref(), self.color);
            if !self.is_ahead {
                ahead::asked(desk, &name, self.color).map_err(text)?;
            }
            let known = desk.book.ask(&subject, desk.root()).map_err(text)?;
            let known = known.as_ref();
            if let Some((verdict, printed)) = known.map(|it| self.reuse(ask, it, &name)).transpose()?.flatten() {
                let ago = ago(now().since(verdict.answered_at()));
                say(&format!("      Reused the answer from {ago}, about this same source"));
                printed.iter().for_each(|line| say(line));
                self.tell(&source, verdict, &name, say)?;
                return Ok((source, verdict.clone()));
            }

            let (answer, pen, saved) = match desk.answers.take_turn(&name, self.stop, say).map_err(text)? {
                Turn::Stopped => return Err(Trouble::Stopped),
                Turn::Theirs => (None, None, Vec::new()),
                Turn::Ours(mut pen) => {
                    let say = &mut |line: &str| {
                        pen.say(line);
                        say(line);
                    };
                    let answer =
                        self.while_versions_stay(say, |it, say| it.answer(ask, &source, &subject, &who, known, say))?;
                    (answer, Some(pen), desk.leave(&source)?)
                }
            };

            let mut moved = source.snapshot.changed_since().map_err(|error| error.to_string())?;
            // Of what Git ignores, a server may write in another file each time, and that is no reason not to answer.
            if moved_before.is_none() {
                moved.extend(saved);
            }
            let has_other_versions = answer.is_none() && pen.is_some();
            if has_other_versions && moved.is_empty() {
                // Git ignores it.
                moved.push(LOCK.into());
            }
            // Tests that write next to the source, and always the same, change nothing that matters.
            let is_habit = moved_before.as_ref().is_some_and(|it| moved.iter().all(|path| it.contains(path)));
            let is_habit = is_habit && !has_other_versions;
            if moved.is_empty() || is_habit && desk.look()?.name() == source.name() {
                let verdict = match answer {
                    Some((verdict, flipped)) => write_down(desk, &verdict, &flipped)?,
                    None => {
                        let theirs = desk.book.ask(&subject, desk.root()).map_err(text)?;
                        theirs.ok_or_else(|| "somebody else answered it, and that is not in the book".to_owned())?
                    }
                };
                if let Some(pen) = pen {
                    pen.end(&verdict);
                }
                self.tell(&source, &verdict, &name, say)?;
                return Ok((source, verdict));
            }
            if moved_before.is_some() {
                let why = format!("the source changes while this runs: {}", some_of(&moved));
                return Ok((source, Verdict::answered(subject, nobody(why), now())));
            }
            say(&format!("   Starting again, because the source changed meanwhile: {}", some_of(&moved)));
            moved_before = Some(moved);
        }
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

    /// The verdict that is known already, with what there is to print, if that is enough of an answer.
    fn reuse<'v>(
        &self,
        ask: &Ask,
        known: &'v Verdict,
        name: &str,
    ) -> Result<Option<(&'v Verdict, Vec<String>)>, Trouble> {
        // Whoever chose an engine does not want to know what another one said, unless it was stock Rust.
        let is_theirs = || ask.engine.is_none() || ask.engine.as_deref() == who_answered(known);
        let printed = match known.word() {
            _ if self.is_ahead => Some(Vec::new()),
            _ if ask.again || wants_programs(ask) => None,
            // What was printed is there only if nobody has read it.
            _ if wants_words(ask) => self.desk.answers.read(name, known).map_err(text)?,
            // Cargo repeats what the compiler warns about, and here that is what people want to read.
            Word::ConfirmedPass if ask.action != Action::Test && known.last().warnings > 0 => {
                self.desk.answers.read(name, known).map_err(text)?
            }
            Word::ConfirmedPass => Some(Vec::new()),
            Word::ProvisionalPass if is_theirs() => Some(Vec::new()),
            // Whoever sees a failure wants to read it too.
            _ => self.desk.answers.read(name, known).map_err(text)?,
        };
        Ok(printed.map(|it| (known, it)))
    }

    /// Asks an engine, and stock Rust too if the engine cannot tell or if it said something else before. Says which
    /// tests changed their mind.
    fn answer(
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
        // That it passes here is no news, so it does not make anybody forget that stock Rust has seen it fail.
        let passes = engine != STOCK && verdict.last().outcome == Outcome::Passed;
        if let Some(known) = known.filter(|it| passes && it.only_fails_in_copy()) {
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
        source: &Source,
        subject: &'a Subject,
        again: bool,
        pinned: &'a str,
    ) -> Result<Asking<'a>, String> {
        let question = question(&subject.command, self.desk.root())?;
        let question = Question { again, color: self.color, around: self.desk.around(source), ..question };
        let priority = if self.is_ahead { Priority::Awaited } else { Priority::Answer };
        let question = share(question, &source.environment, priority);
        Ok(Asking { desk: self.desk, subject, question, priority, pinned, stop: self.stop })
    }

    /// Somebody is going to read this answer, unless nobody has asked yet.
    fn tell(&self, source: &Source, verdict: &Verdict, name: &str, say: &mut dyn FnMut(&str)) -> Result<(), Trouble> {
        if !self.is_ahead {
            self.desk.answers.forget(name).map_err(text)?;
            take_note(self.desk, source, verdict, say);
        }
        Ok(())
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
    Candidate { engine: who.engine.clone(), version: who.version.clone(), package: desk.repository.clone() }
}

/// Whether somebody wants what is built, and not only to know that it can be. Another worktree may have the answer, and
/// what it built is there.
fn wants_programs(ask: &Ask) -> bool {
    let mut options = ask.args.iter().take_while(|it| *it != "--");
    ask.action == Action::Build || options.any(|it| it == "--no-run")
}

/// Whether somebody wants to read what the tests print, also if they pass. Agents often ask the same twice, and look for
/// something else in it the second time.
fn wants_words(ask: &Ask) -> bool {
    const SAY_MORE: [&str; 6] = ["--nocapture", "--no-capture", "--show-output", "--list", "--help", "-h"];
    ask.args.iter().skip_while(|it| *it != "--").any(|it| SAY_MORE.iter().any(|one| it == one))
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

    /// What the engine with this name says. Each one has a directory of its own to build in, except stock Cargo.
    fn one(&self, name: &str, engines: &Engines, say: &mut dyn FnMut(&str)) -> Result<Answer, Trouble> {
        let engine = engines.named(name)?;
        if name == STOCK {
            return self.run(engine, &self.question, say);
        }
        let place = place::find(self.desk, name)?;
        let question = Question { target_dir: Some(place.to_path_buf()), ..self.question.clone() };
        match name {
            Quick::NAME => self.quick(engine, question, &place, say),
            _ => self.run(engine, &question, say),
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
        let stock = self.stock(self.run(engines.named(STOCK)?, &self.question, say)?)?;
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

fn text(error: io::Error) -> String {
    error.to_string()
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
