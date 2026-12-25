//! Asking for a permit, waiting for it, and giving it back.

use std::fs::{self, File};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};
use std::{env, io, process};

use crate::claim::{Id, State};
use crate::policy::{before, may_start, rivals, threads};
use crate::table::{Line, Table};
use crate::{Capacity, Claim, Pressure, Priority, sys};

/// Tells whatever runs under a permit which one it is.
pub(crate) const VARIABLE: &str = "CHISPA_PERMIT";

/// How often somebody who waits looks again without being told. What ends or dies wakes up whoever is next
/// at once, so this is only for what nobody tells: time that passes, memory that is free again, and a build
/// whose last job has just ended.
const LOOK: Duration = Duration::from_millis(200);

/// The file whose date is the last moment at which somebody saw that memory was short.
const SHORT: &str = "memory-was-short";

/// The permits of this machine, or whatever share of it `capacity` says.
#[derive(Debug, Clone)]
pub struct Permits {
    directory: PathBuf,
    capacity: Capacity,
    pub(crate) pressure: fn() -> Pressure,
    within: Option<Id>,
}

/// What somebody wants to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// What it is, for whoever asks who holds what.
    pub name: String,
    /// The build it belongs to, by the number of its main process. Each build can always run one job.
    pub client: u32,
    /// Cores that it will keep busy.
    pub cores: u32,
    /// Memory that it will need, in bytes, if anybody knows ([`Peaks`](crate::Peaks)).
    pub bytes: Option<u64>,
    /// How urgent it is.
    pub priority: Priority,
}

/// What came of asking.
#[derive(Debug)]
pub enum Turn {
    /// Start now.
    Now(Permit),
    /// It took longer than the caller wanted to wait. Whoever wants to go on waiting has not lost its
    /// place, and until it decides it holds up nobody.
    NotYet(Waiting),
}

/// Leave to run. It is given back when it is dropped, or when this process ends, however it ends.
#[must_use = "it is given back as soon as it is dropped"]
#[derive(Debug)]
pub struct Permit {
    pub(crate) line: Line,
    pub(crate) threads: Option<u32>,
}

/// A place in the queue. Dropping it gives it up.
#[derive(Debug)]
pub struct Waiting {
    line: Line,
    permits: Permits,
}

impl Permits {
    /// The ones kept in this directory, which need not exist yet. Everybody who uses the same directory
    /// shares them.
    pub fn new(directory: impl Into<PathBuf>, capacity: Capacity) -> Self {
        let within = env::var(VARIABLE).ok().and_then(|it| it.parse().ok());
        Self { directory: directory.into(), capacity, pressure: sys::pressure, within }
    }

    /// Asks for leave to run something, and waits for it for as long as `patience` says.
    ///
    /// An error means that the directory is not usable. Go on without a permit then, and say so.
    pub fn ask(&self, request: Request, patience: Duration) -> io::Result<Turn> {
        let table = Table::open(&self.directory)?;
        let gate = table.gate()?;
        let claims = table.claims()?;
        let taken: Vec<_> = claims.iter().map(|it| it.id.row).collect();
        let mut claim = Claim {
            name: request.name,
            client: request.client,
            process: process::id(),
            // More than there is means all of it.
            cores: request.cores.min(self.capacity.cores),
            bytes: request.bytes.unwrap_or_else(|| self.capacity.guess(request.cores)).min(self.capacity.bytes),
            priority: request.priority,
            state: State::Waiting,
            id: Id { arrived: sys::now(), row: 0 },
            within: self.within,
        };
        let decision = self.decide(&claim, claims);
        if let Decision::Start { threads } = decision {
            claim.start(threads);
        }
        let line = table.add(claim, &taken)?;
        drop(gate);
        match decision {
            Decision::Start { threads } => Ok(Turn::Now(Permit { line, threads })),
            Decision::Wait { .. } => Waiting { line, permits: self.clone() }.wait(patience),
        }
    }

    /// Everything that is held, and then everything that waits, in the order in which it will start.
    pub fn claims(&self) -> io::Result<Vec<Claim>> {
        let table = Table::open(&self.directory)?;
        let _gate = table.gate()?;
        let mut claims = table.claims()?;
        claims.sort_by_key(|it| (!it.is_held(), it.turn(), it.id));
        Ok(claims)
    }

    fn decide(&self, me: &Claim, claims: Vec<Claim>) -> Decision {
        let (rivals, capacity) = rivals(me, claims, self.capacity, sys::is_stopped);
        if may_start(me, &rivals, capacity, self.memory(), sys::now()) {
            Decision::Start { threads: threads(me, &rivals, capacity) }
        } else {
            Decision::Wait { rivals }
        }
    }

    /// How the memory is, and for how long there has been room if it was short before. Whoever sees that it is short
    /// leaves word of it for everybody.
    fn memory(&self) -> Pressure {
        let short = self.directory.join(SHORT);
        let pressure = (self.pressure)();
        if pressure != Pressure::Normal {
            // If that fails, everybody comes back at once, and nothing else.
            let _ = File::create(short).and_then(|it| it.set_modified(SystemTime::now()));
            return pressure;
        }
        let last = fs::metadata(short).and_then(|it| it.modified()).ok();
        // If it is still to come, somebody has changed the clock, and it says nothing.
        last.and_then(|it| it.elapsed().ok()).map_or(pressure, Pressure::Eased)
    }
}

impl Turn {
    /// Waits until it is our turn, however long that takes, unless it is over before. It looks at that every so often.
    pub fn unless(mut self, look: Duration, mut is_over: impl FnMut() -> bool) -> io::Result<Option<Permit>> {
        loop {
            self = match self {
                Self::Now(permit) => return Ok(Some(permit)),
                Self::NotYet(_) if is_over() => return Ok(None),
                Self::NotYet(waiting) => waiting.wait(look)?,
            }
        }
    }
}

enum Decision {
    Start { threads: Option<u32> },
    Wait { rivals: Vec<Claim> },
}

impl Waiting {
    /// Goes on waiting, for as long as `patience` says.
    pub fn wait(mut self, patience: Duration) -> io::Result<Turn> {
        let start = Instant::now();
        let mut watch = None;
        self.line.step_in()?;
        loop {
            let rivals = match self.look()? {
                Decision::Start { threads } => return Ok(Turn::Now(Permit { line: self.line, threads })),
                Decision::Wait { rivals } => rivals,
            };
            let left = patience.saturating_sub(start.elapsed()).min(LOOK);
            if left.is_zero() {
                self.line.step_out()?;
                return Ok(Turn::NotYet(self));
            }
            // Only the first of the queue watches the table. The rest sleep until the one before them goes,
            // so that what ends wakes up one process and not all of them.
            match (before(&self.line.claim, &rivals), &mut watch) {
                (Some(next), _) => self.line.table.wait_for(next.id.row, left)?,
                // It sees everything from now on, but something may have changed since we looked: look again.
                (None, None) => watch = Some(self.line.table.watch()?),
                (None, Some(watch)) => {
                    watch.sleep(rivals.iter().filter(|it| it.is_held()).map(|it| it.process), left)?;
                }
            }
        }
    }

    /// Starts if it may.
    fn look(&mut self) -> io::Result<Decision> {
        // Most looks end in "not yet", and those need not keep anybody else out.
        let decision = self.permits.decide(&self.line.claim, self.line.table.claims()?);
        if let Decision::Wait { .. } = decision {
            return Ok(decision);
        }
        let _gate = self.line.table.gate()?;
        let decision = self.permits.decide(&self.line.claim, self.line.table.claims()?);
        if let Decision::Start { threads } = decision {
            self.line.start(threads)?;
        }
        Ok(decision)
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use tempfile::TempDir;

    use super::*;
    use crate::policy::STEP;

    const GB: u64 = 1 << 30;
    const SOON: Duration = Duration::from_millis(50);
    /// For what must happen much sooner. If it does not, the test fails instead of hanging.
    const LATE: Duration = Duration::from_secs(20);

    /// Two cores and four GB, whatever this Mac has.
    fn two_cores() -> (TempDir, Permits) {
        let dir = tempfile::tempdir().unwrap();
        let mut permits = Permits::new(dir.path().join("permits"), Capacity { cores: 2, bytes: 4 * GB });
        permits.pressure = || Pressure::Normal;
        (dir, permits)
    }

    fn job(name: &str, client: u32) -> Request {
        Request { name: name.into(), client, cores: 1, bytes: Some(GB), priority: Priority::Answer }
    }

    fn now(turn: io::Result<Turn>) -> Permit {
        match turn.unwrap() {
            Turn::Now(permit) => permit,
            Turn::NotYet(waiting) => panic!("{:?} has to wait", waiting.line.claim),
        }
    }

    fn not_yet(turn: io::Result<Turn>) -> Waiting {
        match turn.unwrap() {
            Turn::Now(permit) => panic!("{:?} started", permit.line.claim),
            Turn::NotYet(waiting) => waiting,
        }
    }

    fn names(permits: &Permits) -> Vec<(String, bool)> {
        permits.claims().unwrap().into_iter().map(|it| (it.name.clone(), it.is_held())).collect()
    }

    /// Somebody who waits in another thread to do nothing, and is in the queue already.
    fn queue(permits: &Permits, request: Request) -> thread::JoinHandle<()> {
        let (name, permits) = (request.name.clone(), permits.clone());
        let waiting = thread::spawn({
            let permits = permits.clone();
            move || drop(now(permits.ask(request, LATE)))
        });
        while names(&permits).iter().all(|it| it.0 != name) {
            assert!(!waiting.is_finished(), "{name} did not have to wait");
            thread::sleep(Duration::from_millis(1));
        }
        waiting
    }

    #[test]
    fn it_starts_while_there_is_room_and_then_waits() {
        let (_dir, permits) = two_cores();
        let ask = |name| permits.ask(job(name, 1), Duration::ZERO);
        let first = now(ask("a"));
        let _second = now(ask("b"));
        let waiting = not_yet(ask("c"));
        drop(first);
        let _third = now(waiting.wait(Duration::ZERO));
        drop(not_yet(ask("d")));
        assert_eq!(names(&permits), [("b".into(), true), ("c".into(), true)]);
    }

    #[test]
    fn patience_is_what_the_caller_says() {
        let (_dir, permits) = two_cores();
        let _all = now(permits.ask(Request { cores: 2, ..job("all", 1) }, Duration::ZERO));
        let start = Instant::now();
        let waiting = not_yet(permits.ask(job("next", 1), SOON));
        let waiting = not_yet(waiting.wait(SOON));
        assert!(start.elapsed() >= 2 * SOON && start.elapsed() < LATE);
        drop(waiting);
    }

    #[test]
    fn who_waits_for_ever_gives_up_when_it_is_over() {
        let (_dir, permits) = two_cores();
        let all = now(permits.ask(Request { cores: 2, ..job("all", 1) }, Duration::ZERO));
        let ask = || permits.ask(job("next", 1), Duration::ZERO).unwrap();
        let mut looks = 0;
        let is_over = || {
            looks += 1;
            looks == 3
        };
        assert!(ask().unless(SOON / 10, is_over).unwrap().is_none() && looks == 3);
        assert_eq!(names(&permits), [("all".into(), true)], "it left the queue");
        let mut all = Some(all);
        let one_ends = || {
            all.take();
            false
        };
        assert!(ask().unless(LATE, one_ends).unwrap().is_some());
        assert!(ask().unless(LATE, || true).unwrap().is_some(), "there is no need to wait");
    }

    #[test]
    fn who_is_next_wakes_up_as_soon_as_something_ends() {
        let (_dir, permits) = two_cores();
        let all = Request { cores: 2, ..job("all", 1) };
        let mut held = now(permits.ask(all.clone(), Duration::ZERO));
        let start = Instant::now();
        for _ in 0..20 {
            let next = not_yet(permits.ask(all.clone(), Duration::ZERO));
            let next = thread::spawn(|| next.wait(LATE));
            thread::sleep(Duration::from_millis(5));
            drop(held);
            held = now(next.join().unwrap());
        }
        assert!(start.elapsed() < 20 * LOOK / 2, "{:?}: it is told, and does not find out by looking", start.elapsed());
    }

    #[test]
    fn the_whole_queue_moves_without_waiting_to_look_again() {
        let (_dir, permits) = two_cores();
        let all = now(permits.ask(Request { cores: 2, ..job("all", 1) }, Duration::ZERO));
        let queue: Vec<_> = (0..20)
            .map(|it| not_yet(permits.ask(Request { cores: 2, ..job(&it.to_string(), 1) }, Duration::ZERO)))
            .map(|it| thread::spawn(|| (now(it.wait(LATE)).line.claim.id.arrived, Instant::now())))
            .collect();
        thread::sleep(SOON);
        let start = Instant::now();
        drop(all);
        let started: Vec<_> = queue.into_iter().map(|it| it.join().unwrap()).collect();
        assert!(started.is_sorted_by_key(|it| it.1), "in the order in which they came");
        assert!(start.elapsed() < 20 * LOOK / 2, "{:?}", start.elapsed());
    }

    #[test]
    fn who_gives_up_does_not_hold_up_the_rest() {
        let (_dir, permits) = two_cores();
        let _held = now(permits.ask(job("small", 1), Duration::ZERO));
        let large = not_yet(permits.ask(Request { cores: 2, ..job("large", 1) }, Duration::ZERO));
        let start = Instant::now();
        let large = thread::spawn(|| not_yet(large.wait(4 * SOON)));
        // On a busy machine it can take long to begin.
        while names(&permits).len() < 2 && start.elapsed() < 4 * SOON {
            thread::sleep(Duration::from_millis(1));
        }
        drop(now(permits.ask(job("after", 1), LATE)));
        assert!(start.elapsed() >= 4 * SOON && start.elapsed() < LATE / 2, "{:?}", start.elapsed());
        large.join().unwrap();
    }

    #[test]
    fn who_was_told_and_has_not_decided_holds_up_nobody_and_keeps_its_place() {
        let (_dir, permits) = two_cores();
        let held = now(permits.ask(job("held", 1), Duration::ZERO));
        let large = not_yet(permits.ask(Request { cores: 2, ..job("large", 1) }, Duration::ZERO));
        let after = now(permits.ask(job("after", 1), Duration::ZERO));
        let last = queue(&permits, Request { cores: 2, ..job("last", 1) });
        let large = thread::spawn(|| now(large.wait(LATE)));
        thread::sleep(SOON);
        drop((held, after));
        let large = large.join().unwrap();
        assert!(!last.is_finished(), "it came later");
        drop(large);
        last.join().unwrap();
    }

    #[test]
    fn asking_for_more_than_there_is_means_all_of_it() {
        let (_dir, permits) = two_cores();
        let all = now(permits.ask(Request { cores: 99, bytes: Some(u64::MAX), ..job("all", 1) }, Duration::ZERO));
        assert_eq!((all.line.claim.cores, all.line.claim.bytes), (2, 4 * GB));
    }

    #[test]
    fn jobs_that_nobody_has_seen_fill_the_cores_of_a_small_machine() {
        let (_dir, permits) = two_cores();
        let unseen = |name| permits.ask(Request { bytes: None, ..job(name, 1) }, Duration::ZERO);
        let turns = [unseen("one"), unseen("two")].map(now);
        assert_eq!(turns.map(|it| it.line.claim.bytes), [2 * GB; 2]);
    }

    #[test]
    fn nothing_starts_while_memory_is_short_nor_right_after() {
        let (dir, mut permits) = two_cores();
        let _held = now(permits.ask(job("first", 1), Duration::ZERO));
        permits.pressure = || Pressure::Warning;
        drop(not_yet(permits.ask(job("second", 1), Duration::ZERO)));
        permits.pressure = || Pressure::Normal;
        let waiting = not_yet(permits.ask(job("second", 1), Duration::ZERO));
        let waiting = thread::spawn(|| waiting.wait(LATE));
        // As if that had been a while ago. Nobody tells whoever waits, but it looks.
        let seen = File::open(dir.path().join("permits").join(SHORT)).unwrap();
        seen.set_modified(SystemTime::now() - STEP).unwrap();
        drop(now(waiting.join().unwrap()));
        seen.set_modified(SystemTime::now() + STEP).unwrap();
        drop(now(permits.ask(job("second", 1), Duration::ZERO)));
    }

    #[test]
    fn it_says_who_holds_what_and_who_goes_next() {
        let (_dir, permits) = two_cores();
        let all = now(permits.ask(Request { cores: 2, bytes: Some(3 * GB), ..job("cargo test", 7) }, Duration::ZERO));
        let later = Request { priority: Priority::Background, ..job("later", 7) };
        let queue = [later, job("next", 7), job("last", 7)].map(|it| queue(&permits, it));
        let claims = permits.claims().unwrap();
        let held = &claims[0];
        assert_eq!((held.name.as_str(), held.client, held.process), ("cargo test", 7, process::id()));
        assert_eq!((held.cores, held.bytes, held.priority), (2, 3 * GB, Priority::Answer));
        let names: Vec<_> = claims.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["cargo test", "next", "last", "later"]);
        drop(all);
        for waiting in queue {
            waiting.join().unwrap();
        }
    }

    #[test]
    fn what_asks_inside_a_permit_shares_that_one() {
        let (_dir, permits) = two_cores();
        let outer = now(permits.ask(Request { cores: 2, bytes: Some(4 * GB), ..job("cargo test", 1) }, Duration::ZERO));
        let inside = Permits { within: Some(outer.line.claim.id), ..permits.clone() };
        let _jobs = [now(inside.ask(job("a", 2), Duration::ZERO)), now(inside.ask(job("b", 2), Duration::ZERO))];
        drop(not_yet(inside.ask(job("c", 2), Duration::ZERO)));
        drop(not_yet(permits.ask(job("elsewhere", 1), Duration::ZERO)));
    }

    #[test]
    fn a_directory_that_is_not_usable_is_an_error_and_not_a_wait() {
        let (dir, _) = two_cores();
        let file = dir.path().join("file");
        fs::write(&file, "").unwrap();
        let permits = Permits::new(&file, Capacity { cores: 2, bytes: GB });
        assert!(permits.ask(job("a", 1), LATE).is_err() && permits.claims().is_err());
    }
}
