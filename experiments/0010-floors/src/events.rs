//! From saving a file until whoever watches its folder hears of it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use crate::case::{Cases, Run};

/// The name of a file that has changed, and when a watcher heard it.
type Heard = (String, Instant);
/// Who has heard nothing by then will not.
const PATIENCE: Duration = Duration::from_secs(10);

/// Adds it with one watcher and with several.
pub fn add(cases: &mut Cases, work: &Path) {
    cases.group(vec![
        (&["005.11 A saved file until its event"], prepare(work, 1)),
        (&["005.11 A saved file until the last of 8 watchers has its event"], prepare(work, 8)),
    ]);
}

fn prepare(work: &Path, watchers: usize) -> Result<Run, String> {
    let (aside, watched) = (work.join(format!("aside-{watchers}")), work.join(format!("watched-{watchers}")));
    fs::create_dir(&aside).and_then(|()| fs::create_dir(&watched)).map_err(|error| error.to_string())?;
    let (sender, heard) = channel();
    (0..watchers).try_for_each(|_| watch(work, &watched, sender.clone()))?;
    Ok(Box::new(move |block| Ok(vec![save(&aside, &watched, &format!("saved-{block}"), watchers, &heard)?])))
}

/// Saves as editors do: the clock starts when the file is written and only has to get its name.
fn save(
    aside: &Path,
    watched: &Path,
    name: &str,
    watchers: usize,
    heard: &Receiver<Heard>,
) -> Result<Duration, String> {
    let (from, to): (PathBuf, PathBuf) = (aside.join(name), watched.join(name));
    fs::write(&from, "fn main() {}\n").map_err(|error| error.to_string())?;
    let started = Instant::now();
    fs::rename(from, &to).map_err(|error| error.to_string())?;
    let mut last = started;
    let mut missing = watchers;
    while missing > 0 {
        let left = PATIENCE.saturating_sub(started.elapsed());
        let (whose, at) = heard.recv_timeout(left).map_err(|_| format!("{missing} watchers have heard nothing"))?;
        if whose == name {
            last = last.max(at);
            missing -= 1;
        }
    }
    fs::remove_file(to).map_err(|error| error.to_string())?;
    Ok(last - started)
}

/// Starts a watcher of its own that sends what it hears. It lives as long as we do.
#[cfg(target_os = "linux")]
fn watch(_: &Path, folder: &Path, heard: Sender<Heard>) -> Result<(), String> {
    use std::io::Read;

    let mut events = crate::sys::inotify(folder).map_err(|error| error.to_string())?;
    std::thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(read) = events.read(&mut buffer) {
            let at = Instant::now();
            for name in names(&buffer[..read]) {
                if heard.send((name, at)).is_err() {
                    return;
                }
            }
        }
    });
    Ok(())
}

/// The names in what inotify says: each event has 16 bytes, of which the last 4 are the length of a name with
/// zeros at its end.
#[cfg(target_os = "linux")]
fn names(mut events: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    while let Some((event, rest)) = events.split_at_checked(16) {
        let length = u32::from_ne_bytes([event[12], event[13], event[14], event[15]]) as usize;
        let Some((name, rest)) = rest.split_at_checked(length) else { break };
        names.push(String::from_utf8_lossy(name).trim_end_matches('\0').to_owned());
        events = rest;
    }
    names
}

/// FSEvents wants a program of its own. It says each name through a pipe, which is part of the time.
#[cfg(target_os = "macos")]
fn watch(work: &Path, folder: &Path, heard: Sender<Heard>) -> Result<(), String> {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    let program = work.join("events");
    if !program.exists() {
        crate::programs::helper(work, "events.c", include_str!("../mac/events.c"), &["CoreServices"])?;
    }
    let mut process = Command::new(program)
        .arg(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut lines = BufReader::new(process.stdout.take().expect("it is a pipe")).lines();
    if lines.next().and_then(Result::ok).as_deref() != Some("ready") {
        return Err("FSEvents does not start".into());
    }
    std::thread::spawn(move || {
        // It ends when its input does, so this has to stay open.
        let _input = process.stdin.take();
        for path in lines.map_while(Result::ok) {
            let at = Instant::now();
            let name = path.rsplit('/').next().unwrap_or_default().to_owned();
            if heard.send((name, at)).is_err() {
                return;
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_watcher_hears_of_each_file_that_is_saved() {
        let work = tempfile::tempdir().unwrap();
        let mut run = prepare(work.path(), 3).unwrap();
        for block in 0..3 {
            assert!(run(block).unwrap()[0] > Duration::ZERO);
        }
        assert_eq!(fs::read_dir(work.path().join("watched-3")).unwrap().count(), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn several_events_at_once_are_all_read() {
        let event = |name: &str| {
            let length = name.len() as u32 + 3;
            [[0; 12].as_slice(), &length.to_ne_bytes(), name.as_bytes(), &[0; 3]].concat()
        };
        let events = [event("one"), event("another")].concat();
        assert_eq!(names(&events), ["one", "another"]);
        assert_eq!(names(&events[..events.len() - 1]), ["one"], "half of one is no event");
    }
}
