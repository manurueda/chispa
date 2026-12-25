//! Whether timings mean anything on this machine right now.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::machine::{Conditions, Machine, Thermal, Vitals};

/// How much of the processors others can use while we measure. It is 2 of 16.
const OF_OTHERS: f64 = 2.0 / 16.0;

/// How often to look before we give up. That takes some minutes, as macOS does to read whatever was built a moment ago.
const LOOKS: usize = 60;

/// Waits until nobody else needs the processors, and says how many they still use. The load average does not tell: it
/// remembers what has ended, and it counts everybody who wakes up at the same moment, even if they do nearly nothing.
pub fn wait_until_quiet(machine: &dyn Machine, stop: &AtomicBool, say: &dyn Fn(&str)) -> Option<f64> {
    let mut busy = machine.busy();
    for look in 1..LOOKS {
        let Some(used) = busy.filter(|used| !is_quiet(*used, machine.cores())) else { break };
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if look == 1 {
            say(&format!(
                "others use {used:.1} processors: this waits until they have ended, for some minutes at most"
            ));
        }
        busy = machine.busy();
    }
    busy
}

fn is_quiet(busy: f64, cores: usize) -> bool {
    busy <= OF_OTHERS * cores as f64
}

/// Why not to measure now, if others use so many processors. If there is no reason, the machine is quiet.
pub fn problems(busy: Option<f64>, vitals: &Vitals, conditions: &Conditions, cores: usize) -> Vec<String> {
    let others = match busy {
        Some(busy) if is_quiet(busy, cores) => None,
        Some(busy) => Some(format!("others use {busy:.1} of the {cores} processors")),
        None => Some("nobody can tell how many processors others use".to_owned()),
    };
    let hot = (vitals.thermal > Some(Thermal::Nominal)).then(|| "the machine is hot and slows itself down".to_owned());
    others.into_iter().chain(hot).chain(problems_while_measuring(conditions)).collect()
}

/// The same while we measure, when the machine is busy and hot because of us.
pub fn problems_while_measuring(conditions: &Conditions) -> Vec<String> {
    let found = [
        (conditions.plugged_in == Some(false), "it runs on battery"),
        (conditions.plugged_in.is_none(), "nobody can tell whether it runs on battery"),
        (conditions.low_power == Some(true), "low power mode is on"),
        (conditions.low_power.is_none(), "nobody can tell whether low power mode is on"),
        (conditions.lid_open == Some(false), "the lid is closed"),
        (conditions.low_priority == Some(true), "this process has low priority, and so has everything it starts"),
    ];
    found.into_iter().filter(|(found, _)| *found).map(|(_, problem)| problem.to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::Path;
    use std::sync::Mutex;

    use super::*;

    fn quiet() -> (Vitals, Conditions) {
        let vitals = Vitals {
            load: Some(33.0),
            swap_bytes: Some(1 << 30),
            compressor_bytes: Some(0),
            thermal: Some(Thermal::Nominal),
        };
        let conditions = Conditions {
            plugged_in: Some(true),
            low_power: Some(false),
            lid_open: Some(true),
            low_priority: Some(false),
        };
        (vitals, conditions)
    }

    #[test]
    fn a_quiet_machine_is_ready() {
        let (vitals, conditions) = quiet();
        assert_eq!(problems(Some(1.9), &vitals, &conditions, 16), [""; 0], "whatever the load average remembers");
        let desktop = Conditions { lid_open: None, ..conditions };
        assert_eq!(problems(Some(1.9), &vitals, &desktop, 16), [""; 0]);
    }

    #[test]
    fn unplugging_it_half_way_is_noticed() {
        let (_, conditions) = quiet();
        assert_eq!(problems_while_measuring(&conditions), [""; 0]);
        let unplugged = Conditions { plugged_in: Some(false), ..conditions };
        assert!(problems_while_measuring(&unplugged)[0].contains("battery"));
    }

    #[test]
    fn each_thing_that_spoils_timings_is_named() {
        let (vitals, conditions) = quiet();
        for (busy, cores, because) in
            [(Some(2.1), 16, "2.1 of the 16"), (Some(1.9), 8, "1.9 of the 8"), (None, 16, "tell")]
        {
            let problems = problems(busy, &vitals, &conditions, cores);
            assert!(problems.len() == 1 && problems[0].contains(because), "{because}: {problems:?}");
        }
        for (vitals, conditions, because) in [
            (Vitals { thermal: Some(Thermal::Heavy), ..vitals }, conditions, "hot"),
            (vitals, Conditions { plugged_in: Some(false), ..conditions }, "battery"),
            (vitals, Conditions { plugged_in: None, ..conditions }, "battery"),
            (vitals, Conditions { low_power: Some(true), ..conditions }, "low power"),
            (vitals, Conditions { low_power: None, ..conditions }, "low power"),
            (vitals, Conditions { lid_open: Some(false), ..conditions }, "lid"),
            (vitals, Conditions { low_priority: Some(true), ..conditions }, "priority"),
        ] {
            let problems = problems(Some(0.0), &vitals, &conditions, 16);
            assert!(problems.len() == 1 && problems[0].contains(because), "{because}: {problems:?}");
        }
    }

    /// Others use so many processors, one number for each look, and then always the last one.
    struct Others(Mutex<Vec<f64>>);

    impl Machine for Others {
        fn vitals(&self) -> Vitals {
            quiet().0
        }

        fn conditions(&self) -> Conditions {
            quiet().1
        }

        fn busy(&self) -> Option<f64> {
            let mut looks = self.0.lock().unwrap();
            if looks.len() > 1 { Some(looks.remove(0)) } else { looks.first().copied() }
        }

        fn cores(&self) -> usize {
            16
        }

        fn disk_used(&self, _: &Path) -> Option<u64> {
            None
        }
    }

    #[test]
    fn it_waits_for_what_others_are_ending_and_says_so_once_but_not_for_ever() {
        for (looks, stop, last, told) in [
            (vec![0.2, 9.0], false, 0.2, 0),
            (vec![9.0, 8.0, 0.3, 7.0], false, 0.3, 1),
            (vec![9.0], false, 9.0, 1),
            (vec![9.0, 0.1], true, 9.0, 0),
        ] {
            let said = RefCell::new(Vec::new());
            let say = |text: &str| said.borrow_mut().push(text.to_owned());
            let busy = wait_until_quiet(&Others(Mutex::new(looks)), &AtomicBool::new(stop), &say);
            assert_eq!((busy, said.into_inner().len()), (Some(last), told));
        }
    }
}
