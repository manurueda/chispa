//! What each client does: when it builds, and after which edit.
//!
//! A loop that builds again as soon as it can hides the queue, because a system that is stuck is not asked
//! for anything meanwhile. So there are clients that think between builds, as people and agents do, and
//! clients that ask on a schedule, whose waiting counts from the moment they should have been served.

use std::time::Duration;

use crate::clock::Clock;
use crate::random::Random;
use crate::trace::{Build, Kind, Outcome, Trace};

/// One build that a client asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// When.
    pub due: Due,
    /// What it changes before, by its position in the scenario. Nothing, if it builds again what it had.
    pub edit: Option<usize>,
    /// Makes an edit that varies different from every other.
    pub number: u64,
    /// It gives up after this long, because something newer matters more.
    pub gives_up: Option<Duration>,
}

/// The turns of each client.
pub type Turns = Vec<Vec<Turn>>;

/// When a build is due.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Due {
    /// This long after the last one ended.
    After(Duration),
    /// At this moment, counted from the start, even if the last one has not ended.
    At(Duration),
}

/// Clients that wait a random while after each build. The waits are those of a trace.
pub fn closed(clients: usize, builds: usize, edits: usize, waits: &[f64], random: &mut Random) -> Turns {
    let mut wait =
        |_| Due::After(Duration::from_secs_f64(waits.get(random.below(waits.len())).copied().unwrap_or(0.0)));
    turns(clients, builds, edits, &mut wait)
}

/// Clients that build on a schedule, evenly spread.
pub fn open(clients: usize, builds: usize, edits: usize, every: Duration) -> Turns {
    turns(clients, builds, edits, &mut |place: Place| {
        Due::At(every * place.build as u32 + every * place.client as u32 / clients as u32)
    })
}

/// Which client, and which of its builds.
#[derive(Clone, Copy)]
struct Place {
    client: usize,
    build: usize,
}

fn turns(clients: usize, builds: usize, edits: usize, due: &mut dyn FnMut(Place) -> Due) -> Turns {
    let mut turn = |client, build| Turn {
        due: due(Place { client, build }),
        edit: (client + build).checked_rem(edits),
        number: (client * builds + build) as u64,
        gives_up: None,
    };
    (0..clients).map(|client| (0..builds).map(|build| turn(client, build)).collect()).collect()
}

/// Clients that repeat what others did: the same kinds of edit with the same waits.
/// `edits` are the names of those we have.
pub fn replay(trace: &Trace, edits: &[&str]) -> Result<Turns, String> {
    let position = |kind: Kind| {
        let name = format!("{kind:?}");
        edits.iter().position(|edit| *edit == name).ok_or(format!("the trace has {name}, and the scenario does not"))
    };
    let mut number = 0..;
    let mut turns_of = |client| {
        let waits = trace.think_of(client).into_iter().map(|wait| Due::After(Duration::from_secs_f64(wait)));
        let first = trace.of(client).take(1).map(|build| Due::At(Duration::from_secs_f64(build.at)));
        let due = first.chain(waits);
        let turn = |(build, due): (&Build, Due)| {
            let gives_up = (build.result == Outcome::Superseded).then(|| Duration::from_secs_f64(build.seconds));
            let edit = build.edit.map(position).transpose()?;
            Ok(Turn { due, edit, number: number.next().unwrap_or(0), gives_up })
        };
        trace.of(client).zip(due).map(turn).collect()
    };
    trace.clients().into_iter().map(&mut turns_of).collect()
}

/// Lives the turns of one client. `build` gets the moment at which it was due if that is where its
/// latency starts, and says when it ended.
pub fn live<E>(
    turns: &[Turn],
    clock: &dyn Clock,
    mut build: impl FnMut(&Turn, Option<Duration>) -> Result<Duration, E>,
) -> Result<(), E> {
    let mut began = clock.now();
    let mut ended = began;
    for turn in turns {
        let (due, starts_latency) = match turn.due {
            Due::After(wait) => (ended + wait, None),
            Due::At(moment) => (began + moment, Some(began + moment)),
        };
        clock.wait_until(due);
        ended = build(turn, starts_latency)?;
        // Whatever came after that was our work and not that of the client, so its schedule waits for us.
        began += clock.now().saturating_sub(ended);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    struct Fake(Mutex<Duration>);

    impl Clock for Fake {
        fn now(&self) -> Duration {
            *self.0.lock().unwrap()
        }

        fn wait_until(&self, then: Duration) {
            let mut now = self.0.lock().unwrap();
            *now = (*now).max(then);
        }
    }

    const fn s(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    /// Lives some turns with builds that take this long. Gives when each one started and how late it ended.
    fn lived(turns: &[Turn], takes: Duration) -> Vec<(Duration, Option<Duration>)> {
        lived_and_checked(turns, takes, s(0))
    }

    /// The same, when we spend some time after each build.
    fn lived_and_checked(turns: &[Turn], takes: Duration, ours: Duration) -> Vec<(Duration, Option<Duration>)> {
        // It does not start at zero: nobody may count on that.
        let clock = Fake(Mutex::new(s(1000)));
        let mut lived = Vec::new();
        live::<()>(turns, &clock, |_, due| {
            let (started, ended) = (clock.now(), clock.now() + takes);
            lived.push((started - s(1000), due.map(|due| ended - due)));
            clock.wait_until(ended + ours);
            Ok(ended)
        })
        .unwrap();
        lived
    }

    #[test]
    fn on_a_schedule_waiting_for_the_last_build_counts() {
        let turns = open(1, 3, 1, s(10));
        assert_eq!(lived(&turns[0], s(4)), [(s(0), Some(s(4))), (s(10), Some(s(4))), (s(20), Some(s(4)))]);
        assert_eq!(lived(&turns[0], s(25)), [(s(0), Some(s(25))), (s(25), Some(s(40))), (s(50), Some(s(55)))]);
    }

    #[test]
    fn a_schedule_does_not_ask_for_everything_at_once() {
        let turns = open(4, 2, 3, s(20));
        let first: Vec<Due> = turns.iter().map(|turns| turns[0].due).collect();
        assert_eq!(first, [Due::At(s(0)), Due::At(s(5)), Due::At(s(10)), Due::At(s(15))]);
        assert_eq!(turns[3][1].due, Due::At(s(35)));
    }

    #[test]
    fn who_thinks_waits_after_each_build() {
        let turns = closed(1, 3, 1, &[7.0], &mut Random::new(1));
        assert_eq!(lived(&turns[0], s(25)), [(s(7), None), (s(39), None), (s(71), None)]);
    }

    /// Checking a result is our work. A client does not know that we do it.
    #[test]
    fn what_we_do_after_a_build_makes_nobody_late() {
        let turns = open(1, 3, 1, s(10));
        let quick = lived_and_checked(&turns[0], s(4), s(8));
        assert_eq!(quick, [(s(0), Some(s(4))), (s(18), Some(s(4))), (s(36), Some(s(4)))]);
        let slow = lived_and_checked(&turns[0], s(25), s(8));
        assert_eq!(slow, [(s(0), Some(s(25))), (s(33), Some(s(40))), (s(66), Some(s(55)))]);
        let turns = closed(1, 3, 1, &[7.0], &mut Random::new(1));
        assert_eq!(lived_and_checked(&turns[0], s(25), s(4)), [(s(7), None), (s(39), None), (s(71), None)]);
        assert_eq!(lived_and_checked(&turns[0], s(25), s(9)), [(s(7), None), (s(41), None), (s(75), None)]);
    }

    #[test]
    fn waits_come_from_the_trace_and_differ_between_clients() {
        let waits = [1.0, 2.0, 3.0, 5.0, 8.0];
        let turns = closed(3, 20, 2, &waits, &mut Random::new(1));
        assert_eq!(turns.iter().map(Vec::len).collect::<Vec<_>>(), [20; 3]);
        let all_from_the_trace = turns
            .iter()
            .flatten()
            .all(|turn| waits.iter().any(|wait| turn.due == Due::After(Duration::from_secs_f64(*wait))));
        assert!(all_from_the_trace);
        assert_ne!(
            turns[0].iter().map(|it| it.due).collect::<Vec<_>>(),
            turns[1].iter().map(|it| it.due).collect::<Vec<_>>()
        );
        assert_eq!(turns, closed(3, 20, 2, &waits, &mut Random::new(1)));
    }

    #[test]
    fn no_two_builds_make_the_same_change() {
        for turns in [closed(3, 4, 2, &[1.0], &mut Random::new(1)), open(3, 4, 2, s(1))] {
            let numbers: std::collections::BTreeSet<u64> = turns.iter().flatten().map(|it| it.number).collect();
            assert_eq!(numbers, (0..12).collect());
            let edits = |client: usize| turns[client].iter().map(|it| it.edit).collect::<Vec<_>>();
            assert_eq!((edits(0), edits(1)), ([0, 1, 0, 1].map(Some).to_vec(), [1, 0, 1, 0].map(Some).to_vec()));
        }
        assert_eq!(open(1, 1, 0, s(1))[0][0].edit, None, "there is nothing to edit");
    }

    const TRACE: &str = r#"{"trace": 1}
{"at": 5.0, "client": 3, "edit": "E2", "lines": 2, "crate": 3, "command": "test", "result": "passed", "seconds": 4.0}
{"at": 6.0, "client": 8, "edit": "E1", "lines": 1, "crate": 0, "command": "check", "result": "superseded", "seconds": 2.0}
{"at": 8.0, "client": 8, "edit": "E1", "lines": 1, "crate": 0, "command": "check", "result": "passed", "seconds": 1.0}
{"at": 12.0, "client": 3, "edit": null, "lines": 0, "crate": null, "command": "test", "result": "failed", "seconds": 1.0}
"#;

    #[test]
    fn a_trace_is_repeated_with_its_rhythm() {
        let turns = replay(&Trace::read(TRACE).unwrap(), &["E1", "E2"]).unwrap();
        assert_eq!(turns.len(), 2);
        let turn = |due, edit, number, gives_up| Turn { due, edit, number, gives_up };
        assert_eq!(turns[0], [turn(Due::At(s(5)), Some(1), 0, None), turn(Due::After(s(3)), None, 1, None)]);
        assert_eq!(turns[1], [turn(Due::At(s(6)), Some(0), 2, Some(s(2))), turn(Due::After(s(0)), Some(0), 3, None)]);
        // The first one is late because the clock says so and not because somebody else was slow.
        assert_eq!(lived(&turns[0], s(10)), [(s(5), Some(s(10))), (s(18), None)]);
    }

    #[test]
    fn a_trace_with_an_edit_that_we_do_not_have_cannot_be_repeated() {
        let error = replay(&Trace::read(TRACE).unwrap(), &["E1"]).unwrap_err();
        assert!(error.contains("E2"), "{error}");
    }

    #[test]
    fn a_client_stops_at_the_first_error() {
        let turns = open(1, 3, 1, s(1));
        let mut times = 0;
        let result = live(&turns[0], &Fake(Mutex::new(s(0))), |_, _| {
            times += 1;
            Err("broken")
        });
        assert_eq!((result, times), (Err("broken"), 1));
    }
}
