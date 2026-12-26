//! How all that a script goes by was the last time that somebody ran it, to say what is another one now.
//!
//! No result depends on this. It is only for the journal, which gets the names of things. How a variable was is only
//! here, as noise for whoever does not have the [secret](crate::secret) of the cache.

use std::collections::{BTreeMap, BTreeSet};

use chispa_store::Digest;

use crate::arguments::Reason;
use crate::cache::Cache;

/// How each thing was, by the words that we would use to tell a person.
pub(super) type All = BTreeMap<String, Digest>;

/// How the name of something starts that counts in any case: also if it was not there, or is not there any more. Nobody
/// hears this.
const ANY: &str = "any: ";

/// More than this nobody wants to read.
const ENOUGH: usize = 3;

/// The name of something that counts in any case. What does goes before the rest, and among those the variables go
/// last.
pub(super) fn any(name: &str) -> String {
    format!("{ANY}{name}")
}

/// The name of a variable of which nobody has asked whether it was there.
pub(super) fn any_variable(name: &str) -> String {
    any(&format!("the variable {name}"))
}

/// Leaves how it was for the next one. Without this the journal only says less.
pub(super) fn remember(whose: Digest, now: &All, cache: &Cache) {
    let _ = cache.store.replace(&whose, now, &[]);
}

/// Says what is not as it was the last time, if somebody knows how that was.
pub(super) fn difference(whose: Digest, now: &All, cache: &Cache) -> Option<Reason> {
    let before = cache.records::<All>(whose).next()?.1;
    let names: BTreeSet<_> = before.keys().chain(now.keys()).collect();
    let is_another = |name: &&&String| match (before.get(**name), now.get(**name)) {
        (Some(before), Some(now)) => before != now,
        _ => name.starts_with(ANY),
    };
    // Those that count in any case come first, because the variables are among them, and nobody can guess those.
    let others: Vec<_> = names.iter().filter(is_another).map(|it| it.strip_prefix(ANY).unwrap_or(it)).collect();
    let more = if others.len() > ENOUGH { " and others" } else { "" };
    let named = others.iter().take(ENOUGH).copied().collect::<Vec<_>>().join(", ");
    (!others.is_empty()).then(|| format!("{named}{more} changed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_names_what_is_another_one() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), dir.path()).unwrap();
        let whose = Digest::of(b"whose");
        let all = |list: &[(&str, &str)]| -> All {
            list.iter().map(|(name, how)| (name.to_string(), Digest::of(how.as_bytes()))).collect()
        };
        let mine = any_variable("MYAPP_WORKTREE");
        let before = [("src/a.c", "1"), ("src/b.c", "1"), ("the program ar", "1"), (&*mine, "1")];
        assert_eq!(difference(whose, &all(&before), &cache), None);
        remember(whose, &all(&before), &cache);
        let says = |now: &[(&str, &str)]| difference(whose, &all(now), &cache);
        assert_eq!(says(&before), None);
        let changed = |at: usize| {
            let mut now = before;
            now[at].1 = "2";
            says(&now).unwrap()
        };
        assert_eq!(changed(0), "src/a.c changed");
        assert_eq!(changed(3), "the variable MYAPP_WORKTREE changed");
        // Nobody had looked at the others, and one that is gone or new is another one.
        assert_eq!(says(&before[1..]), None);
        assert_eq!(says(&before[..3]).as_deref(), Some("the variable MYAPP_WORKTREE changed"));
        let new = any_variable("CFLAGS");
        assert_eq!(says(&[&before[..], &[(&new, "1")]].concat()).as_deref(), Some("the variable CFLAGS changed"));
        let all_new = before.map(|(name, _)| (name, "2"));
        assert_eq!(says(&all_new).as_deref(), Some("the variable MYAPP_WORKTREE, src/a.c, src/b.c and others changed"));
    }
}
