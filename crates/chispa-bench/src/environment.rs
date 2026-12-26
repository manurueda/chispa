//! Where something was measured: what another person needs to know to disagree.
//!
//! What cannot be read says so. Serial numbers and names of people or computers are never asked for.

use std::path::Path;

use serde_json::{Map, Value, json};
use toml::Table;

use crate::machine::{Ask, Conditions, Disk, Vitals};

/// What a field says when nobody could tell.
pub const UNREADABLE: &str = "cannot be read";

/// Describes the machine, the system and its tools. `busy` is how many processors others use, and `work` the directory
/// where things will be built.
pub fn read(busy: Option<f64>, vitals: &Vitals, conditions: &Conditions, work: &Path, ask: Ask) -> Map<String, Value> {
    let text = |command: &[&str]| ask(command).filter(|said| !said.is_empty());
    let number = |command: &[&str]| ask(command)?.parse::<u64>().ok();
    // Linux says it in files.
    let in_file = |file: &str, label: &str| {
        let said = ask(&["cat", file])?;
        let line = said.lines().find_map(|line| line.strip_prefix(label))?;
        Some(line.trim_start_matches([':', ' ', '\t']).to_owned())
    };
    let memory =
        || Some(in_file("/proc/meminfo", "MemTotal")?.strip_suffix("kB")?.trim_end().parse::<u64>().ok()? * 1024);
    let chip = text(&["sysctl", "-n", "machdep.cpu.brand_string"]).or_else(|| in_file("/proc/cpuinfo", "model name"));
    let fields = [
        ("chip", chip.map(Value::from)),
        ("cores", cores(ask).or_else(|| Some(json!({ "alike": number(&["nproc"])? })))),
        ("memory_bytes", number(&["sysctl", "-n", "hw.memsize"]).or_else(memory).map(Value::from)),
        ("virtual_machine", is_virtual(ask).map(Value::from)),
        ("system", text(&["uname", "-srm"]).map(Value::from)),
        ("macos", version(ask(&["sw_vers"]), "ProductVersion:", "BuildVersion:")),
        ("xcode", version(ask(&["xcodebuild", "-version"]), "Xcode", "Build version")),
        ("sdk", text(&["xcrun", "--show-sdk-version"]).map(Value::from)),
        ("linker", ask(&["xcrun", "ld", "-v"]).and_then(|said| word_after(&said, "PROJECT:"))),
        ("power", conditions.plugged_in.map(|it| if it { "plugged in" } else { "battery" }.into())),
        ("low_power_mode", conditions.low_power.map(Value::from)),
        ("priority", conditions.low_priority.map(|low| if low { "low" } else { "normal" }.into())),
        ("load", vitals.load.map(Value::from)),
        // The processor time of the whole machine has this in it.
        ("processors_at_work_when_idle", busy.map(|it| ((it * 1000.0).round() / 1000.0).into())),
        ("thermal_state", vitals.thermal.map(|it| json!(it))),
        ("free_disk_bytes", Disk::of(work, ask).map(|it| it.free.into())),
        ("harness_commit", Some(env!("CHISPA_BENCH_COMMIT").into())),
        // macOS keeps it where only its owner may look.
        ("developer_tools_exemption", None),
    ];
    let mut fields: Map<String, Value> =
        fields.into_iter().map(|(name, value)| (name.to_owned(), value.unwrap_or(UNREADABLE.into()))).collect();
    let lid = conditions.lid_open.map_or("none or cannot be read", |open| if open { "open" } else { "closed" });
    fields.insert("lid".into(), lid.into());
    fields
}

/// Whether other machines may be using the same processors, and nobody would notice.
fn is_virtual(ask: Ask) -> Option<bool> {
    let on_a_mac = ask(&["sysctl", "-n", "kern.hv_vmm_present"]).map(|it| it == "1");
    // It ends badly on a real machine, but it says so.
    on_a_mac.or_else(|| {
        ask(&["sh", "-c", "systemd-detect-virt || true"]).filter(|it| !it.is_empty()).map(|it| it != "none")
    })
}

fn cores(ask: Ask) -> Option<Value> {
    let kinds: u32 = ask(&["sysctl", "-n", "hw.nperflevels"])?.parse().ok()?;
    let kind = |level| {
        let [name, count] = ["name", "logicalcpu"].map(|what| format!("hw.perflevel{level}.{what}"));
        let said = ask(&["sysctl", "-n", &name, &count])?;
        let (name, count) = said.split_once('\n')?;
        Some((name.to_owned(), count.trim().parse::<u64>().ok()?.into()))
    };
    (0..kinds).map(kind).collect::<Option<Map<_, _>>>().map(Value::Object)
}

/// "27.0 (26A428)", from what follows two labels.
fn version(said: Option<String>, version: &str, build: &str) -> Option<Value> {
    let said = said?;
    let after = |label| said.lines().find_map(|line| Some(line.strip_prefix(label)?.trim()));
    Some(format!("{} ({})", after(version)?, after(build)?).into())
}

fn word_after(said: &str, label: &str) -> Option<Value> {
    Some(said.split_once(label)?.1.split_whitespace().next()?.into())
}

/// The keys of Cargo configuration files outside the workload that change how it is built. Only the keys:
/// values have paths.
pub fn cargo_settings<'a>(files: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut keys = Vec::new();
    for file in files {
        let Ok(settings) = file.parse::<Table>() else {
            keys.push("a file that is not TOML".to_owned());
            continue;
        };
        for (name, value) in &settings {
            match name.as_str() {
                "build" | "profile" | "target" | "unstable" => leaves(name, value, &mut keys),
                // These names are made up by people.
                "env" => keys.push(name.clone()),
                _ => {}
            }
        }
    }
    keys
}

fn leaves(name: &str, value: &toml::Value, keys: &mut Vec<String>) {
    match value.as_table() {
        Some(table) => table.iter().for_each(|(key, value)| leaves(&format!("{name}.{key}"), value, keys)),
        None => keys.push(name.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::Thermal;

    fn this_mac(command: &[&str]) -> Option<String> {
        let said = match command {
            ["sysctl", "-n", "machdep.cpu.brand_string"] => "Apple M3 Max",
            ["sysctl", "-n", "hw.nperflevels"] => "2",
            ["sysctl", "-n", "hw.perflevel0.name", "hw.perflevel0.logicalcpu"] => "Performance\n12",
            ["sysctl", "-n", "hw.perflevel1.name", "hw.perflevel1.logicalcpu"] => "Efficiency\n4",
            ["sysctl", "-n", "hw.memsize"] => "51539607552",
            ["sysctl", "-n", "kern.hv_vmm_present"] => "0",
            ["uname", "-srm"] => "Darwin 27.0.0 arm64",
            ["sw_vers"] => "ProductName:\t\tmacOS\nProductVersion:\t\t27.0\nBuildVersion:\t\t26A428",
            ["xcodebuild", "-version"] => "Xcode 27.1\nBuild version 27A9275",
            ["xcrun", "--show-sdk-version"] => "27.0",
            ["xcrun", "ld", "-v"] => {
                "@(#)PROGRAM:ld PROJECT:ld-27037.1\nBUILD 12:05:32 Aug 17 2026\nconfigured to support archs: arm64"
            }
            ["df", "-Pk", "/work"] => {
                "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/disk3s5 971350180 1 2048 1% /System/Volumes/Data"
            }
            _ => return None,
        };
        Some(said.into())
    }

    #[test]
    fn the_header_has_what_the_protocol_asks_for() {
        let vitals =
            Vitals { load: Some(1.5), swap_bytes: Some(0), compressor_bytes: Some(1), thermal: Some(Thermal::Nominal) };
        let conditions = Conditions {
            plugged_in: Some(true),
            low_power: Some(false),
            lid_open: Some(true),
            low_priority: Some(false),
        };
        let header = read(Some(0.123_456), &vitals, &conditions, Path::new("/work"), &this_mac);
        for (name, value) in [
            ("chip", json!("Apple M3 Max")),
            ("cores", json!({"Performance": 12, "Efficiency": 4})),
            ("memory_bytes", json!(51539607552_u64)),
            ("virtual_machine", json!(false)),
            ("system", json!("Darwin 27.0.0 arm64")),
            ("macos", json!("27.0 (26A428)")),
            ("xcode", json!("27.1 (27A9275)")),
            ("sdk", json!("27.0")),
            ("linker", json!("ld-27037.1")),
            ("power", json!("plugged in")),
            ("low_power_mode", json!(false)),
            ("lid", json!("open")),
            ("priority", json!("normal")),
            ("thermal_state", json!("nominal")),
            ("load", json!(1.5)),
            ("processors_at_work_when_idle", json!(0.123)),
            ("free_disk_bytes", json!(2097152)),
        ] {
            assert_eq!(header[name], value, "{name}");
        }
        assert!(header["harness_commit"].is_string());
        assert_eq!(header["developer_tools_exemption"], UNREADABLE);
    }

    #[test]
    fn a_server_with_linux_says_what_it_is_too() {
        let server = |command: &[&str]| {
            let said = match command {
                ["cat", "/proc/cpuinfo"] => {
                    "processor\t: 0\nmodel name\t: AMD EPYC 7763 64-Core Processor\nflags\t: fpu"
                }
                ["cat", "/proc/meminfo"] => "MemTotal:       16378156 kB\nMemFree:          224380 kB",
                ["nproc"] => "4",
                ["uname", "-srm"] => "Linux 6.11.0-1018-azure x86_64",
                ["sh", "-c", script] if script.contains("systemd-detect-virt") => "microsoft",
                _ => return None,
            };
            Some(said.to_owned())
        };
        let header = read(None, &Vitals::default(), &Conditions::default(), Path::new("/work"), &server);
        for (name, value) in [
            ("chip", json!("AMD EPYC 7763 64-Core Processor")),
            ("cores", json!({"alike": 4})),
            ("memory_bytes", json!(16378156_u64 * 1024)),
            ("system", json!("Linux 6.11.0-1018-azure x86_64")),
            ("virtual_machine", json!(true)),
            ("macos", json!(UNREADABLE)),
        ] {
            assert_eq!(header[name], value, "{name}");
        }
    }

    #[test]
    fn a_field_that_cannot_be_read_says_so() {
        let header = read(None, &Vitals::default(), &Conditions::default(), Path::new("/work"), &|_| None);
        for name in [
            "chip",
            "cores",
            "memory_bytes",
            "virtual_machine",
            "system",
            "macos",
            "xcode",
            "sdk",
            "linker",
            "power",
            "low_power_mode",
            "priority",
            "thermal_state",
            "load",
            "processors_at_work_when_idle",
            "free_disk_bytes",
        ] {
            assert_eq!(header[name], UNREADABLE, "{name}");
        }
        assert_eq!(header["lid"], "none or cannot be read");
    }

    #[test]
    fn settings_from_outside_the_workload_are_named_without_their_values() {
        let one = "[build]\nrustc-wrapper = '/Users/ana/bin/sccache'\n[registries.secret-client]\nindex = 'x'\n[target.aarch64-apple-darwin]\nlinker = 'x'";
        let other = "[profile.dev]\ndebug = 0\n[net]\noffline = true\n[env]\nTOKEN = 'x'";
        assert_eq!(
            cargo_settings([one, other, "not = [toml"]),
            [
                "build.rustc-wrapper",
                "target.aarch64-apple-darwin.linker",
                "env",
                "profile.dev.debug",
                "a file that is not TOML"
            ]
        );
        assert!(cargo_settings([]).is_empty());
    }

    /// Everything in a value but the names of its fields: a computer called Mac is not in `macos`.
    fn said(value: &Value) -> String {
        match value {
            Value::Object(fields) => fields.values().map(said).collect::<Vec<_>>().join("\n"),
            Value::Array(values) => values.iter().map(said).collect::<Vec<_>>().join("\n"),
            value => value.to_string(),
        }
    }

    /// The real thing, on whatever machine this runs.
    #[test]
    fn nothing_that_identifies_this_machine_or_its_owner_gets_in() {
        use crate::machine::{Machine, ThisMachine, ask};
        let work = std::env::temp_dir();
        let (vitals, conditions) = (ThisMachine.vitals(), ThisMachine.conditions());
        let header = said(&Value::Object(read(Some(0.1), &vitals, &conditions, &work, &ask)));
        assert!(header.contains(env!("CHISPA_BENCH_COMMIT")), "this test must look at the values");
        let identity = ask(&["ioreg", "-rd1", "-c", "IOPlatformExpertDevice"]).unwrap_or_default();
        let quoted = |key: &str| {
            let line = identity.lines().find(|line| line.contains(key))?;
            Some(line.split('"').nth(3)?.to_owned())
        };
        let serial = quoted("IOPlatformSerialNumber");
        assert_eq!(serial.is_some(), cfg!(target_os = "macos"), "this test must know what to look for");
        let private = [
            ("serial number", serial),
            ("hardware identifier", quoted("IOPlatformUUID")),
            ("home directory", std::env::var("HOME").ok()),
            ("user", ask(&["id", "-un"])),
            ("name of the user", ask(&["id", "-F"])),
            ("host", ask(&["hostname"])),
            ("computer", ask(&["scutil", "--get", "ComputerName"])),
            ("computer in the network", ask(&["scutil", "--get", "LocalHostName"])),
        ];
        for (what, private) in private {
            let Some(private) = private.filter(|it| !it.is_empty()) else { continue };
            // It does not print the header, because this may run where everybody can read it.
            assert!(!header.to_lowercase().contains(&private.to_lowercase()), "the {what} is in the header");
        }
    }
}
