//! The scripts that run in every worktree, so that looking into them does not cost anything more.
//!
//! Some do what nobody else can use, and some take less time than we do. But the same script can do something else for
//! another target, or when a library is not on the machine, and nobody sees that without looking. So from time to time
//! we look again. That is all that it costs if a verdict is wrong: the script runs, as it does without us.

use std::time::{SystemTime, UNIX_EPOCH};

use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use crate::arguments::Reason;
use crate::cache::Cache;
use crate::key::Key;

/// How long it is good, in seconds.
const A_WHILE: u64 = 60 * 60;

/// Why a script runs in every worktree.
#[derive(Serialize, Deserialize)]
pub(super) struct Verdict {
    pub why: Reason,
    /// Processor time that it needed when we looked into it, in milliseconds.
    pub cost: u64,
    /// Seconds since 1970.
    at: u64,
}

/// The verdict on a script, or nothing if we do not know that it has to run in every worktree.
pub(super) fn of(script: Digest, cache: &Cache) -> Option<Verdict> {
    let mut given = cache.records::<Verdict>(name(script)).map(|(_, verdict)| verdict);
    given.find(|it| now().saturating_sub(it.at) < A_WHILE)
}

/// Without it the next one would only be slower.
pub(super) fn give(script: Digest, why: &str, cost: u64, cache: &Cache) {
    if of(script, cache).is_none() {
        let _ = cache.store.replace(&name(script), &Verdict { why: why.into(), cost, at: now() }, &[]);
    }
}

fn name(script: Digest) -> Digest {
    let mut key = Key::new("verdict on a script");
    key.add("script", &script.to_string());
    key.digest()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verdict_is_good_for_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), dir.path()).unwrap();
        let [one, two] = [b"one", b"two"].map(|it| Digest::of(it));
        let known = |script| of(script, &cache).map(|it| (it.why, it.cost));
        assert_eq!(known(one), None);
        give(one, "it runs make", 7, &cache);
        assert_eq!((known(one), known(two)), (Some(("it runs make".into(), 7)), None));
        // It does not start again every time that somebody runs the script, or nobody would ever look.
        let given = |at: u64| Verdict { why: "before".into(), cost: 1, at };
        cache.store.replace(&name(one), &given(now() - A_WHILE + 60), &[]).unwrap();
        give(one, "it runs make", 7, &cache);
        assert_eq!(known(one), Some(("before".into(), 1)));

        cache.store.replace(&name(one), &given(now() - A_WHILE), &[]).unwrap();
        assert_eq!(known(one), None);
        give(one, "it runs cmake", 8, &cache);
        assert_eq!(known(one), Some(("it runs cmake".into(), 8)));
    }
}
