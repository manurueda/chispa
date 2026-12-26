//! The process behind. It confirms what was asked in one worktree, when it is worth it, until there is
//! nothing left.
//!
//! The command that somebody typed starts it and does not wait. It learns what happens from the
//! [diary](crate::diary), and the [policy](chispa_verdict::policy) decides.

use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use chispa_permits::{Permit, Priority, Turn};
use chispa_verdict::policy::{Decision, Event, Why};
use chispa_verdict::verdict::Digest;

use crate::behind;
use crate::cleaning::clean;
use crate::confirm::{End, Work, commands, confirm, is_waiting};
use crate::desk::{Desk, Source, now};
use crate::diary::{Line, decide, is_open, last_time};
use crate::engines::Engines;
use crate::place;
use crate::queue::Queue;
use crate::updates;
use crate::voice::text;

/// How often it looks whether something has happened.
const LOOK: Duration = Duration::from_millis(50);

/// What says nothing for so long hangs. Nobody sees it here, and others are waiting for its turn. A guess: on a busy
/// machine a large crate or a slow test may take many minutes.
const SILENCE: Duration = Duration::from_secs(30 * 60);

/// Makes sure that somebody confirms what is asked in this directory with these tools.
pub fn send_for(desk: &Desk, dir: &Path, tools: &Digest) -> io::Result<()> {
    let Some(charge) = desk.diary.take_charge(tools)? else { return Ok(()) };
    // On a busy machine it may take seconds to start, but it is in charge from this moment.
    let mut command = behind::giving_way(&std::env::current_exe()?);
    command.arg("_confirm").arg(dir);
    behind::start(command, charge.into(), &desk.diary.log())
}

/// Confirms until there is nothing left, or until it is the turn of somebody else.
pub fn run(desk: &Desk, engines: &Engines, stop: &AtomicBool) -> Result<(), String> {
    let queue = Queue::new(&desk.home, chispa_cache::room().map_err(text)?);
    let confirmer = Confirmer { desk, engines, stop, queue, tools: desk.look_back()?.tools() };
    let charge = desk.diary.inherit_charge(&confirmer.tools).map_err(text)?;
    let Some(mut charge) = charge else { return Ok(()) };
    while !stop.load(Ordering::Relaxed) {
        let seen = confirmer.read()?;
        // We write how ours end, so this one is of somebody who does it in front, or did and died in the middle.
        if is_open(&seen, &confirmer.tools) {
            if confirmer.is_somebody_in_front() {
                confirmer.wait_for_news(&seen, LOOK)?;
            } else if confirmer.read()? == seen {
                confirmer.add(Event::Stopped, None)?;
            }
            continue;
        }
        match decide(&seen, &confirmer.tools, now()) {
            Decision::Wait(Some(until)) => {
                confirmer.wait_for_news(&seen, until.since(now()))?;
                continue;
            }
            Decision::Confirm(snapshot, why) if confirmer.confirm(&seen, snapshot, why)? => continue,
            // That source is not here any more. Whoever asks about the one that is here sends for somebody.
            Decision::Confirm(..) => {}
            Decision::Wait(None) | Decision::Stop => desk.diary.tidy(&confirmer.tools, &seen).map_err(text)?,
        }
        match desk.diary.leave(charge, &seen).map_err(text)? {
            Some(it) => charge = it,
            None => return clean(desk).and(updates::look(desk.home.of_everybody(), |it| std::env::var_os(it))),
        }
    }
    Ok(())
}

struct Confirmer<'a> {
    desk: &'a Desk,
    engines: &'a Engines,
    stop: &'a AtomicBool,
    queue: Queue,
    tools: Digest,
}

impl Confirmer<'_> {
    /// Confirms one source, or finds out that something else matters more. Says no if that source is not here any more.
    fn confirm(&self, seen: &[Line], snapshot: Digest, why: Why) -> Result<bool, String> {
        if self.is_somebody_in_front() {
            thread::sleep(LOOK);
            return Ok(true);
        }
        let Some(permit) = self.wait_for_turn(snapshot, why)? else { return Ok(true) };
        let source = self.desk.look_back()?;
        self.leave_behind(seen, &source)?;
        if source.name() != snapshot || source.tools() != self.tools {
            return Ok(false);
        }
        // Whoever confirms with other tools may have it, or whoever does it in front.
        let the_copy = self.desk.diary.take_copy(|| !self.is_ours(snapshot)).map_err(text)?;
        let Some(the_copy) = the_copy else { return Ok(true) };
        let waiting: Vec<_> = self.desk.known(&source)?.into_iter().filter(is_waiting).collect();
        if waiting.is_empty() {
            return self.add(Event::Settled { snapshot }, None).map(|()| true);
        }

        let mut output = File::create(self.desk.diary.output()).map_err(text)?;
        // Nobody may be reading it, and it is only for people.
        let mut say = |line: &str| _ = writeln!(output, "{line}");
        for verdict in &waiting {
            say(&format!("Confirming `{}` because {why}", verdict.subject().command));
        }
        let commands = commands(&waiting);
        // Whoever answered went by what Cargo had said before, because somebody was waiting. Here nobody is.
        let dirs: BTreeSet<_> = commands.iter().map(|it| self.desk.root().join(&it.dir)).collect();
        dirs.iter().for_each(|it| _ = place::ask_again(self.desk, it));
        let end = self.while_it_matters(snapshot, last_time(seen, &self.tools, &commands), |stop| {
            let work =
                Work { engines: self.engines, priority: urgency(why), is_in_front: false, silence: SILENCE, stop };
            confirm(self.desk, &the_copy, &source, waiting, &work, &mut say)
        });
        let is_done = matches!(end, Ok(End::Settled(_)));
        self.queue.learn(&permit, &self.desk.repository, chispa_process::largest_child(), is_done);
        end.map(|_| true)
    }

    /// Waits until this machine has room for one more confirmation. Returns nothing if something else matters more.
    fn wait_for_turn(&self, snapshot: Digest, why: Why) -> Result<Option<Permit>, String> {
        let worktree = self.desk.root().file_name().unwrap_or_default().to_string_lossy();
        let ask = |priority| self.queue.ask(&worktree, &self.desk.repository, priority, LOOK).map_err(text);
        let mut priority = urgency(why);
        let mut turn = ask(priority)?;
        loop {
            let waiting = match turn {
                Turn::Now(permit) => return Ok(Some(permit)),
                Turn::NotYet(waiting) => waiting,
            };
            match decide(&self.read()?, &self.tools, now()) {
                _ if self.stop.load(Ordering::Relaxed) || self.is_somebody_in_front() => return Ok(None),
                Decision::Confirm(same, why) if same == snapshot => {
                    turn = if urgency(why) == priority {
                        waiting.wait(LOOK).map_err(text)?
                    } else {
                        // Somebody has started to wait for it.
                        priority = urgency(why);
                        drop(waiting);
                        ask(priority)?
                    }
                }
                _ => return Ok(None),
            }
        }
    }

    /// Whether it is still for us to confirm this source: nobody does it in front, or has done it meanwhile, and
    /// nothing else matters more.
    fn is_ours(&self, snapshot: Digest) -> bool {
        let is_it =
            |it: Vec<Line>| matches!(decide(&it, &self.tools, now()), Decision::Confirm(it, _) if it == snapshot);
        !self.stop.load(Ordering::Relaxed) && !self.is_somebody_in_front() && self.read().is_ok_and(is_it)
    }

    /// Does something for as long as this source is the one that matters, and nobody can do it better. It takes
    /// about as long as `expected`.
    fn while_it_matters<T>(
        &self,
        snapshot: Digest,
        expected: Option<Duration>,
        work: impl FnOnce(&AtomicBool) -> T,
    ) -> T {
        let start = Instant::now();
        let is_nearly_done = || expected.is_some_and(|it| start.elapsed() >= it * 3 / 4);
        let is_over = || {
            let is_replaced = match self.desk.diary.read().map(|it| decide(&it, &self.tools, now())) {
                Ok(Decision::Stop) => true,
                Ok(Decision::Confirm(other, _)) => other != snapshot,
                Ok(Decision::Wait(_)) => false,
                // The worktree is gone, or Chispa. With any other trouble this can still end well.
                Err(error) => error.kind() == ErrorKind::NotFound,
            };
            let is_better_in_front = self.is_somebody_in_front() && !is_nearly_done();
            is_replaced || is_better_in_front || self.stop.load(Ordering::Relaxed)
        };
        chispa_process::until(LOOK, is_over, work)
    }

    /// What was answered about older sources does not matter any more.
    fn leave_behind(&self, seen: &[Line], source: &Source) -> Result<(), String> {
        let answered = seen.iter().filter(|it| it.tools == self.tools).filter_map(|it| match it.event {
            Event::Answered { snapshot, .. } if snapshot != source.name() => Some(snapshot),
            _ => None,
        });
        let book = &self.desk.book;
        for older in answered.collect::<HashSet<_>>() {
            for verdict in book.about(&older, &self.tools).map_err(text)?.iter().filter(|it| is_waiting(it)) {
                book.moved_on(verdict.subject(), self.desk.root(), source.name(), now()).map_err(text)?;
            }
        }
        Ok(())
    }

    fn wait_for_news(&self, seen: &[Line], patience: Duration) -> Result<(), String> {
        let start = Instant::now();
        // Whoever waits for minutes can be a second late.
        let look = LOOK.max(patience / 100).min(Duration::from_secs(1));
        while start.elapsed() < patience && !self.stop.load(Ordering::Relaxed) && self.read()? == seen {
            thread::sleep(look.min(patience.saturating_sub(start.elapsed())));
        }
        Ok(())
    }

    fn is_somebody_in_front(&self) -> bool {
        self.desk.diary.is_somebody_in_front().unwrap_or(false)
    }

    fn read(&self) -> Result<Vec<Line>, String> {
        self.desk.diary.read().map_err(text)
    }

    fn add(&self, event: Event, why: Option<String>) -> Result<(), String> {
        self.desk.diary.add(&Line { why, ..Line::new(self.tools, event) }).map_err(text)
    }
}

fn urgency(why: Why) -> Priority {
    if why == Why::Asked { Priority::Awaited } else { Priority::Background }
}

#[cfg(test)]
mod tests {
    use chispa_permits::Capacity;

    use super::*;
    use crate::desk;

    #[test]
    fn nobody_waits_for_the_copy_if_somebody_has_confirmed_it_meanwhile() {
        let (desk, _project, _home) = desk::of_a_new_project();
        let (source, engines) = (desk.look().unwrap(), &Engines::of_nobody());
        let add = |event| desk.diary.add(&Line::new(source.tools(), event)).unwrap();
        add(Event::Answered { snapshot: source.name(), risky: false, every: 1 });
        let seen = desk.diary.read().unwrap();
        add(Event::Settled { snapshot: source.name() });
        let _theirs = desk.diary.take_copy(|| false).unwrap().unwrap();
        let start = Instant::now();
        let is_too_long = || start.elapsed() > Duration::from_secs(60);
        chispa_process::until(LOOK, is_too_long, |stop| {
            let queue = Queue::new(&desk.home, Capacity { cores: 2, bytes: 1 << 30 });
            let confirmer = Confirmer { desk: &desk, engines, stop, queue, tools: source.tools() };
            assert!(confirmer.confirm(&seen, source.name(), Why::Asked).unwrap());
            assert!(!stop.load(Ordering::Relaxed), "it waited for the copy");
        });
    }

    /// Both would want the copy once it is free, and only one of them has somebody who waits.
    #[test]
    fn a_source_is_not_ours_while_somebody_is_in_front() {
        let (desk, _project, _home) = desk::of_a_new_project();
        let (source, engines, stop) = (desk.look().unwrap(), &Engines::of_nobody(), &AtomicBool::new(false));
        for event in [Event::Answered { snapshot: source.name(), risky: false, every: 1 }, Event::Asked] {
            desk.diary.add(&Line::new(source.tools(), event)).unwrap();
        }
        let queue = Queue::new(&desk.home, Capacity { cores: 2, bytes: 1 << 30 });
        let confirmer = Confirmer { desk: &desk, engines, stop, queue, tools: source.tools() };
        assert!(confirmer.is_ours(source.name()));
        let _in_front = desk.diary.wait_in_front().unwrap();
        assert!(!confirmer.is_ours(source.name()));
    }

    #[test]
    fn whoever_has_other_tools_by_now_says_nothing_about_a_source() {
        let (desk, _project, _home) = desk::of_a_new_project();
        let (source, engines, stop) = (desk.look().unwrap(), &Engines::of_nobody(), &AtomicBool::new(false));
        let tools = Digest::from(blake3::hash(b"those of before"));
        desk.diary.add(&Line::new(tools, Event::Answered { snapshot: source.name(), risky: false, every: 1 })).unwrap();
        let seen = desk.diary.read().unwrap();
        let queue = Queue::new(&desk.home, Capacity { cores: 2, bytes: 1 << 30 });
        let confirmer = Confirmer { desk: &desk, engines, stop, queue, tools };
        assert!(!confirmer.confirm(&seen, source.name(), Why::Asked).unwrap());
        assert_eq!(desk.diary.read().unwrap(), seen);
    }
}
