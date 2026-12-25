//! Why things happened as they did: who answered, what did not run, what was compared, and what stock Rust is
//! doing about it.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt;

use chispa_engine::{Answer, Outcome};
use chispa_verdict::ledger::Trust;
use chispa_verdict::policy::{Decision, Event};
use chispa_verdict::time::Time;
use chispa_verdict::verdict::{Command, Digest, Verdict, Word};
use serde::Serialize;

use crate::ask::candidate;
use crate::desk::{Desk, now};
use crate::diary::{Line, decide, is_open};
use crate::guard::{Unconfirmed, unconfirmed};
use crate::show::{ago, capital};

/// All that can be said about the source as it is now.
#[derive(Debug, Serialize)]
pub struct Explanation {
    schema: u32,
    /// Why there are no answers, if there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<String>,
    /// What was asked about it, the newest first.
    answers: Vec<Reasons>,
    /// What stock Rust is doing about it.
    confirmation: String,
    /// The commits of this repository that went past the guard, the newest first.
    unconfirmed_commits: Vec<Unconfirmed>,
    #[serde(skip)]
    now: Time,
}

#[derive(Debug, Serialize)]
struct Reasons {
    command: Command,
    verdict: Word,
    /// In sentences.
    because: Vec<String>,
}

/// Explains what is known about the source as it is now.
pub fn explain(desk: &Desk) -> Result<Explanation, String> {
    let text = |error: std::io::Error| error.to_string();
    let (source, now) = (desk.look_back()?, now());
    let mut known = desk.known(&source)?;
    known.sort_by_key(|it| Reverse(it.answered_at()));
    let why = known.is_empty().then(|| desk.why_unknown(&source));
    let trust = |verdict: &Verdict| match verdict.engine().and_then(|it| it.engine.as_ref()) {
        Some(who) => desk.ledger.trust(&candidate(desk, who)).map(Some).map_err(text),
        None => Ok(None),
    };
    let answers = known.iter().map(|it| Ok(reasons(it, trust(it)?, now))).collect::<Result<_, String>>()?;
    let confirmation = confirmation(&desk.diary.read().map_err(text)?, &source.tools(), now);
    let mut unconfirmed_commits = unconfirmed(desk)?;
    unconfirmed_commits.reverse();
    Ok(Explanation { schema: 1, why, answers, confirmation, unconfirmed_commits, now })
}

fn reasons(verdict: &Verdict, trust: Option<Trust>, now: Time) -> Reasons {
    let mut because = Vec::new();
    let answered = ago(now.since(verdict.answered_at()));
    if let Some(engine) = verdict.engine() {
        because.push(first(engine, &answered, trust));
        because.extend(engine.note.as_ref().map(|it| format!("{it}.")));
        because.extend(reused(engine));
    }
    if let Some(stock) = verdict.stock() {
        let answered = verdict.settled_at().map_or(answered, |it| ago(now.since(it)));
        because.push(format!("Stock Rust answered {answered}, with {}.", spent(stock)));
        because.extend(verdict.comparison().map(|_| match verdict.why() {
            None => "Both say the same about the same tests.".into(),
            Some(why) => format!("They were compared: {why}."),
        }));
    }
    let changes = |it| format!("{it} changes its mind on this source, so it says nothing about the engine.");
    because.extend(verdict.unstable().iter().map(changes));
    Reasons { command: verdict.subject().command.clone(), verdict: verdict.word(), because }
}

/// What whoever was asked first said. That they cannot tell is not an answer, and nobody has compared it.
fn first(answer: &Answer, answered: &str, trust: Option<Trust>) -> String {
    let name = answer.engine.as_ref().map(|it| it.engine.as_str());
    match (&answer.outcome, name) {
        (Outcome::Unanswered(why), Some(name)) => format!("{name} cannot tell: {why}. That took {}.", spent(answer)),
        (Outcome::Unanswered(why), None) => format!("No engine answered: {why}."),
        (_, name) => {
            format!("{} answered {answered}, with {}. {}", name.unwrap_or("nobody"), spent(answer), record(trust))
        }
    }
}

fn spent(answer: &Answer) -> String {
    format!("{:.1} s of processor", answer.cpu_seconds)
}

/// What an engine has earned, which is why it was chosen.
fn record(trust: Option<Trust>) -> String {
    match trust.unwrap_or_default() {
        Trust { compared: 0, .. } => "Nobody has compared it with stock Rust here yet.".into(),
        Trust { compared, contradicted, .. } => {
            format!("It has been right {} times of {compared} here.", compared - contradicted)
        }
    }
}

/// What did not run, by program.
fn reused(answer: &Answer) -> Option<String> {
    let mut programs = BTreeMap::<&str, usize>::new();
    for test in answer.tests.iter().filter(|it| it.cached) {
        *programs.entry(test.program.as_deref().unwrap_or("some program")).or_default() += 1;
    }
    let list: Vec<_> = programs.iter().map(|(program, tests)| format!("{program} ({tests})")).collect();
    let why = "These tests did not run again, because nothing that they can reach has changed since they passed";
    (!list.is_empty()).then(|| format!("{why}: {}.", list.join(", ")))
}

/// What stock Rust is doing about what was asked with these tools.
fn confirmation(lines: &[Line], tools: &Digest, now: Time) -> String {
    let ours = || lines.iter().rev().filter(|it| it.tools == *tools);
    if is_open(lines, tools)
        && let Some((start, expected)) = ours().find_map(|it| match it.event {
            Event::Started { expected, .. } => Some((it.at, expected)),
            _ => None,
        })
    {
        let last = expected.map(|it| format!(" The last time it took {:.0} seconds.", it.as_secs_f64().ceil()));
        return format!("Stock Rust started {}.{}", ago(now.since(start)), last.unwrap_or_default());
    }
    let failure = ours().next().and_then(|it| it.why.as_deref());
    let failure = failure.map(|why| format!(" The last time it could not: {why}.")).unwrap_or_default();
    // After it ended somebody else can have written a line.
    let changed =
        ours().take_while(|it| !matches!(it.event, Event::Started { .. })).find_map(|it| it.changed.as_deref());
    let changed = changed.map(|report| {
        format!(" The last time it changed its mind when it began from nothing. What happened: {report}")
    });
    let next = match decide(lines, tools, now) {
        Decision::Confirm(_, why) => format!("Stock Rust goes next, because {why}."),
        Decision::Wait(Some(when)) => {
            let seconds = when.since(now).as_secs_f64().ceil();
            format!("Stock Rust starts in {seconds} seconds if nothing changes. `chispa wait` does not wait for that.")
        }
        Decision::Wait(None) | Decision::Stop => "Nothing is waiting for stock Rust.".into(),
    };
    next + &failure + &changed.unwrap_or_default()
}

/// How a command went, as a sentence about it.
fn in_words(word: Word) -> &'static str {
    match word {
        Word::ProvisionalPass => "passed, and stock Rust has not confirmed it yet",
        Word::ProvisionalFail => "failed, and stock Rust has not confirmed it yet",
        Word::ConfirmedPass => "passed, and stock Rust says so",
        Word::ConfirmedFail => "failed, and stock Rust says so",
        Word::Contradicted => "had a wrong answer at first, and stock Rust says something else",
        Word::Superseded => "is about a source that has changed since then",
        Word::Unanswered => "has no answer",
    }
}

impl fmt::Display for Explanation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(why) = &self.why {
            writeln!(f, "{}.", capital(why))?;
        }
        for Reasons { command, verdict, because } in &self.answers {
            writeln!(f, "`{command}` {}", in_words(*verdict))?;
            because.iter().try_for_each(|it| writeln!(f, "    {it}"))?;
        }
        f.write_str(&self.confirmation)?;
        if !self.unconfirmed_commits.is_empty() {
            f.write_str("\nThese commits went in before stock Rust had confirmed them:")?;
        }
        let when = |it: &Unconfirmed| ago(self.now.since(it.at));
        self.unconfirmed_commits.iter().try_for_each(|it| write!(f, "\n    {} {}", it.commit, when(it)))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn digest(digit: &str) -> Digest {
        digit.repeat(64).parse().unwrap()
    }

    fn said(events: &[(u64, Event, Option<&str>)], now: u64) -> String {
        let at = |seconds| Time::default() + Duration::from_secs(seconds);
        let line = |(seconds, event, why): &(u64, Event, Option<&str>)| Line {
            at: at(*seconds),
            why: why.map(Into::into),
            ..Line::new(digest("a"), *event)
        };
        confirmation(&events.iter().map(line).collect::<Vec<_>>(), &digest("a"), at(now))
    }

    #[test]
    fn it_says_what_stock_rust_is_doing() {
        let snapshot = digest("1");
        let answered = |every| (0, Event::Answered { snapshot, risky: false, every }, None);
        let started = |expected| (1, Event::Started { snapshot, expected }, None);
        assert_eq!(said(&[], 0), "Nothing is waiting for stock Rust.");
        assert!(said(&[answered(1)], 1).contains("has not earned trust"));
        assert!(said(&[answered(3)], 1).starts_with("Stock Rust starts in 29 seconds"), "{}", said(&[answered(3)], 1));
        let running = [answered(1), started(Some(Duration::from_millis(6500)))];
        assert_eq!(said(&running, 21), "Stock Rust started 20 seconds ago. The last time it took 7 seconds.");
        let failed = [answered(1), started(None), (2, Event::Failed, Some("no disk"))];
        assert!(said(&failed, 3).ends_with("The last time it could not: no disk."), "{}", said(&failed, 3));
    }

    #[test]
    fn it_says_for_how_long_we_know_that_stock_rust_has_changed_its_mind() {
        let tools = digest("a");
        let settled = Line::new(tools, Event::Settled { snapshot: digest("1") });
        let changed = Line { changed: Some("/reports/1.stock.txt".into()), ..settled.clone() };
        let started = Line::new(tools, Event::Started { snapshot: digest("2"), expected: None });
        let said = |lines: &[&Line]| confirmation(&lines.iter().copied().cloned().collect::<Vec<_>>(), &tools, now());
        let news = "Nothing is waiting for stock Rust. The last time it changed its mind when it began from nothing. \
                    What happened: /reports/1.stock.txt";
        assert_eq!(said(&[&started, &changed]), news);
        assert_eq!(said(&[&started, &changed, &settled]), news, "whoever was behind has seen that it is over");
        assert_eq!(said(&[&started, &changed, &started, &settled]), "Nothing is waiting for stock Rust.");
    }
}
