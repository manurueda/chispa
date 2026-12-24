//! The scripts that run in every worktree, so that looking into them does not cost anything more.
//!
//! Some do what nobody else can use, and some take less time than we do. That can change, with what is on the machine for
//! example, so from time to time we look again.

use std::time::{SystemTime, UNIX_EPOCH};

use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use crate::arguments::Reason;
use crate::cache::Cache;
use crate::key::Key;

/// How long it is good, in seconds.
const A_WHILE: u64 = 60 * 60;

#[derive(Serialize, Deserialize)]
struct Verdict {
    why: Reason,
    /// Seconds since 1970.
    at: u64,
}

/// Why a script runs in every worktree, or nothing if we do not know that it has to.
pub(super) fn of(script: Digest, cache: &Cache) -> Option<Reason> {
    let given = cache.records::<Verdict>(name(script)).map(|(_, verdict)| verdict);
    given.filter(|it| now().saturating_sub(it.at) < A_WHILE).map(|it| it.why).next()
}

/// Without it the next one would only be slower.
pub(super) fn give(script: Digest, why: &str, cache: &Cache) {
    if of(script, cache).is_none() {
        let _ = cache.store.replace(&name(script), &Verdict { why: why.into(), at: now() }, &[]);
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
        assert_eq!(of(one, &cache), None);
        give(one, "it runs make", &cache);
        assert_eq!((of(one, &cache), of(two, &cache)), (Some("it runs make".into()), None));
        // It does not start again every time that somebody runs the script, or nobody would ever look.
        let given = |at: u64| Verdict { why: "before".into(), at };
        cache.store.replace(&name(one), &given(now() - A_WHILE + 60), &[]).unwrap();
        give(one, "it runs make", &cache);
        assert_eq!(of(one, &cache), Some("before".into()));

        cache.store.replace(&name(one), &given(now() - A_WHILE), &[]).unwrap();
        assert_eq!(of(one, &cache), None);
        give(one, "it runs cmake", &cache);
        assert_eq!(of(one, &cache), Some("it runs cmake".into()));
    }
}
