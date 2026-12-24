//! Damages files on purpose, to see what those who read them do.
//!
//! Whatever Chispa reads can have been cut short, damaged, or written by somebody who wants to trick us: what is in the
//! store, our notes next to the programs, what other programs say and what is in a worktree. If something cannot be
//! understood, it counts as if it were not there. [`read_damaged`] has the list of what must never happen.
//!
//! It is only for tests, and each crate tries its own readers. The damage looks random and is always the same, so what
//! fails once fails again. The tests that everybody runs take a moment. To look further, say how many versions each reader
//! has to get:
//!
//! ```sh
//! CHISPA_VANDAL=200000 cargo test -p chispa-store damaged
//! ```
//!
//! `CHISPA_VANDAL=1234..1235` is only that one.

mod damage;
mod memory;

use std::ops::Range;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::Duration;

use damage::damaged;

/// How many versions of the samples a reader gets.
const CASES: u64 = 2000;

/// Far more than any of them needs, even on a busy machine without optimizations.
const PATIENCE: Duration = Duration::from_secs(60);

/// How much memory a reader may take in any case, and how much more for each byte that it reads. What is read into maps
/// takes many times what it took in the file.
const MEMORY: (usize, usize) = (16 << 20, 200);

/// Gives a reader many damaged versions of some samples.
///
/// It fails if one of them makes the reader panic, if it does not end, or if it asks for much more memory than there is
/// in the file, as somebody does who believes a number. What else has to be true, the reader itself can say.
pub fn read_damaged(samples: &[impl AsRef<[u8]>], read: impl Fn(&[u8]) + Send + Sync + 'static) {
    let samples: Vec<_> = samples.iter().map(AsRef::as_ref).collect();
    let chosen = std::env::var("CHISPA_VANDAL").ok();
    let cases = chosen.map_or(0..CASES, |it| cases(&it).unwrap_or_else(|| panic!("CHISPA_VANDAL is not {it}")));
    let read = Arc::new(read);
    for case in cases {
        let file: Arc<[u8]> = damaged(&samples, case).into();
        if let Err(why) = try_one(case, &file, Arc::clone(&read), PATIENCE) {
            let start = &file[..file.len().min(500)];
            panic!("case {case} {why}. It has {} bytes: {}", file.len(), start.escape_ascii());
        }
    }
}

/// Reads one, in a thread that is called like the case. So if everything crashes, there is still a name.
fn try_one(
    case: u64,
    file: &Arc<[u8]>,
    read: Arc<impl Fn(&[u8]) + Send + Sync + 'static>,
    patience: Duration,
) -> Result<(), String> {
    let (done, ended) = channel();
    let its_file = Arc::clone(file);
    let reader = move || _ = done.send(memory::most(|| read(&its_file)));
    thread::Builder::new().name(format!("case {case}")).spawn(reader).expect("there is room for one more thread");
    match ended.recv_timeout(patience) {
        Ok(most) if most <= MEMORY.0 + MEMORY.1 * file.len() => Ok(()),
        Ok(most) => Err(format!("takes {most} bytes of memory")),
        Err(RecvTimeoutError::Timeout) => Err("does not end".into()),
        Err(RecvTimeoutError::Disconnected) => Err("panics".into()),
    }
}

/// Reads `200000` or `1234..1235`.
fn cases(text: &str) -> Option<Range<u64>> {
    match text.split_once("..") {
        Some((first, end)) => Some(first.parse().ok()?..end.parse().ok()?),
        None => Some(0..text.parse().ok()?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(read: impl Fn(&[u8]) + Send + Sync + 'static) -> Result<(), String> {
        try_one(7, &b"a file"[..].into(), Arc::new(read), PATIENCE)
    }

    #[test]
    fn whoever_does_wrong_is_found() {
        assert_eq!(one(|file| assert_eq!(file, b"a file")), Ok(()));
        assert_eq!(one(|file| assert_eq!(file, b"another file")), Err("panics".into()));
        assert!(one(|_| drop(Vec::<u64>::with_capacity(8 << 20))).unwrap_err().starts_with("takes 67108864 bytes"));
        assert!(one(|_| drop(vec![0_u8; 64 << 20])).is_err());
        let grow = |_: &[u8]| {
            let mut all = Vec::new();
            (0..5_000_000_u64).for_each(|it| all.push(it));
        };
        assert!(one(grow).is_err());
        assert_eq!(one(|_| (0..1000).for_each(|_| drop(vec![0_u8; 1 << 20]))), Ok(()), "never at the same time");
        let sleep = |_: &[u8]| thread::sleep(PATIENCE);
        let ended = try_one(7, &b"a file"[..].into(), Arc::new(sleep), Duration::from_millis(100));
        assert_eq!(ended, Err("does not end".into()));
    }

    #[test]
    fn somebody_can_say_which_cases() {
        assert_eq!(cases("300"), Some(0..300));
        assert_eq!(cases("12..13"), Some(12..13));
        assert_eq!(cases("many"), None);
    }
}
