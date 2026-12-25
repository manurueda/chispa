//! What the machine is doing: whatever can spoil a sample, read before and after it.

use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::sys;

/// How long to look at the processors to know what others do with them.
const LOOK: Duration = Duration::from_secs(5);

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

/// The volume where a directory is, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disk {
    /// What is in use. Files that share their blocks, as clones do, count once.
    pub used: u64,
    /// What there is room for.
    pub free: u64,
}

impl Disk {
    /// How it is right now.
    pub fn of(directory: &Path, ask: Ask) -> Option<Self> {
        let table = ask(&["df", "-Pk", directory.to_str()?])?;
        let columns: Vec<&str> = table.lines().nth(1)?.split_whitespace().collect();
        // The first two are the name of the device and its size.
        let bytes = |column: usize| Some(columns.get(column)?.parse::<u64>().ok()? * 1024);
        Some(Self { used: bytes(2)?, free: bytes(3)? })
    }

    /// How it is once everything has been written. What is deleted takes a while to be free, so it asks until nothing
    /// changes any more.
    pub fn at_rest(directory: &Path, ask: Ask) -> Option<Self> {
        ask(&["sync"]);
        let mut last = Self::of(directory, ask)?;
        for _ in 0..50 {
            thread::sleep(Duration::from_millis(100));
            let now = Self::of(directory, ask)?;
            // The system itself is always writing something.
            if now.used.abs_diff(last.used) < 1 << 20 {
                return Some(now);
            }
            last = now;
        }
        Some(last)
    }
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
    /// How many processors others use while we do nothing. Takes some seconds.
    fn busy(&self) -> Option<f64>;
    /// Processors, fast and slow.
    fn cores(&self) -> usize;
    /// What is in use on the disk where a directory is, in bytes, once everything has been written.
    fn disk_used(&self, directory: &Path) -> Option<u64>;
}

/// The one we run on.
#[derive(Debug, Clone, Copy)]
pub struct ThisMachine;

impl Machine for ThisMachine {
    fn vitals(&self) -> Vitals {
        Vitals {
            load: sys::load(),
            swap_bytes: sys::swap(),
            compressor_bytes: sys::compressed(),
            thermal: sys::thermal_level().and_then(Thermal::of_level),
        }
    }

    fn conditions(&self) -> Conditions {
        if cfg!(target_os = "macos") { Conditions::read(&ask) } else { Conditions::of_linux(&ask) }
    }

    fn busy(&self) -> Option<f64> {
        at_work(LOOK)
    }

    fn cores(&self) -> usize {
        std::thread::available_parallelism().map_or(1, |it| it.get())
    }

    fn disk_used(&self, directory: &Path) -> Option<u64> {
        Disk::at_rest(directory, &ask).map(|it| it.used)
    }
}

/// How many processors are at work, in all this time together.
fn at_work(time: Duration) -> Option<f64> {
    let (before, began) = (sys::machine_cpu()?, Instant::now());
    thread::sleep(time);
    let used = sys::machine_cpu()?.saturating_sub(before);
    Some(used.as_secs_f64() / began.elapsed().as_secs_f64())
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
        // Newer machines have three modes, and the first is the low one. Virtual ones have none, and say so.
        let has_none = || ask(&["pmset", "-g", "cap"]).filter(|it| !it.is_empty() && !it.contains("lowpowermode"));
        let low_power = setting("lowpowermode").or_else(|| setting("powermode")).map(|mode| mode == 1);
        let low_power = low_power.or_else(|| has_none().map(|_| false));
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

    /// The same on Linux. What has no battery is always plugged in, and what has no modes of power is never in the low
    /// one.
    pub fn of_linux(ask: Ask) -> Self {
        let batteries = ask(&["sh", "-c", "cat /sys/class/power_supply/*/status 2>/dev/null; true"]);
        let mode = ask(&["sh", "-c", "cat /sys/firmware/acpi/platform_profile 2>/dev/null; true"]);
        let nice = ask(&["ps", "-o", "nice=", "-p", &std::process::id().to_string()]);
        Self {
            plugged_in: batteries.map(|it| !it.contains("Discharging")),
            low_power: mode.map(|it| it == "low-power"),
            lid_open: None,
            low_priority: nice.and_then(|it| Some(it.trim().parse::<i32>().ok()? > 0)),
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
    fn a_virtual_mac_has_no_low_power_mode_and_one_that_says_nothing_may_have_it() {
        let read = |modes: Option<&'static str>| {
            Conditions::read(&move |command| match command {
                ["pmset", "-g", "cap"] => modes.map(str::to_owned),
                ["pmset", "-g"] => Some("System-wide power settings:\n womp                 1".into()),
                _ => None,
            })
        };
        assert_eq!(read(Some("Capabilities for AC Power:\n sleep\n womp")).low_power, Some(false));
        assert_eq!(read(Some("Capabilities for AC Power:\n sleep\n lowpowermode")).low_power, None);
        assert_eq!([read(Some("")).low_power, read(None).low_power], [None, None]);
    }

    #[test]
    fn a_server_with_linux_is_read_right_and_so_is_a_laptop() {
        let read = |batteries: &'static str, mode: &'static str, nice: &'static str| {
            Conditions::of_linux(&move |command| match command {
                ["sh", "-c", script] if script.contains("power_supply") => Some(batteries.into()),
                ["sh", "-c", _] => Some(mode.into()),
                _ => Some(nice.into()),
            })
        };
        let good =
            Conditions { plugged_in: Some(true), low_power: Some(false), lid_open: None, low_priority: Some(false) };
        assert_eq!(read("", "", "  0"), good);
        assert_eq!(read("Full\nCharging", "performance", "  0"), good);
        let bad =
            Conditions { plugged_in: Some(false), low_power: Some(true), lid_open: None, low_priority: Some(true) };
        assert_eq!(read("Discharging", "low-power", " 10"), bad);
        assert_eq!(Conditions::of_linux(&|_| None), Conditions::default());
    }

    #[test]
    fn the_disk_is_read_when_it_has_stopped_changing() {
        let used = std::cell::RefCell::new(vec![5_000, 5_100, 90_000, 200_000]);
        let ask = |command: &[&str]| match command {
            ["sync"] => Some(String::new()),
            ["df", "-Pk", "/work"] => {
                let mut used = used.borrow_mut();
                let now = if used.len() > 1 { used.pop()? } else { used[0] };
                Some(format!(
                    "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/x 900000 {now} 2048 77% /"
                ))
            }
            _ => None,
        };
        assert_eq!(Disk::at_rest(Path::new("/work"), &ask), Some(Disk { used: 5_000 * 1024, free: 2048 * 1024 }));
        assert_eq!(Disk::of(Path::new("/work"), &|_| None), None);
    }

    #[test]
    fn a_machine_has_no_more_at_work_than_it_has_processors() {
        let (busy, all) = (at_work(Duration::from_secs(1)).unwrap(), ThisMachine.cores() as f64);
        // It counts in ticks, so it can say a little more.
        assert!((0.0..=all * 1.1).contains(&busy), "{busy} of {all}");
    }

    #[test]
    fn this_machine_knows_how_it_is() {
        let (vitals, conditions) = (ThisMachine.vitals(), ThisMachine.conditions());
        assert!(vitals.load.is_some() && vitals.swap_bytes.is_some(), "{vitals:?}");
        assert!(conditions.plugged_in.is_some() && conditions.low_power.is_some(), "{conditions:?}");
        assert_eq!(vitals.thermal.is_some(), cfg!(target_os = "macos"), "{vitals:?}");
        assert!(ThisMachine.disk_used(&std::env::temp_dir()) > Some(0));
    }
}
