//! Runs something heavy when this machine has room for it: a simulator, another build, a container.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chispa_permits::{Capacity, Peaks, Permit, Priority, RESERVED, Request, Turn};

const TEST_THREADS: &str = "RUST_TEST_THREADS";
/// How long to wait in silence.
const SILENCE: Duration = Duration::from_secs(1);
/// How often to look whether somebody wants to stop.
const LOOK: Duration = Duration::from_millis(100);

/// Runs a program under a permit for half of the cores. Returns what it ended with, or nothing if somebody stopped it
/// before it started.
pub fn reserve(
    command: &[OsString],
    cache: &Path,
    stop: &AtomicBool,
    say: &mut dyn FnMut(&str),
) -> Result<Option<u8>, String> {
    let text = |error: std::io::Error| error.to_string();
    let (program, args) = command.split_first().ok_or("there is nothing to run")?;
    let name = Path::new(program).file_name().unwrap_or(program).to_string_lossy().into_owned();
    let mut command = Command::new(program);
    command.args(args);

    let peaks = chispa_cache::peaks(cache);
    // Without permits it is as if we were not here.
    let permit = match wait_for_room(&name, &peaks, cache, stop, say) {
        Ok(None) => return Ok(None),
        Ok(permit) => permit,
        Err(why) => {
            say(&format!("chispa: {why}, so this does not wait for anybody"));
            None
        }
    };
    if let Some(permit) = &permit {
        permit.cover(&mut command).map_err(text)?;
        // Rust's own test programs know nothing about the threads that `cover` shares out.
        if std::env::var_os(TEST_THREADS).is_none() {
            command.env(TEST_THREADS, half_the_cores()?.to_string());
        }
    }
    let stand_in = chispa_process::StandIn::new().map_err(text)?;
    // What somebody asked before that, only we have heard.
    if stop.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let child = command.spawn().map_err(|error| format!("{name} did not start: {error}"))?;
    let ended = stand_in.wait(&child).map_err(text)?;
    // Not knowing it only makes the next time less exact. Without a permit, that directory may not be only ours.
    if let Some(permit) = &permit {
        _ = permit.remember(&peaks, &name, ended.largest_process, ended.status.success());
    }
    Ok(Some(chispa_process::code(ended.status)))
}

fn half_the_cores() -> Result<u32, String> {
    Capacity::here(0).map(|it| it.cores.div_ceil(2)).map_err(|error| error.to_string())
}

fn wait_for_room(
    name: &str,
    peaks: &Peaks,
    cache: &Path,
    stop: &AtomicBool,
    say: &mut dyn FnMut(&str),
) -> Result<Option<Permit>, String> {
    let text = |error: std::io::Error| error.to_string();
    chispa_cache::check(cache)?;
    let permits = chispa_cache::permits(cache).map_err(text)?;
    let cores = half_the_cores()?;
    let bytes = peaks.expected(name);
    let request = Request { name: name.into(), client: RESERVED, cores, bytes, priority: Priority::Answer };
    let turn = permits.ask(request, SILENCE).map_err(text)?;
    let is_over = || stop.load(Ordering::Relaxed);
    if matches!(turn, Turn::NotYet(_)) && !is_over() {
        let held = permits.claims().map_err(text)?.into_iter().filter(|it| it.is_held());
        let running = each_once(held.map(|it| it.name));
        say(&format!("chispa: {name} waits until there is room. Running now: {running}"));
    }
    turn.unless(LOOK, is_over).map_err(text)
}

/// A list for a person. Two builds can be at the same crate, and to read it once is enough.
fn each_once(names: impl Iterator<Item = String>) -> String {
    Vec::from_iter(BTreeSet::from_iter(names)).join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_runs_twice_is_named_once() {
        assert_eq!(each_once(["serde", "syn", "serde"].map(Into::into).into_iter()), "serde, syn");
    }
}
