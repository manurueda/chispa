//! Decides when a provisional answer is worth confirming.
//!
//! Confirming every edit would cost more than having no fast engine. Most edits do not deserve it: seconds later there
//! is another one. So only the newest source of each worktree is confirmed, and only when there is a [reason](Why).
//!
//! How often depends on what the engine has earned, which is a number: one of how many edits has to be confirmed
//! ([`Trust::confirm_every`](crate::ledger::Trust::confirm_every)). It sets the limit of edits, and also what counts
//! as a pause. An agent thinks for longer than a few seconds before almost every edit, so with a fixed pause every
//! edit would be confirmed, and trust would save nothing.
//!
//! A newer source replaces one that is waiting, and stops one that is being confirmed, except when that would gain
//! nothing:
//!
//! - It is nearly done.
//! - There are too many edits without a confirmation, and nobody is waiting. The next one would have to start at once
//!   and could be stopped in the same way.
//! - The oldest edit has waited for [`AGE`]. This one has no exceptions. Whoever never stops typing gets a
//!   confirmation too.
//!
//! All this is about one worktree. When several want a confirmation, whoever shares out the machine decides which one
//! goes first, and the [reason](Why) says how urgent each one is.
//!
//! # Where the numbers come from
//!
//! From the simulation in the tests of this module. Its traces are invented and its costs are the guesses of
//! `docs/estimates.md`, so they say how the rules behave and not what anybody will save. Processor seconds per edit:
//!
//! | | No trust | One in 3 | One in 5 |
//! |---|---|---|---|
//! | An agent that thinks 10 to 45 seconds before each edit | 7.1 | 4.6 | 3.2 |
//! | A person who edits, and then reads for some minutes | 7.1 | 3.9 | 3.0 |
//! | Eight agents, with one confirmation at a time | 6.4 | 4.6 | 3.2 |
//!
//! Without an engine it is 6.3, and with every edit confirmed 7.1. With a [`PAUSE`] of 5 seconds that first agent
//! would still cost 4.6 with the most trust. With 15 or more it would cost the same as with 10, and people would wait
//! longer for the news.

use std::fmt;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::time::Time;
use crate::verdict::Digest;

/// How long the source has to stay still, for each edit that may go unconfirmed.
pub const PAUSE: Duration = Duration::from_secs(10);

/// How long an edit may wait. From then on it is worth confirming whatever happens, and nothing stops that.
pub const AGE: Duration = Duration::from_secs(10 * 60);

/// How long to wait after a confirmation that could not run, if nothing else happens. If that took longer to find out,
/// as long as that. Each time, twice as long.
pub const RETRY: Duration = Duration::from_secs(60);

/// Something that happened in a worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// An engine answered about the source as it is now, and nobody has confirmed it.
    Answered {
        /// That source.
        snapshot: Digest,
        /// Whether what changed is [risky](is_risky).
        risky: bool,
        /// What the engine has earned: one of how many edits has to be confirmed.
        every: u32,
    },
    /// Somebody is waiting for the confirmation: a person, a commit hook, or anybody to whom the engine said that it
    /// cannot tell.
    Asked,
    /// An agent says that it has finished a step.
    Step,
    /// Stock Rust started with this source.
    Started {
        /// Which one.
        snapshot: Digest,
        /// How long it took the last time.
        expected: Option<Duration>,
    },
    /// Stock Rust has spoken about this source, now or some time ago.
    Settled {
        /// Which one.
        snapshot: Digest,
    },
    /// The one that was running was stopped.
    Stopped,
    /// The one that was running could not tell us anything.
    Failed,
}

/// Why something is worth confirming now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Somebody is waiting for it.
    Asked,
    /// An agent has finished a step.
    Step,
    /// The engine has not earned any trust in this repository, or has lost it.
    Distrust,
    /// There have been too many edits without a confirmation.
    Edits,
    /// It has waited for too long.
    Age,
    /// Something changed where engines are most likely to be wrong, and then there was a pause.
    Risk,
    /// The source has been still for a while, as when somebody thinks that it works.
    Pause,
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Asked => "somebody is waiting for it",
            Self::Step => "an agent has finished a step",
            Self::Distrust => "this engine has not earned trust in this repository yet",
            Self::Edits => "there were too many edits without a confirmation",
            Self::Age => "it had waited for too long",
            Self::Risk => "the change touches code where engines are often wrong",
            Self::Pause => "the source had not changed for a while",
        })
    }
}

/// What to do now in a worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Nothing. Ask again when something happens, or at this moment if there is one.
    Wait(Option<Time>),
    /// Confirm this source. If another one is running for this worktree, stop it first.
    Confirm(Digest, Why),
    /// Stop the one that is running, because nobody needs it now.
    Stop,
}

/// What has happened in one worktree since the last thing that stock Rust said about it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    /// The sources that nobody has confirmed, the oldest first.
    edits: Vec<Edit>,
    running: Option<Running>,
    /// How many confirmations in a row could not run, and when to try again.
    failures: Option<(u32, Time)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit {
    snapshot: Digest,
    at: Time,
    risky: bool,
    every: u32,
    /// Somebody is waiting for it.
    asked: bool,
    /// An agent has finished a step with it.
    step: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Running {
    snapshot: Digest,
    since: Time,
    expected: Option<Duration>,
}

impl History {
    /// Takes note of something. In the order in which it happened.
    pub fn add(&mut self, event: Event, at: Time) {
        match event {
            Event::Answered { snapshot, risky, every } => {
                if self.edits.last().is_none_or(|it| it.snapshot != snapshot) {
                    self.edits.push(Edit { snapshot, at, risky, every, asked: false, step: false });
                    self.failures = None;
                }
            }
            Event::Asked => {
                if let Some(newest) = self.edits.last_mut() {
                    newest.asked = true;
                }
                self.failures = None;
            }
            Event::Step => {
                if let Some(newest) = self.edits.last_mut() {
                    newest.step = true;
                }
            }
            Event::Started { snapshot, expected } => self.running = Some(Running { snapshot, since: at, expected }),
            Event::Settled { snapshot } => {
                let was_running = self.running.take_if(|it| it.snapshot == snapshot).is_some();
                match self.edits.iter().rposition(|it| it.snapshot == snapshot) {
                    Some(last) => drop(self.edits.drain(..=last)),
                    None if was_running => {}
                    // Nobody was looking at it, so it is what the source is now, and what came before is gone.
                    None => self.edits.clear(),
                }
                self.failures = None;
            }
            Event::Stopped => self.running = None,
            Event::Failed => {
                let took = self.running.take().map_or(Duration::ZERO, |it| at.since(it.since));
                let times = self.failures.map_or(1, |(times, _)| times + 1);
                self.failures = Some((times, at + RETRY.max(took) * 2_u32.pow(times.min(10) - 1)));
            }
        }
    }

    /// What to do now.
    pub fn decide(&self, now: Time) -> Decision {
        let Some(newest) = self.edits.last() else {
            let is_useless = self.running.as_ref().is_some_and(|it| !it.is_nearly_done(now));
            return if is_useless { Decision::Stop } else { Decision::Wait(None) };
        };
        if let Some(running) = &self.running {
            let is_newest = running.snapshot == newest.snapshot;
            let somebody_waits = self.edits.iter().any(|it| it.asked);
            if is_newest || running.is_nearly_done(now) || self.is_old(now) || self.is_long() && !somebody_waits {
                return Decision::Wait(None);
            }
        }
        match self.reason(now) {
            Ok(why) => Decision::Confirm(newest.snapshot, why),
            Err(_) if self.running.is_some() => Decision::Stop,
            Err(when) => Decision::Wait(Some(when)),
        }
    }

    /// Why the newest one should be confirmed now, or when to look again. There has to be one.
    fn reason(&self, now: Time) -> Result<Why, Time> {
        let (oldest, newest) = (&self.edits[0], &self.edits[self.edits.len() - 1]);
        if let Some((_, again)) = self.failures.filter(|it| now < it.1) {
            return Err(again);
        }
        let is_risky = self.edits.iter().any(|it| it.risky);
        let pause = newest.at + if is_risky { PAUSE } else { PAUSE * newest.every };
        if self.edits.iter().any(|it| it.asked) {
            Ok(Why::Asked)
        } else if self.edits.iter().any(|it| it.step) {
            Ok(Why::Step)
        } else if newest.every <= 1 {
            Ok(Why::Distrust)
        } else if self.is_long() {
            Ok(Why::Edits)
        } else if self.is_old(now) {
            Ok(Why::Age)
        } else if now >= pause {
            Ok(if is_risky { Why::Risk } else { Why::Pause })
        } else {
            Err(pause.min(oldest.at + AGE))
        }
    }

    /// Whether there are too many edits.
    fn is_long(&self) -> bool {
        self.edits.last().is_some_and(|it| self.edits.len() >= it.every as usize)
    }

    /// Whether the oldest edit has waited for too long.
    fn is_old(&self, now: Time) -> bool {
        self.edits.first().is_some_and(|it| now.since(it.at) >= AGE)
    }
}

impl Running {
    fn is_nearly_done(&self, now: Time) -> bool {
        self.expected.is_some_and(|it| now.since(self.since) * 4 >= it.saturating_mul(3))
    }
}

impl Extend<(Event, Time)> for History {
    fn extend<T: IntoIterator<Item = (Event, Time)>>(&mut self, events: T) {
        events.into_iter().for_each(|(event, at)| self.add(event, at));
    }
}

/// Whether a file that changed has code where engines are most likely to be wrong: `unsafe`, foreign functions,
/// assembly, macros, features and build scripts. It looks for words, so it is sometimes wrong, on the side of
/// confirming more.
pub fn is_risky(file: &Path, text: &str) -> bool {
    let words = ["unsafe", "extern \"", "asm!", "macro_rules!", "proc_macro", "feature =", "feature("];
    let name = file.file_name().and_then(|it| it.to_str());
    matches!(name, Some("build.rs" | "Cargo.toml")) || words.iter().any(|it| text.contains(it))
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;
    use crate::examples::at;

    /// The source number so many.
    fn source(number: u64) -> Digest {
        format!("{number:064x}").parse().unwrap()
    }

    fn edit(number: u64, every: u32) -> Event {
        Event::Answered { snapshot: source(number), risky: false, every }
    }

    fn history(events: &[(Event, u64)]) -> History {
        let mut history = History::default();
        history.extend(events.iter().map(|(event, seconds)| (*event, at(*seconds))));
        history
    }

    fn started(number: u64) -> Event {
        Event::Started { snapshot: source(number), expected: Some(Duration::from_secs(100)) }
    }

    fn confirm(number: u64, why: Why) -> Decision {
        Decision::Confirm(source(number), why)
    }

    const AGE_S: u64 = AGE.as_secs();
    const PAUSE_S: u64 = PAUSE.as_secs();

    #[test]
    fn with_nothing_to_confirm_it_waits_for_ever() {
        assert_eq!(History::default().decide(at(9999)), Decision::Wait(None));
        assert_eq!(history(&[(Event::Asked, 1), (Event::Step, 1)]).decide(at(2)), Decision::Wait(None));
    }

    #[test]
    fn whoever_asks_does_not_wait_for_a_pause() {
        assert_eq!(history(&[(edit(1, 5), 0), (Event::Asked, 1)]).decide(at(1)), confirm(1, Why::Asked));
        assert_eq!(history(&[(edit(1, 5), 0), (Event::Step, 1)]).decide(at(1)), confirm(1, Why::Step));
    }

    #[test]
    fn without_trust_every_edit_is_confirmed_at_once() {
        assert_eq!(history(&[(edit(1, 1), 0)]).decide(at(0)), confirm(1, Why::Distrust));
    }

    #[test]
    fn the_more_trust_the_longer_the_pause() {
        for every in [2, 3, 5] {
            let pause = u64::from(every) * PAUSE_S;
            let history = history(&[(edit(1, every), 0)]);
            assert_eq!(history.decide(at(pause - 1)), Decision::Wait(Some(at(pause))), "one of {every}");
            assert_eq!(history.decide(at(pause)), confirm(1, Why::Pause));
        }
    }

    #[test]
    fn a_risky_edit_needs_only_a_short_pause() {
        let risky = Event::Answered { snapshot: source(1), risky: true, every: 5 };
        assert_eq!(history(&[(risky, 0)]).decide(at(PAUSE_S - 1)), Decision::Wait(Some(at(PAUSE_S))));
        assert_eq!(history(&[(risky, 0)]).decide(at(PAUSE_S)), confirm(1, Why::Risk));
        let later = history(&[(risky, 0), (edit(2, 5), 3)]);
        assert_eq!(later.decide(at(PAUSE_S + 3)), confirm(2, Why::Risk), "it is still in there");
    }

    #[test]
    fn too_many_edits_are_confirmed_without_a_pause() {
        let four: Vec<_> = (1..5).map(|it| (edit(it, 5), it)).collect();
        assert_eq!(history(&four).decide(at(4)), Decision::Wait(Some(at(4 + 5 * PAUSE_S))));
        assert_eq!(history(&[&four[..], &[(edit(5, 5), 5)]].concat()).decide(at(5)), confirm(5, Why::Edits));
    }

    #[test]
    fn asking_again_about_the_same_source_is_not_an_edit() {
        let history = history(&[(edit(1, 2), 0), (edit(1, 2), 8), (edit(1, 2), 9)]);
        assert_eq!(history.decide(at(9)), Decision::Wait(Some(at(2 * PAUSE_S))));
    }

    #[test]
    fn too_much_time_is_too_much() {
        // There is always another edit before the pause is over, and never too many of them.
        let edits: Vec<_> = (0..AGE_S / 20).map(|it| (edit(it + 1, 100), it * 20)).collect();
        let history = history(&edits);
        assert_eq!(history.decide(at(AGE_S - 1)), Decision::Wait(Some(at(AGE_S))));
        assert_eq!(history.decide(at(AGE_S)), confirm(AGE_S / 20, Why::Age));
    }

    #[test]
    fn a_newer_source_takes_the_place_of_the_one_that_waits() {
        let history = history(&[(edit(1, 5), 0), (Event::Step, 0), (edit(2, 5), 1)]);
        assert_eq!(history.decide(at(1)), confirm(2, Why::Step), "what was finished is in there too");
    }

    #[test]
    fn a_newer_source_stops_the_one_that_runs() {
        let mut history = history(&[(edit(1, 5), 0), (started(1), 25)]);
        assert_eq!(history.decide(at(40)), Decision::Wait(None), "it is still the newest");
        history.add(edit(2, 5), at(40));
        assert_eq!(history.decide(at(40)), Decision::Stop, "and the new one waits for its own pause");
        history.add(Event::Asked, at(41));
        assert_eq!(history.decide(at(41)), confirm(2, Why::Asked));
    }

    #[test]
    fn what_is_nearly_done_is_finished() {
        let mut history = history(&[(edit(1, 5), 0), (started(1), 0), (edit(2, 5), 70), (Event::Asked, 70)]);
        assert_eq!(history.decide(at(74)), confirm(2, Why::Asked));
        assert_eq!(history.decide(at(75)), Decision::Wait(None), "three quarters of what it took the last time");
        history.running.as_mut().unwrap().expected = None;
        assert_eq!(history.decide(at(9999 % AGE_S)), confirm(2, Why::Asked), "nobody knows how much is left");
    }

    #[test]
    fn with_too_many_edits_the_one_that_runs_is_finished_unless_somebody_waits() {
        let mut history = history(&[(edit(1, 2), 0), (started(1), 10), (edit(2, 2), 11)]);
        assert_eq!(history.decide(at(11)), Decision::Wait(None), "the next one could be stopped just the same");
        history.add(Event::Asked, at(12));
        assert_eq!(history.decide(at(12)), confirm(2, Why::Asked));
    }

    #[test]
    fn age_wins_in_the_end() {
        let events = [(edit(1, 5), 0), (started(1), 25), (edit(2, 5), AGE_S - 1), (Event::Asked, AGE_S - 1)];
        let mut history = history(&events);
        history.running.as_mut().unwrap().expected = None;
        assert_eq!(history.decide(at(AGE_S - 1)), confirm(2, Why::Asked));
        assert_eq!(history.decide(at(AGE_S)), Decision::Wait(None), "not even for somebody who waits");
    }

    #[test]
    fn a_confirmation_covers_what_came_before_it() {
        let mut history = history(&[(edit(1, 5), 0), (edit(2, 5), 1), (started(2), 26), (edit(3, 5), 27)]);
        history.add(Event::Settled { snapshot: source(2) }, at(30));
        assert_eq!(history.edits.len(), 1, "only the third is left");
        assert_eq!(history.decide(at(30)), Decision::Wait(Some(at(27 + 5 * PAUSE_S))));
        history.add(Event::Settled { snapshot: source(3) }, at(60));
        assert_eq!(history.decide(at(60)), Decision::Wait(None));
    }

    #[test]
    fn going_back_to_a_source_that_is_confirmed_leaves_nothing_to_confirm() {
        let mut history = history(&[(edit(1, 5), 0), (edit(2, 5), 1), (started(2), 26)]);
        history.add(Event::Settled { snapshot: source(0) }, at(30));
        assert_eq!(history.decide(at(30)), Decision::Stop);
        assert_eq!(history.decide(at(26 + 75)), Decision::Wait(None), "what is nearly done may be of use some day");
        history.add(Event::Stopped, at(31));
        assert_eq!(history.decide(at(31)), Decision::Wait(None));
    }

    #[test]
    fn an_old_confirmation_that_ends_late_says_nothing_about_newer_edits() {
        let mut history = history(&[(edit(1, 5), 0), (started(1), 25)]);
        history.add(Event::Settled { snapshot: source(0) }, at(30));
        history.add(edit(3, 5), at(31));
        history.add(Event::Settled { snapshot: source(1) }, at(32));
        assert_eq!(history.decide(at(32)), Decision::Wait(Some(at(31 + 5 * PAUSE_S))), "the third is still there");
    }

    #[test]
    fn what_cannot_run_is_tried_less_and_less_until_something_happens() {
        let mut history = history(&[(edit(1, 1), 0), (started(1), 0), (Event::Failed, 10)]);
        assert_eq!(history.decide(at(10)), Decision::Wait(Some(at(70))));
        assert_eq!(history.decide(at(70)), confirm(1, Why::Distrust));
        history.extend([(started(1), at(70)), (Event::Failed, at(80))]);
        assert_eq!(history.decide(at(80)), Decision::Wait(Some(at(200))));
        history.add(Event::Asked, at(90));
        assert_eq!(history.decide(at(90)), confirm(1, Why::Asked), "somebody may have fixed it");
    }

    #[test]
    fn what_hangs_every_time_takes_less_and_less_of_the_machine() {
        let mut history = history(&[(edit(1, 1), 0), (started(1), 0), (Event::Failed, 1800)]);
        assert_eq!(history.decide(at(1800)), Decision::Wait(Some(at(3600))));
        history.extend([(started(1), at(3600)), (Event::Failed, at(5400))]);
        assert_eq!(history.decide(at(5400)), Decision::Wait(Some(at(9000))));
    }

    #[test]
    fn risk_is_found_by_words() {
        let risky = |file: &str, text: &str| is_risky(Path::new(file), text);
        assert!(risky("build.rs", "") && risky("leaf/Cargo.toml", ""));
        for text in [
            "unsafe { *it }",
            "extern \"C\" {}",
            "macro_rules! a",
            "asm!(\"nop\")",
            "#[cfg(feature = \"a\")]",
            "#[cfg(all(test, feature = \"a\"))]",
            "#![feature(never_type)]",
        ] {
            assert!(risky("src/lib.rs", text), "{text}");
        }
        assert!(!risky("src/lib.rs", "/// A feature that is external to this.\nfn safe() {}"));
    }

    // From here on, a machine that is not there: worktrees where things happen, and one confirmation at a time.

    /// What `docs/estimates.md` guesses for a project of medium size, in seconds of processor.
    const ENGINE: f64 = 0.8;
    const ONE_EDIT: f64 = 6.3;
    const EACH_MORE: f64 = 1.0;

    #[derive(Debug, Default)]
    struct Bill {
        edits: usize,
        confirmations: usize,
        stopped: usize,
        /// Processor time, engine included.
        cpu: f64,
        /// The longest that an edit waited for a confirmation, in seconds.
        longest: u64,
    }

    impl Bill {
        fn per_edit(&self) -> f64 {
            self.cpu / self.edits as f64
        }
    }

    /// Always the same numbers, and in no order.
    struct Dice(u64);

    impl Dice {
        fn between(&mut self, low: u64, high: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            low + (self.0 >> 33) % (high - low + 1)
        }
    }

    /// Seconds of each edit, and whether an agent finished a step with it.
    type Trace = Vec<(u64, bool)>;

    /// An agent: it thinks between 10 and 45 seconds before each edit, and finishes a step every 8 or so.
    fn agent(seed: u64) -> Trace {
        let (mut dice, mut now) = (Dice(seed), 0);
        (0..200)
            .map(|_| {
                now += dice.between(10, 45);
                (now, dice.between(1, 8) == 1)
            })
            .collect()
    }

    /// A person: some edits in a row, and then a few minutes of reading.
    fn person(seed: u64) -> Trace {
        let (mut dice, mut now, mut left) = (Dice(seed), 0, 0);
        let mut trace = Trace::new();
        while trace.len() < 200 {
            now += if left == 0 {
                left = dice.between(3, 10);
                dice.between(40, 240)
            } else {
                dice.between(3, 12)
            };
            left -= 1;
            trace.push((now, false));
        }
        trace
    }

    /// Somebody who saves every two seconds for an hour.
    fn restless() -> Trace {
        (1..=1800).map(|it| (it * 2, false)).collect()
    }

    /// One worktree of the simulation.
    struct Tree<'a> {
        history: History,
        /// What has not happened yet.
        left: &'a [(u64, bool)],
        /// When each edit that nobody has confirmed was made.
        open: Vec<u64>,
        edits: u64,
        /// Until when it was told that nothing would change by itself.
        sleeps_until: Time,
    }

    impl Tree<'_> {
        fn add(&mut self, event: Event, now: u64) {
            self.history.add(event, at(now));
            self.sleeps_until = at(now);
        }

        fn live(&mut self, now: u64, every: u32) {
            while let Some(((_, step), rest)) = self.left.split_first().filter(|((when, _), _)| *when == now) {
                self.left = rest;
                self.edits += 1;
                self.open.push(now);
                self.add(edit(self.edits, every), now);
                if *step {
                    self.add(Event::Step, now);
                }
            }
        }

        /// What to do, checking that whoever sleeps until the moment that they were told misses nothing.
        fn decide(&mut self, now: u64) -> Decision {
            let decision = self.history.decide(at(now));
            if let Decision::Wait(when) = decision {
                self.sleeps_until = when.unwrap_or(at(u64::MAX / 1000));
            } else {
                assert!(self.sleeps_until <= at(now), "it was told to look later: {decision:?} at {now}");
            }
            decision
        }
    }

    /// Runs these worktrees together, second by second, until everything is confirmed. A confirmation takes `seconds`.
    fn simulate(traces: &[Trace], every: u32, seconds: u64) -> Bill {
        let tree = |left| Tree { history: History::default(), left, open: vec![], edits: 0, sleeps_until: at(0) };
        let mut trees: Vec<_> = traces.iter().map(|it| tree(it)).collect();
        let edits: usize = traces.iter().map(Vec::len).sum();
        let mut bill = Bill { edits, cpu: edits as f64 * ENGINE, ..Bill::default() };
        // Whose, since when, which source, and how many edits it covers.
        let mut running = None::<(usize, u64, Digest, usize)>;
        for now in 0.. {
            assert!(now < 100_000, "something was never confirmed");
            trees.iter_mut().for_each(|it| it.live(now, every));
            let decisions: Vec<_> = trees.iter_mut().map(|it| it.decide(now)).collect();
            if let Some((who, since, snapshot, covers)) = running {
                let cost = ONE_EDIT + EACH_MORE * (covers - 1) as f64;
                if now == since + seconds {
                    bill.longest = bill.longest.max(now - trees[who].open[0]);
                    trees[who].open.drain(..covers);
                    trees[who].add(Event::Settled { snapshot }, now);
                    bill.confirmations += 1;
                    bill.cpu += cost;
                    running = None;
                } else if !matches!(decisions[who], Decision::Wait(_)) {
                    trees[who].add(Event::Stopped, now);
                    bill.stopped += 1;
                    bill.cpu += cost * (now - since) as f64 / seconds as f64;
                    running = None;
                }
            }
            // Whoever shares out the machine lets the one that has waited the longest go first.
            let ready = trees.iter().enumerate().filter_map(|(who, it)| match it.history.decide(at(now)) {
                Decision::Confirm(snapshot, _) => Some((it.open[0], who, snapshot)),
                Decision::Wait(_) | Decision::Stop => None,
            });
            if let (None, Some((_, who, snapshot))) = (running, ready.min_by_key(|it| it.0)) {
                trees[who].add(Event::Started { snapshot, expected: Some(Duration::from_secs(seconds)) }, now);
                running = Some((who, now, snapshot, trees[who].open.len()));
            }
            if trees.iter().all(|it| it.left.is_empty() && it.open.is_empty()) {
                break;
            }
        }
        bill
    }

    #[test]
    fn it_costs_less_than_confirming_everything_and_nobody_starves() {
        let everything = ENGINE + ONE_EDIT;
        println!("processor seconds per edit; confirming every edit {everything:.1}, no engine {ONE_EDIT:.1}");
        println!("{:<24}{:>6}{:>8}{:>8}{:>9}{:>9}", "", "trust", "s/edit", "runs", "stopped", "longest");
        let agents: Vec<_> = (0..8).map(agent).collect();
        let mut bills = Vec::new();
        for (name, traces, seconds) in [
            ("agent", &[agent(1)][..], 4),
            ("person", &[person(2)], 4),
            ("never stops", &[restless()], 4),
            ("agent, slow build", &[agent(3)], 90),
            ("never stops, slow build", &[restless()], 90),
            ("8 agents", &agents, 4),
            ("8 agents, slow build", &agents, 30),
        ] {
            for every in [1, 3, 5] {
                let bill = simulate(traces, every, seconds);
                let (cpu, runs) = (bill.per_edit(), bill.confirmations);
                println!("{name:<24}{every:>6}{cpu:>8.1}{runs:>8}{:>9}{:>8}s", bill.stopped, bill.longest);
                bills.push((name, every, AGE_S + seconds * (traces.len() as u64 + 1), bill));
            }
        }
        for (name, every, limit, bill) in bills {
            let cpu = bill.per_edit();
            assert!(cpu <= everything + 0.01, "{name}, {every}: never more than confirming everything");
            assert!(every < 5 || cpu < 0.6 * everything, "{name}: {cpu}");
            assert!(bill.longest <= limit, "{name}, {every}: an edit waited {} s", bill.longest);
        }
    }

    #[test]
    fn whatever_a_damaged_diary_says_there_is_a_decision() {
        let (snapshot, risky) = (source(1), false);
        let expected = Some(Duration::from_secs(40));
        let all = [
            Event::Answered { snapshot, risky, every: 3 },
            Event::Asked,
            Event::Started { snapshot, expected },
            Event::Failed,
            Event::Settled { snapshot },
            Event::Answered { snapshot, risky, every: 5 },
            Event::Step,
            Event::Started { snapshot, expected },
        ];
        let line = |(number, it): (u64, &Event)| serde_json::to_string(&(it, at(number))).unwrap();
        let text = (0..).zip(&all).map(line).collect::<Vec<_>>().join("\n");
        read_damaged(&[text], |text| {
            let mut history = History::default();
            for line in text.split(|it| *it == b'\n').filter_map(|it| serde_json::from_slice(it).ok()) {
                history.extend([line]);
                [0, 50, 5000].iter().for_each(|it| _ = history.decide(at(*it)));
            }
        });
    }
}
