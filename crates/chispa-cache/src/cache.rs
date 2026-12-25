//! The directory of a cache: its stores, the secret and the journal.

use std::cell::OnceCell;
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use chispa_permits::Priority;
use chispa_store::{Digest, Flight, Store};
use serde::de::DeserializeOwned;

use crate::arguments::Reason;
use crate::inputs::Inputs;
use crate::journal::Journal;
use crate::key::Key;
use crate::room::STORES;
use crate::secret::Secret;

/// How long to wait for somebody who is compiling the same thing. They may have been stopped with Ctrl-Z,
/// and then waiting would look like a hang. Compiling it twice is only slower.
const PATIENCE: Duration = Duration::from_secs(120);

pub(crate) struct Cache {
    pub root: PathBuf,
    /// What every worktree needs when it is new.
    pub store: Arc<Store>,
    edits: OnceCell<Option<Store>>,
    /// The cache of everybody, if this is the one of a worktree under review. It takes what is there, and leaves
    /// nothing.
    others: Option<Box<Cache>>,
    pub secret: Secret,
    pub journal: Journal,
}

impl Cache {
    /// Opens the cache in `root`, which is the one of `everybody` or [another one](crate::review).
    pub fn open(root: &Path, everybody: &Path) -> Result<Self, Reason> {
        let others = (root != everybody).then(|| Self::open(everybody, everybody).map(Box::new)).transpose()?;
        let store = Store::open(&root.join(STORES[0])).map_err(|error| format!("there is no store: {error}"))?;
        // With another secret, nothing that depends on a variable would be called the same.
        let (secret, journal) = (Secret::new(everybody.join("secret")), Journal::new(root));
        Ok(Self { root: root.into(), store: Arc::new(store), edits: OnceCell::new(), others, secret, journal })
    }

    /// The directory of everybody, also if this one is only for a worktree under review.
    pub fn place(&self) -> &Path {
        &self.others.as_deref().unwrap_or(self).root
    }

    /// This one, and then the one that it only takes from.
    pub fn all(&self) -> impl Iterator<Item = &Self> {
        iter::once(self).chain(self.others.as_deref())
    }

    /// All that is kept under a name for every worktree, each thing with the store where it is.
    pub fn records<T: DeserializeOwned>(&self, name: Digest) -> impl Iterator<Item = (&Store, T)> {
        self.all().flat_map(move |it| it.store.records(&name).into_iter().map(|record| (&*it.store, record)))
    }

    /// All that is written down about what a compile with this name looks at.
    pub fn lists(&self, compile: &Digest) -> Vec<Inputs> {
        self.records(*compile).map(|(_, inputs)| inputs).collect()
    }

    /// The results of changing crates that had been compiled in the same place. Somebody who works all day
    /// makes a lot of them, and few are used again. In a store of their own they do not push out the rest.
    pub fn edits(&self) -> Option<&Store> {
        self.edits.get_or_init(|| Store::open(&self.root.join(STORES[1])).ok()).as_ref()
    }

    /// The right to be the only one compiling something. Nothing if we lost our patience.
    ///
    /// Every priority has its own. We wait for whoever is more urgent too, but do not keep them waiting: our
    /// turn may be the last one of all.
    pub fn flight(&self, result: Digest, priority: Priority) -> Option<Flight> {
        self.flight_within(PATIENCE, result, priority)
    }

    fn flight_within(&self, patience: Duration, result: Digest, priority: Priority) -> Option<Flight> {
        let (sender, receiver) = mpsc::channel();
        let store = Arc::clone(&self.store);
        thread::spawn(move || {
            for more_urgent in Priority::ALL.into_iter().take_while(|it| *it < priority) {
                drop(store.flight(&flight_key(result, more_urgent)));
            }
            sender.send(store.flight(&flight_key(result, priority)))
        });
        receiver.recv_timeout(patience).ok()?.ok()
    }
}

fn flight_key(result: Digest, priority: Priority) -> Digest {
    let mut key = Key::new("flight");
    key.add("result", &result.to_string());
    key.add("priority", &format!("{priority:?}"));
    key.digest()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_waits_forever_for_who_makes_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), dir.path()).unwrap();
        let flight = |result: &str, priority: Priority, patience: u64| {
            cache.flight_within(Duration::from_millis(patience), Digest::of(result.as_bytes()), priority)
        };
        let first = flight("one", Priority::Awaited, 60_000).unwrap();
        assert!(flight("one", Priority::Awaited, 50).is_none());
        assert!(flight("one", Priority::Background, 50).is_none(), "that one is more urgent");
        assert!(flight("one", Priority::Answer, 60_000).is_some(), "and this one even more");
        assert!(flight("another", Priority::Awaited, 60_000).is_some());
        drop(first);
        assert!(flight("one", Priority::Background, 60_000).is_some());
    }
}
