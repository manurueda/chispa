//! What the machine is doing: whatever can spoil a sample, read before and after it.

use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::sys;

/// Runs a program and gives back what it says, if it can be run and ends well.
pub type Ask<'a> = &'a dyn Fn(&[&str]) -> Option<String>;

/// What changes from one second to the next. What cannot be read is `None`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vitals {
    /// Load average of the last minute.
    pub load: Option<f64>,
    /// Memory that has been written to disk because it did not fit.
    pub swap_bytes: Option<u64>,
    /// Memory that holds compressed memory.
    pub compressor_bytes: Option<u64>,
    /// How hot it is.
    pub thermal: Option<Thermal>,
}

/// How much the machine slows itself down to cool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum Thermal {
    Nominal,
    Moderate,
    Heavy,
    Trapping,
    Sleeping,
}

/// How the machine is set up while we measure. What cannot be read is `None`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Conditions {
    /// Plugged in, rather than on battery.
    pub plugged_in: Option<bool>,
    /// Low power mode.
    pub low_power: Option<bool>,
    /// The lid. A desktop has none.
    pub lid_open: Option<bool>,
    /// We run with less priority than a normal program, and so will all that we start.
    pub low_priority: Option<bool>,
}

/// A machine that can be asked how it is.
pub trait Machine: Sync {
    /// How it is right now. Cheap enough to ask around every sample.
    fn vitals(&self) -> Vitals;
    /// How it is set up. Takes some milliseconds.
    fn conditions(&self) -> Conditions;
    /// Processors, fast and slow.
    fn cores(&self) -> usize;
}

/// The one we run on.
#[derive(Debug, Clone, Copy)]
pub struct ThisMachine;

impl Machine for ThisMachine {
    fn vitals(&self) -> Vitals {
        // `vm.swapusage` is a structure of the kernel. The memory in use is its third number.
        let swap = sys::sysctl(c"vm.swapusage");
        Vitals {
            load: sys::load(),
            swap_bytes: swap.and_then(|it| number(it.get(16..24)?)),
            compressor_bytes: sys::sysctl(c"vm.compressor_bytes_used").and_then(|it| number(&it)),
            thermal: sys::thermal_level().and_then(Thermal::of_level),
        }
    }

    fn conditions(&self) -> Conditions {
        Conditions::read(&ask)
    }

    fn cores(&self) -> usize {
        std::thread::available_parallelism().map_or(1, |it| it.get())
    }
}

impl Thermal {
    /// The levels of `OSThermalNotification.h` on macOS.
    fn of_level(level: u64) -> Option<Self> {
        let levels = [Self::Nominal, Self::Moderate, Self::Heavy, Self::Trapping, Self::Sleeping];
        levels.get(usize::try_from(level).ok()?).copied()
    }
}

impl Conditions {
    /// Asks the programs that know.
    pub fn read(ask: Ask) -> Self {
        let settings = ask(&["pmset", "-g"]).unwrap_or_default();
        let setting =
            |name| settings.lines().find_map(|line| line.trim().strip_prefix(name)?.trim().parse::<u32>().ok());
        // Newer machines have three modes, and the first is the low one.
        let low_power = setting("lowpowermode").or_else(|| setting("powermode")).map(|mode| mode == 1);
        let lid = ask(&["ioreg", "-r", "-k", "AppleClamshellState", "-d", "1"]).unwrap_or_default();
        let closed = lid.lines().find_map(|line| line.trim().strip_prefix("\"AppleClamshellState\" = "));
        let priority = ask(&["ps", "-o", "nice=,pri=", "-p", &std::process::id().to_string()]);
        Self {
            plugged_in: ask(&["pmset", "-g", "batt"]).map(|power| power.contains("AC Power")),
            low_power,
            lid_open: closed.map(|closed| closed == "No"),
            low_priority: priority.and_then(|it| is_low(&it)),
        }
    }
}

/// Reads "nice, priority". A normal program has 0 and 31, and what macOS runs in the background 20 or 4.
fn is_low(priority: &str) -> Option<bool> {
    let mut numbers = priority.split_whitespace().map(str::parse::<i32>);
    let (nice, priority) = (numbers.next()?.ok()?, numbers.next()?.ok()?);
    Some(nice > 0 || priority <= 20)
}

/// Runs a program of this machine.
pub fn ask(command: &[&str]) -> Option<String> {
    let output = Command::new(command.first()?).args(&command[1..]).output().ok().filter(|it| it.status.success())?;
    let said = [output.stdout, output.stderr].concat();
    Some(String::from_utf8_lossy(&said).trim().to_owned())
}

fn number(bytes: &[u8]) -> Option<u64> {
    match *bytes {
        [a, b, c, d] => Some(u32::from_ne_bytes([a, b, c, d]).into()),
        _ => Some(u64::from_ne_bytes(bytes.try_into().ok()?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conditions(batt: &str, settings: &str, lid: &str, nice: &str) -> Conditions {
        Conditions::read(&|command| match command {
            ["pmset", "-g", "batt"] => Some(batt.into()),
            ["pmset", "-g"] => Some(settings.into()),
            ["ioreg", ..] => Some(lid.into()),
            ["ps", ..] => Some(nice.into()),
            _ => None,
        })
    }

    #[test]
    fn a_laptop_on_the_desk_is_read_right() {
        let read = conditions(
            "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged;",
            "System-wide power settings:\n powermode            2\n womp                 1",
            "    \"AppleClamshellState\" = No",
            " 0  31",
        );
        let good = Conditions {
            plugged_in: Some(true),
            low_power: Some(false),
            lid_open: Some(true),
            low_priority: Some(false),
        };
        assert_eq!(read, good);
    }

    #[test]
    fn low_power_has_two_names_and_a_desktop_has_no_lid() {
        let read = |settings| conditions("Now drawing from 'Battery Power'", settings, "", "10  31");
        for settings in [" powermode            1", " lowpowermode         1"] {
            let expected =
                Conditions { plugged_in: Some(false), low_power: Some(true), lid_open: None, low_priority: Some(true) };
            assert_eq!(read(settings), expected);
        }
        assert_eq!(read(" lowpowermode         0").low_power, Some(false));
        assert_eq!(read(" womp                 1").low_power, None);
    }

    #[test]
    fn a_background_job_has_low_priority_even_if_it_is_not_nice() {
        assert_eq!(
            [" 0  31", " 0  20", " 0   4", "10  31", "?"].map(is_low),
            [Some(false), Some(true), Some(true), Some(true), None]
        );
    }

    #[test]
    fn what_cannot_be_read_is_not_made_up() {
        assert_eq!(Conditions::read(&|_| None), Conditions::default());
        assert_eq!(ask(&["no-such-program-anywhere"]), None);
        assert_eq!(ask(&["false"]), None);
    }

    #[test]
    fn numbers_of_the_kernel_come_in_two_sizes() {
        assert_eq!(number(&7_u32.to_ne_bytes()), Some(7));
        assert_eq!(number(&(1_u64 << 40).to_ne_bytes()), Some(1 << 40));
        assert_eq!(number(&[1, 2, 3]), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn this_machine_knows_how_it_is() {
        let vitals = ThisMachine.vitals();
        assert!(vitals.load.is_some() && vitals.thermal.is_some(), "{vitals:?}");
        assert!(vitals.swap_bytes.unwrap() < 1 << 50 && vitals.compressor_bytes.unwrap() < 1 << 50, "{vitals:?}");
        assert!(ThisMachine.conditions().plugged_in.is_some());
    }
}
