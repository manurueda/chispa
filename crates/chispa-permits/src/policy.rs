//! Who may start now, decided from what everybody can see.
//!
//! These functions read no clock and no file, so that every process that looks at the same table at
//! the same time reaches the same conclusion, and so that a test can cover a day in a millisecond.

use std::time::Duration;

use crate::Claim;
use crate::claim::State;

/// What there is to share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capacity {
    /// Cores that may be busy at once.
    pub cores: u32,
    /// Memory that all the jobs together may be expected to need, in bytes.
    pub bytes: u64,
}

/// How the system says that its memory is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pressure {
    /// There is room.
    Normal,
    /// There is room again, and there has been for this long.
    Eased(Duration),
    /// It has started to compress and to swap.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "only macOS says so"))]
    Warning,
    /// It is about to close programs.
    Critical,
}

/// How long order may hold back a build that is doing nothing else.
const LONG: Duration = Duration::from_secs(10);

/// How long memory may, if the job wants all of it. One that wants half of it waits half as long.
const LONGEST: Duration = Duration::from_secs(60);

/// How long there has to be room in memory before one more quarter of the machine goes back to work.
pub(crate) const STEP: Duration = Duration::from_secs(10);

/// What a request competes with, and for how much.
///
/// A permit is a small machine of its own for whatever asks for more inside it: that work is already
/// counted, and must not be counted twice. Whoever has been stopped while it waited, as with Ctrl-Z,
/// keeps its place but holds up nobody. And builds have one queue, and [the rest](crate::RESERVED) another.
pub(crate) fn rivals(
    me: &Claim,
    mut claims: Vec<Claim>,
    machine: Capacity,
    is_stopped: impl Fn(u32) -> bool,
) -> (Vec<Claim>, Capacity) {
    let room = |it: &Claim| (it.id, Capacity { cores: it.cores, bytes: it.bytes });
    let held: Vec<_> = claims.iter().filter(|it| it.is_held()).map(room).collect();
    // One that has outlived the permit it was in counts for itself.
    let outer = |it: &Claim| it.within.and_then(|id| held.iter().find(|outer| outer.0 == id));
    let place = outer(me);
    let is_in_line =
        |it: &Claim| it.is_reserved() == me.is_reserved() && !(it.goes_before(me) && is_stopped(it.process));
    claims.retain(|it| outer(it) == place && (it.is_held() || is_in_line(it)));
    (claims, place.map_or(machine, |it| it.1))
}

/// Whether a request may start now, next to what `others` hold and are waiting for. It may be one of them.
pub(crate) fn may_start(me: &Claim, others: &[Claim], capacity: Capacity, pressure: Pressure, now: Duration) -> bool {
    let held = || others.iter().filter(|it| it.is_held());
    let is_next = ahead(me, others).next().is_none();
    if held().next().is_none() {
        // To wait would free nothing, so whoever is next starts, whatever it needs.
        return is_next;
    }

    // The system gives the cores to whoever is not behind, so there is no need to wait for those. And there are always
    // compilers, so what wants half of the machine would never find it free. But any memory is as full as the rest.
    let leaves_me_cores =
        |it: &Claim| me.priority.is_awaited() && it.priority.gives_way() || me.is_reserved() && !it.is_reserved();
    let cores = held().filter(|it| !leaves_me_cores(it)).fold(me.cores, |sum, it| sum.saturating_add(it.cores));
    let bytes = held().fold(me.bytes, |sum, it| sum.saturating_add(it.bytes));
    let room = room(me, capacity, pressure);
    if is_next && cores <= room.cores && bytes <= room.bytes {
        return true;
    }

    // What follows is for a build that is doing nothing else.
    let mine = |it: &Claim| it.client == me.client;
    if held().any(mine) {
        return false;
    }

    // One that somebody is waiting for always has one job running, with a free core or without, unless that holds
    // up somebody who has waited for too long.
    let fits = bytes <= capacity.bytes;
    let overdue = |it: &Claim| now >= it.turn() + LONG;
    if me.priority.is_awaited() && pressure != Pressure::Critical && fits && !ahead(me, others).any(overdue) {
        return true;
    }

    // And in the end any build has one, whatever there is room for.
    let patience = if fits { LONG } else { patience(me, capacity, pressure) };
    now >= me.turn() + patience && !ahead(me, others).any(mine)
}

/// What all the jobs together may take, if this one is to be one of them.
fn room(me: &Claim, capacity: Capacity, pressure: Pressure) -> Capacity {
    // If memory is short, others that do not ask have taken a lot. With much less than half, whoever asks would be
    // slower than they are, and nobody would ask any more.
    let least = if me.priority.is_awaited() { 2 } else { 0 };
    let quarters = match pressure {
        Pressure::Normal => 4,
        // If everybody came back at once, they would all grow at once, and memory would be short again.
        Pressure::Eased(calm) => (calm.as_secs() / STEP.as_secs() + least).min(4),
        Pressure::Warning => least,
        Pressure::Critical => 0,
    };
    let cores = (u64::from(capacity.cores) * quarters).div_ceil(4) as u32;
    Capacity { cores, bytes: capacity.bytes.saturating_mul(quarters) / 4 }
}

/// How long a job that does not fit in memory waits. What is in the way may never end. But most of it does, so the
/// larger the job, the longer it waits.
fn patience(me: &Claim, capacity: Capacity, pressure: Pressure) -> Duration {
    match pressure {
        Pressure::Normal | Pressure::Eased(_) => LONGEST.mul_f64((me.bytes as f64 / capacity.bytes as f64).min(1.0)),
        Pressure::Warning | Pressure::Critical => LONGEST,
    }
}

/// The requests that go before this one.
fn ahead<'a>(me: &Claim, others: &'a [Claim]) -> impl Iterator<Item = &'a Claim> {
    others.iter().filter(move |it| !it.is_held() && it.goes_before(me))
}

/// The request that goes immediately before this one, if any is waiting.
pub(crate) fn before<'a>(me: &Claim, others: &'a [Claim]) -> Option<&'a Claim> {
    ahead(me, others).max_by_key(|it| (it.turn(), it.id.row))
}

/// How many threads a job may use, so that all the builds together fill the machine once, and not
/// once each. `None` if there is no other build as urgent: then what Cargo decided is right.
pub(crate) fn threads(me: &Claim, others: &[Claim], capacity: Capacity) -> Option<u32> {
    // What is less urgent runs on the cores that this one leaves, and takes nothing from it.
    let rivals = others.iter().filter(|it| it.priority <= me.priority);
    let mut builds: Vec<_> = rivals.map(|it| it.client).chain([me.client]).collect();
    builds.sort_unstable();
    builds.dedup();
    let builds = u32::try_from(builds.len()).unwrap_or(u32::MAX);
    let used = others.iter().filter(|it| it.client == me.client).fold(0, |sum: u32, it| match it.state {
        State::Held { threads } => sum.saturating_add(threads),
        State::Waiting => sum,
    });
    (builds > 1).then(|| (capacity.cores / builds).saturating_sub(used).max(me.cores))
}

#[cfg(test)]
mod tests {
    use Pressure::{Critical, Eased, Normal, Warning};
    use Priority::{Answer, Awaited, Background};

    use super::*;
    use crate::claim::Id;
    use crate::{Priority, RESERVED};

    const GB: u64 = 1 << 30;
    const MACHINE: Capacity = Capacity { cores: 4, bytes: 8 * GB };

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    /// One core and one GB, asked for urgently by this client at this second.
    fn asks(client: u32, second: u64) -> Claim {
        Claim {
            name: "job".into(),
            client,
            process: 1,
            cores: 1,
            bytes: GB,
            priority: Answer,
            state: State::Waiting,
            id: Id { arrived: at(second), row: 0 },
            within: None,
        }
    }

    fn holds(client: u32) -> Claim {
        Claim { state: State::Held { threads: 1 }, ..asks(client, 0) }
    }

    /// Four held cores, by one client.
    fn full() -> Vec<Claim> {
        vec![holds(1); 4]
    }

    fn starts(me: &Claim, others: &[Claim]) -> bool {
        may_start(me, others, MACHINE, Normal, me.id.arrived)
    }

    #[test]
    fn when_nothing_runs_waiting_would_free_nothing() {
        let huge = Claim { cores: 4, bytes: 8 * GB, ..asks(1, 0) };
        for pressure in [Normal, Warning, Critical] {
            assert!(may_start(&huge, &[], MACHINE, pressure, at(0)));
            assert!(may_start(&huge, &[asks(2, 5)], MACHINE, pressure, at(0)), "somebody else is only waiting");
        }
    }

    #[test]
    fn when_nothing_runs_the_next_one_starts_and_not_whoever_looks_first() {
        let queue = [Claim { priority: Background, ..asks(1, 0) }, asks(2, 1), asks(3, 2)];
        let starting: Vec<_> = queue.iter().filter(|it| may_start(it, &queue, MACHINE, Normal, at(60))).collect();
        assert_eq!(starting, [&queue[1]]);
    }

    #[test]
    fn a_build_that_is_running_waits_for_cores_and_for_memory() {
        assert!(starts(&asks(1, 0), &[holds(1), holds(1), holds(2)]));
        assert!(!starts(&asks(1, 0), &[holds(1), holds(1), holds(2), holds(2)]), "no core is free");
        assert!(!starts(&Claim { cores: 2, ..asks(1, 0) }, &[holds(1), holds(1), holds(2)]), "only one is");
        let large = Claim { bytes: 7 * GB, ..holds(2) };
        assert!(starts(&asks(1, 0), std::slice::from_ref(&large)), "it is the first job of build 1, and it fits");
        assert!(!starts(&asks(1, 0), &[large, holds(1)]), "9 GB do not fit in 8");
    }

    /// Half of the machine, for what is no build.
    fn reserves(second: u64) -> Claim {
        Claim { cores: 2, ..asks(RESERVED, second) }
    }

    #[test]
    fn what_is_no_build_waits_for_others_like_it_and_not_for_compilers() {
        let held = Claim { state: State::Held { threads: 2 }, ..reserves(0) };
        let mut others = full();
        for _ in 0..2 {
            assert!(starts(&reserves(5), &others), "there is room for two, whatever compilers do");
            others.push(held.clone());
        }
        assert!(!may_start(&reserves(5), &others, MACHINE, Normal, at(3600)), "the third one waits, however long");
        assert!(starts(&asks(2, 5), &others), "and a build has its one job");
    }

    #[test]
    fn what_is_no_build_has_a_queue_of_its_own() {
        let all = vec![holds(1), asks(2, 0), reserves(1)];
        let seen_by = |me: &Claim| rivals(me, all.clone(), MACHINE, |_| false).0;
        assert_eq!(seen_by(&asks(3, 5)), all[..2]);
        assert_eq!(seen_by(&reserves(5)), [holds(1), reserves(1)]);
    }

    #[test]
    fn every_build_may_run_one_job_even_with_no_core_free() {
        let mut others = full();
        others.push(asks(1, 0));
        assert!(starts(&asks(2, 5), &others));
        others.push(holds(2));
        assert!(!starts(&asks(2, 5), &others), "one, not two");
    }

    #[test]
    fn what_gives_way_leaves_its_cores_and_not_its_memory() {
        let behind = vec![Claim { priority: Background, ..holds(1) }; 4];
        let and = |more: &[Claim]| [&behind, more].concat();
        assert!(starts(&asks(2, 0), &and(&[holds(2)])), "it is not the first job of its build");
        assert!(starts(&Claim { priority: Awaited, ..asks(2, 0) }, &and(&[holds(2)])));
        assert!(!starts(&asks(2, 0), &and(&vec![holds(2); 4])), "four that do not give way");
        assert!(!starts(&asks(2, 0), &and(&[Claim { bytes: 4 * GB, ..holds(2) }])), "9 GB do not fit in 8");
        assert!(!starts(&Claim { priority: Background, ..asks(2, 0) }, &behind), "it gives way too");
        let in_front = vec![Claim { priority: Awaited, ..holds(1) }; 3];
        assert!(!starts(&asks(2, 0), &[&in_front[..], &[holds(2)]].concat()), "somebody waits for that one");
    }

    #[test]
    fn what_does_not_fit_waits_and_the_larger_it_is_the_longer() {
        let others = [Claim { bytes: 8 * GB, ..holds(1) }];
        let starts = |bytes, pressure, second| {
            may_start(&Claim { bytes, ..asks(2, 100) }, &others, MACHINE, pressure, at(second))
        };
        assert!(!starts(GB, Normal, 107) && starts(GB, Normal, 108), "an eighth of the memory, an eighth of a minute");
        assert!(!starts(8 * GB, Normal, 159) && starts(8 * GB, Normal, 160), "but what is in its way may never end");
        assert!(!starts(GB, Warning, 159) && starts(GB, Warning, 160), "memory is short already");
        assert!(!may_start(&asks(1, 100), &others, MACHINE, Normal, at(9999)), "its build is running already");
    }

    #[test]
    fn under_pressure_there_is_half_for_what_somebody_waits_for() {
        let starts = |me: &Claim, others: &[Claim]| may_start(me, others, MACHINE, Warning, at(0));
        assert!(starts(&asks(1, 0), &[holds(1)]), "two cores of four");
        assert!(!starts(&asks(1, 0), &[holds(1), holds(1)]));
        assert!(starts(&asks(2, 0), &[holds(1), holds(1)]), "every build may run one job");
        assert!(!starts(&asks(1, 0), &[Claim { bytes: 4 * GB, ..holds(1) }]), "5 GB of 8 are more than half");
        assert!(!starts(&Claim { priority: Background, ..asks(2, 0) }, &[holds(1)]));
    }

    #[test]
    fn after_a_shortage_the_machine_comes_back_a_quarter_at_a_time() {
        let starts = |me: &Claim, others: &[Claim], calm| may_start(me, others, MACHINE, Eased(at(calm)), at(0));
        let at_once = |priority, calm| {
            let me = Claim { priority, ..asks(1, 0) };
            (0..=4).take_while(|held| starts(&me, &vec![holds(1); *held], calm)).count()
        };
        assert_eq!([0, 9, 10, 19, 20, 9999].map(|calm| at_once(Answer, calm)), [2, 2, 3, 3, 4, 4]);
        assert_eq!([0, 19, 20, 30, 40, 9999].map(|calm| at_once(Background, calm)), [1, 1, 2, 3, 4, 4]);
        let large = [Claim { bytes: 7 * GB, ..holds(1) }];
        assert!(!starts(&asks(1, 0), &large, 19) && starts(&asks(1, 0), &large, 20), "and so does the memory");
    }

    /// For how many seconds of an hour memory is short, if there is always more to compile and each job takes in the
    /// end twice what was expected of it. `eased` says how the memory is when it was short so long ago.
    fn seconds_short(eased: fn(Duration) -> Pressure) -> usize {
        let (mut started, mut last) = (Vec::<u64>::new(), None);
        let is_short = |now: &u64| {
            started.retain(|it| now - it < 20);
            // Each one grows for ten seconds, and keeps what it has for another ten.
            let used = started.iter().map(|it| (now - it).min(10) * GB / 5).sum::<u64>();
            if used > 7 * GB {
                last = Some(*now);
            }
            let pressure = match last {
                None => Normal,
                Some(last) if last == *now => Warning,
                Some(last) => eased(at(now - last)),
            };
            while may_start(&asks(1, *now), &vec![holds(1); started.len()], MACHINE, pressure, at(*now)) {
                started.push(*now);
            }
            pressure == Warning
        };
        (0..3600).filter(is_short).count()
    }

    #[test]
    fn if_everybody_came_back_at_once_memory_would_be_short_again_and_again() {
        let (at_once, little_by_little) = (seconds_short(|_| Normal), seconds_short(Eased));
        println!("short for {at_once} seconds of an hour, and for {little_by_little}");
        assert!(3 * little_by_little < at_once, "{little_by_little} and {at_once}");
    }

    #[test]
    fn when_memory_is_nearly_gone_builds_keep_one_job_each_in_the_end() {
        let starts = |client, second| may_start(&asks(client, 0), &[holds(1)], MACHINE, Critical, at(second));
        assert!(!starts(2, 9) && starts(2, 10));
        assert!(!starts(1, 9999));
    }

    #[test]
    fn urgent_goes_first_and_then_who_came_first() {
        let place = |priority, second| Claim { priority, ..asks(1, second) };
        let queue = [place(Background, 1), place(Awaited, 2), place(Answer, 3), place(Answer, 4)];
        let next = |me: &Claim| before(me, &queue).map(|it| (it.priority, it.id.arrived));
        assert_eq!(next(&queue[2]), None);
        assert_eq!(next(&queue[3]), Some((Answer, at(3))));
        assert_eq!(next(&queue[1]), Some((Answer, at(4))));
        assert_eq!(next(&queue[0]), Some((Awaited, at(2))));
    }

    #[test]
    fn what_has_waited_long_enough_goes_before_what_is_urgent() {
        let old = Claim { priority: Background, ..asks(1, 100) };
        assert_eq!(before(&asks(1, 129), std::slice::from_ref(&old)), None);
        assert_eq!(before(&asks(1, 131), std::slice::from_ref(&old)), Some(&old));
    }

    #[test]
    fn who_is_not_next_does_not_take_what_is_free() {
        let large = Claim { bytes: 7 * GB, ..asks(1, 0) };
        let running = [holds(1), holds(1), large];
        assert!(!starts(&asks(1, 1), &running), "or the large one would never fit");
        assert!(starts(&asks(1, 1), &running[..2]));
    }

    #[test]
    fn first_jobs_do_not_overtake_who_has_waited_too_long() {
        let others = [holds(1), Claim { bytes: 8 * GB, ..asks(1, 0) }];
        assert!(may_start(&asks(2, 9), &others, MACHINE, Normal, at(9)));
        assert!(!may_start(&asks(2, 10), &others, MACHINE, Normal, at(10)), "let the machine empty for it");
        assert!(may_start(&asks(2, 10), &others, MACHINE, Normal, at(20)), "and yet nobody waits for ever");
    }

    #[test]
    fn what_nobody_is_waiting_for_does_not_squeeze_in() {
        let quiet = Claim { priority: Background, ..asks(2, 100) };
        let starts = |others: &[Claim], second| may_start(&quiet, others, MACHINE, Normal, at(second));
        assert!(starts(&full()[1..], 100), "a core is free");
        assert!(!starts(&full(), 139), "none is");
        assert!(starts(&full(), 140), "but it gets its turn in the end");
    }

    #[test]
    fn a_build_that_waited_too_long_starts_with_its_oldest_job() {
        let others = [Claim { bytes: 8 * GB, ..holds(1) }, asks(2, 0)];
        assert!(!may_start(&asks(2, 1), &others, MACHINE, Normal, at(90)));
        assert!(may_start(&asks(2, 1), &others[..1], MACHINE, Normal, at(90)));
    }

    #[test]
    fn asking_for_everything_does_not_overflow() {
        let all = Claim { cores: u32::MAX, bytes: u64::MAX, ..asks(1, 0) };
        assert!(!starts(&all, &[Claim { state: State::Held { threads: u32::MAX }, ..all.clone() }]));
        assert_eq!(
            threads(
                &all,
                &[Claim { state: State::Held { threads: u32::MAX }, ..all.clone() }, holds(1), holds(2)],
                MACHINE
            ),
            Some(u32::MAX)
        );
    }

    #[test]
    fn a_permit_is_a_small_machine_for_what_asks_inside_it() {
        let outer = Claim { cores: 2, bytes: 3 * GB, id: Id { arrived: at(1), row: 7 }, ..holds(1) };
        let inside = |claim| Claim { within: Some(outer.id), ..claim };
        let table = [outer.clone(), holds(2), inside(holds(3)), inside(asks(3, 5))];

        let (others, room) = rivals(&inside(asks(3, 6)), table.to_vec(), MACHINE, |_| false);
        assert_eq!(room, Capacity { cores: 2, bytes: 3 * GB });
        assert_eq!(others, table[2..], "only what is inside the same one");

        let (others, room) = rivals(&asks(4, 6), table.to_vec(), MACHINE, |_| false);
        assert_eq!(room, MACHINE);
        assert_eq!(others, table[..2], "what is inside is counted already");
    }

    #[test]
    fn what_outlives_the_permit_it_was_in_counts_for_itself() {
        let orphan = Claim { within: Some(Id { arrived: at(1), row: 7 }), ..holds(3) };
        let reused = Claim { id: Id { arrived: at(9), row: 7 }, ..holds(2) };
        let table = [orphan, reused];
        assert_eq!(rivals(&asks(4, 10), table.to_vec(), MACHINE, |_| false), (table.to_vec(), MACHINE));
    }

    #[test]
    fn who_is_stopped_while_it_waits_holds_up_nobody() {
        let by = |process, claim| Claim { process, ..claim };
        let table = [by(5, asks(1, 0)), by(6, asks(1, 1)), by(5, holds(1)), by(5, asks(1, 9))];
        let (others, _) = rivals(&asks(2, 2), table.to_vec(), MACHINE, |process| process == 5);
        assert_eq!(others, table[1..], "what it holds, it holds, and what comes after us does not matter");
    }

    #[test]
    fn what_nobody_waits_for_takes_no_threads_from_what_somebody_does() {
        let quiet = Claim { priority: Background, ..holds(2) };
        assert_eq!(threads(&asks(1, 0), std::slice::from_ref(&quiet), MACHINE), None);
        assert_eq!(threads(&Claim { state: State::Waiting, ..quiet }, &[holds(1)], MACHINE), Some(2));
    }

    #[test]
    fn builds_share_the_threads_and_one_alone_keeps_them_all() {
        let machine = Capacity { cores: 16, bytes: 48 * GB };
        assert_eq!(threads(&asks(1, 0), &[holds(1), asks(1, 0)], machine), None);
        assert_eq!(threads(&asks(1, 0), &[holds(2)], machine), Some(8));
        let four = [holds(2), asks(3, 0), holds(4)];
        assert_eq!(threads(&asks(1, 0), &four, machine), Some(4));
        let busy = [Claim { state: State::Held { threads: 3 }, ..holds(1) }, holds(1), holds(2)];
        assert_eq!(threads(&asks(1, 0), &busy, machine), Some(4), "8 for this build, and 4 are in use");
        let over = [Claim { state: State::Held { threads: 8 }, ..holds(1) }, holds(2)];
        assert_eq!(threads(&asks(1, 0), &over, machine), Some(1), "never less than what it asked for");
    }

    /// Six builds and what belongs to none for an hour, with more to do than fits every other minute. Everybody who
    /// waits looks at the table again and again in any order, as the processes do.
    #[test]
    fn in_a_long_day_nothing_is_exceeded_and_nobody_is_forgotten() {
        let mut dice = chispa_vandal::Dice(chispa_vandal::seed(7));
        let mut below = |limit| dice.roll(limit);
        let (mut table, mut started, mut longest) = (Vec::<Claim>::new(), 0, [0; 4]);
        let mut ends = std::collections::BTreeMap::new();
        for tick in 0..36_000 {
            let now = Duration::from_millis(100 * tick as u64);
            table.retain(|it| ends.get(&it.id).is_none_or(|end| *end > tick));
            if tick % 1_200 < 600 && below(4) == 0 {
                let priority = [Answer, Answer, Answer, Awaited, Background, Background][below(6)];
                let (cores, bytes) = [(1, GB), (1, GB), (1, 3 * GB), (3, 2 * GB), (9, 9 * GB)][below(5)];
                let id = Id { arrived: now, row: tick };
                table.push(Claim { name: String::new(), cores, bytes, priority, id, ..asks(below(7) as u32, 0) });
            }
            for _ in 0..table.len() {
                let index = below(table.len());
                let me = &table[index];
                let (others, _) = rivals(me, table.clone(), MACHINE, |_| false);
                if me.is_held() || !may_start(me, &others, MACHINE, Normal, now) {
                    continue;
                }
                let held = || table.iter().filter(|it| it.is_held());
                let waited = now - me.id.arrived;
                let first = held().all(|it| it.client != me.client);
                let bytes = held().map(|it| it.bytes).sum::<u64>() + me.bytes;
                let in_my_way = held().filter(|it| !(me.priority.is_awaited() && it.priority.gives_way()));
                let in_my_way = in_my_way.filter(|it| it.is_reserved() || !me.is_reserved());
                assert!(first || in_my_way.map(|it| it.cores).sum::<u32>() + me.cores <= MACHINE.cores);
                assert!(first && waited > at(7) || held().count() == 0 || bytes <= MACHINE.bytes);
                let longest = &mut longest[me.priority as usize];
                *longest = waited.as_secs().max(*longest);
                started += 1;
                ends.insert(me.id, tick + 1 + below(20));
                table[index].state = State::Held { threads: 1 };
            }
        }
        println!("{started} jobs started; the longest waits in seconds, by priority: {:?}", &longest[1..]);
        assert!(table.is_empty(), "everything that was asked for ran");
        assert!(longest[1] < 60 && longest[2] < 60 && longest[3] < 120, "{longest:?}");
    }
}
