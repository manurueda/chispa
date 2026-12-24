//! Whether timings mean anything on this machine right now.

use crate::machine::{Conditions, Thermal, Vitals};

/// The highest load average that is quiet enough, for each core. It is 2.0 with 16 of them.
const LOAD_PER_CORE: f64 = 2.0 / 16.0;

/// Why not to measure now. If there is no reason, the machine is quiet.
pub fn problems(vitals: &Vitals, conditions: &Conditions, cores: usize) -> Vec<String> {
    let quiet = LOAD_PER_CORE * cores as f64;
    let load = match vitals.load {
        Some(load) if load <= quiet => None,
        Some(load) => Some(format!("the load average is {load:.1}, and above {quiet:.1} timings mean nothing here")),
        None => Some("the load average cannot be read".to_owned()),
    };
    let hot = (vitals.thermal > Some(Thermal::Nominal)).then(|| "the machine is hot and slows itself down".to_owned());
    load.into_iter().chain(hot).chain(problems_while_measuring(conditions)).collect()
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
    use super::*;

    fn quiet() -> (Vitals, Conditions) {
        let vitals = Vitals {
            load: Some(1.9),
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
        assert_eq!(problems(&vitals, &conditions, 16), [""; 0]);
        assert_eq!(problems(&vitals, &Conditions { lid_open: None, ..conditions }, 16), [""; 0], "a desktop");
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
        for (vitals, conditions, cores, because) in [
            (Vitals { load: Some(2.1), ..vitals }, conditions, 16, "2.1"),
            (vitals, conditions, 8, "1.9"),
            (Vitals { load: None, ..vitals }, conditions, 16, "load average"),
            (Vitals { thermal: Some(Thermal::Heavy), ..vitals }, conditions, 16, "hot"),
            (vitals, Conditions { plugged_in: Some(false), ..conditions }, 16, "battery"),
            (vitals, Conditions { plugged_in: None, ..conditions }, 16, "battery"),
            (vitals, Conditions { low_power: Some(true), ..conditions }, 16, "low power"),
            (vitals, Conditions { low_power: None, ..conditions }, 16, "low power"),
            (vitals, Conditions { lid_open: Some(false), ..conditions }, 16, "lid"),
            (vitals, Conditions { low_priority: Some(true), ..conditions }, 16, "priority"),
        ] {
            let problems = problems(&vitals, &conditions, cores);
            assert!(problems.len() == 1 && problems[0].contains(because), "{because}: {problems:?}");
        }
    }
}
