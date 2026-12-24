//! The process that looks for a [smaller command](chispa_verdict::smaller) that shows the same contradiction, for the
//! report about it.
//!
//! Whoever finds a contradiction has the copy of the worktree with that source in it, and gives it to this process. So
//! what the person does meanwhile does not matter. It works there after everybody else, and it ends when it has
//! finished, when its time is over, or as soon as somebody wants the copy. What it has found by then is in the report.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use chispa_engine::{Cargo, Outcome};
use chispa_permits::{Permit, Priority, Turn};
use chispa_snapshot::Shadow;
use chispa_verdict::smaller::{Case, Search};
use chispa_verdict::verdict::{Subject, Word};

use crate::behind;
use crate::confirm::{End, There, Work, write_report};
use crate::desk::Desk;
use crate::diary::TheCopy;
use crate::engines::{Engines, STOCK};
use crate::queue::Queue;

/// How long it can take, with what it waits for its turn. A guess. Nobody is waiting for it, and it keeps the machine
/// from resting.
const PATIENCE: Duration = Duration::from_secs(10 * 60);

/// How often it looks whether it has to end.
const LOOK: Duration = Duration::from_millis(50);

/// Leaves somebody behind to look for it, if an engine turned out to be wrong. If it was about several commands, it is
/// for the first one: they are about the same source, and nearly always about the same mistake.
pub fn send_for(desk: &Desk, the_copy: TheCopy, end: &End) -> io::Result<()> {
    let End::Settled(settled) = end else { return Ok(()) };
    let Some(wrong) = settled.iter().find(|it| it.word() == Word::Contradicted) else { return Ok(()) };
    let mut command = behind::giving_way(&std::env::current_exe()?);
    command.arg("_reduce").arg(desk.dir()).arg(serde_json::to_string(wrong.subject())?);
    behind::start(command, the_copy.into(), &desk.diary.log())
}

/// Looks for a smaller command for one contradiction, in the copy that this process got from whoever started it.
pub fn run(desk: &Desk, engines: &Engines, subject: &Subject, stop: &AtomicBool) -> Result<(), String> {
    let Some(_the_copy) = desk.diary.inherit_copy().map_err(text)? else { return Ok(()) };
    let known = desk.book.about(&subject.snapshot, &subject.environment).map_err(text)?;
    let Some(verdict) = known.iter().find(|it| it.subject() == subject) else { return Ok(()) };
    let Some((case, who)) = Case::of(verdict).zip(verdict.engine().and_then(|it| it.engine.as_ref())) else {
        return Ok(());
    };
    let start = Instant::now();
    let is_over = || {
        // If nobody can tell, somebody has taken Chispa away.
        let is_wanted = desk.diary.is_copy_wanted().unwrap_or(true);
        is_wanted || start.elapsed() >= PATIENCE || stop.load(Ordering::Relaxed)
    };
    let search = chispa_process::until(LOOK, is_over, |stop| {
        let work = Work { engines, priority: Priority::Idle, is_in_front: false, silence: PATIENCE, stop };
        look_for(desk, subject, &case, &who.engine, &work)
    })?;
    write_report(desk, verdict, Some(&search))
}

fn look_for(desk: &Desk, about: &Subject, case: &Case, who: &str, work: &Work) -> Result<Search, String> {
    let copy = Shadow::open(&desk.home.copies(), &desk.worktree).map_err(|error| error.to_string())?;
    let around = desk.environment()?;
    let mut say = |_: &str| ();
    let mut there = There::new(desk, &copy, &around, &about.command, work, &mut say);
    let packages = Cargo::packages(copy.root(), &there.dir(&about.command))?;
    let queue = Queue::new(&desk.home.state, chispa_cache::room().map_err(text)?);
    Ok(case.search(&packages, &mut |command| {
        let _turn = wait_for_turn(desk, &queue, work.stop)?;
        let engine = there.ask(who, command).ok()?;
        // Then it does not matter what the other one says.
        let is_silent = matches!(engine.outcome, Outcome::Unanswered(_));
        let is_shown = !is_silent && case.is_shown_by(&engine, &there.ask(STOCK, command).ok()?);
        (!work.stop.load(Ordering::Relaxed)).then_some(is_shown)
    }))
}

/// Waits until this machine has room for one more, behind everybody else. One command at a time, so that the others do
/// not wait for all of them. Returns nothing if it is over.
fn wait_for_turn(desk: &Desk, queue: &Queue, stop: &AtomicBool) -> Option<Permit> {
    let worktree = desk.root().file_name().unwrap_or_default().to_string_lossy();
    let mut turn = queue.ask(&worktree, &desk.repository, Priority::Idle, LOOK).ok()?;
    loop {
        turn = match turn {
            Turn::Now(permit) => return Some(permit),
            Turn::NotYet(waiting) if !stop.load(Ordering::Relaxed) => waiting.wait(LOOK).ok()?,
            Turn::NotYet(_) => return None,
        }
    }
}

fn text(error: io::Error) -> String {
    error.to_string()
}
