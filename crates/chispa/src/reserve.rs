//! Runs something heavy when this machine has room for it: a simulator, another build, a container.

use std::ffi::OsString;
use std::os::unix::process::{ExitStatusExt, parent_id};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chispa_permits::{Capacity, Peaks, Permit, Priority, Request, Turn};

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
    let child = command.spawn().map_err(|error| format!("{name} did not start: {error}"))?;
    let ended = chispa_process::wait(child).map_err(text)?;
    // Not knowing it only makes the next time less exact. Without a permit, that directory may not be only ours.
    if permit.is_some() {
        _ = peaks.record(&name, ended.largest_process);
    }
    let code = ended.status.code().or_else(|| ended.status.signal().map(|it| 128 + it));
    Ok(Some(code.and_then(|it| u8::try_from(it).ok()).unwrap_or(1)))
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
    let request = Request { name: name.into(), client: parent_id(), cores, bytes, priority: Priority::Answer };
    let mut turn = permits.ask(request, SILENCE).map_err(text)?;
    let mut is_told = false;
    loop {
        let waiting = match turn {
            Turn::Now(permit) => return Ok(Some(permit)),
            Turn::NotYet(waiting) => waiting,
        };
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        if !std::mem::replace(&mut is_told, true) {
            let held = permits.claims().map_err(text)?.into_iter().filter(|it| it.is_held());
            let mut names: Vec<_> = held.map(|it| it.name).collect();
            names.dedup();
            say(&format!("chispa: {name} waits until there is room. Running now: {}", names.join(", ")));
        }
        turn = waiting.wait(LOOK).map_err(text)?;
    }
}
