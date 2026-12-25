//! Does the same with many things, several at once.

use std::panic::resume_unwind;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::{iter, thread};

/// More threads than this wait for each other inside the file system.
const THREADS: usize = 8;

/// With fewer things than this for each thread, to start it takes longer than what it does.
const WORTH_IT: usize = 4;

/// How many things this machine can do at once. To ask takes a while on Linux, where it is in some files.
pub(super) fn processors() -> usize {
    static ALL: OnceLock<usize> = OnceLock::new();
    *ALL.get_or_init(|| thread::available_parallelism().map_or(1, usize::from))
}

/// So many threads for what waits for the file system most of the time.
pub(super) fn threads() -> usize {
    processors().min(THREADS)
}

/// What comes out of each one, in their order.
pub(super) fn each<T: Send, R: Send>(
    all: impl ExactSizeIterator<Item = T> + Send,
    work: impl Fn(T) -> R + Sync,
) -> Vec<R> {
    let threads = threads().min(all.len() / WORTH_IT);
    let all = Mutex::new(all.enumerate());
    let next = || all.lock().unwrap_or_else(PoisonError::into_inner).next();
    let help = || iter::from_fn(next).map(|(at, it)| (at, work(it))).collect::<Vec<_>>();
    let mut done = thread::scope(|scope| {
        let others: Vec<_> = (1..threads).map(|_| scope.spawn(help)).collect();
        let mut done = help();
        others.into_iter().for_each(|it| done.extend(it.join().unwrap_or_else(|panic| resume_unwind(panic))));
        done
    });
    done.sort_unstable_by_key(|it| it.0);
    done.into_iter().map(|it| it.1).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::panic::catch_unwind;
    use std::time::Duration;

    use super::*;

    #[test]
    fn everything_comes_out_once_and_in_order() {
        for many in [0, 1, WORTH_IT, 3 * WORTH_IT, 1000] {
            // The first ones take longer.
            let work = |it: usize| {
                thread::sleep(Duration::from_micros(if it < 3 { 2000 } else { 0 }));
                (it, thread::current().id())
            };
            let done = each(0..many, work);
            assert!(done.iter().map(|it| it.0).eq(0..many), "{many}");
            let helped = done.iter().map(|it| it.1).collect::<HashSet<_>>().len();
            assert!(helped <= threads().min(many / WORTH_IT).max(1), "{helped} threads for {many}");
        }
    }

    #[test]
    fn a_panic_of_somebody_who_helps_is_not_lost() {
        let first = thread::current().id();
        let work = |_| {
            // So that there is something left for the others.
            thread::sleep(Duration::from_millis(1));
            assert_eq!(thread::current().id(), first, "a mistake of ours");
        };
        assert!(threads() == 1 || catch_unwind(|| each(0..100, work)).is_err());
    }
}
