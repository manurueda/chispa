//! Does many small things at once.

use std::panic::{self, AssertUnwindSafe};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::thread;

use crate::Error;

/// More threads than this wait for each other inside the file system.
const MOST: usize = 8;

/// So many threads as this machine can run at once. To ask takes a while on Linux, where it is in some files.
fn threads() -> usize {
    static ALL: OnceLock<usize> = OnceLock::new();
    *ALL.get_or_init(|| thread::available_parallelism().map_or(1, |it| it.get().min(MOST)))
}

/// Does every task, in any order. A task may add more.
pub(crate) fn each<T: Send, R: Send>(
    tasks: Vec<T>,
    work: impl Fn(T, &mut Vec<T>) -> Result<R, Error> + Sync,
) -> Result<Vec<R>, Error> {
    if tasks.is_empty() {
        return Ok(Vec::new());
    }
    let queue = Queue { state: Mutex::new(State { tasks, working: 0, failed: None }), changed: Condvar::new() };
    let mut done = Vec::new();
    thread::scope(|scope| {
        let helpers: Vec<_> = (1..threads()).map(|_| scope.spawn(|| queue.help(&work))).collect();
        done = queue.help(&work);
        for helper in helpers {
            done.extend(helper.join().unwrap_or_else(|panic| panic::resume_unwind(panic)));
        }
    });
    match queue.state.into_inner().unwrap_or_else(PoisonError::into_inner).failed {
        None => Ok(done),
        Some(Ok(error)) => Err(error),
        Some(Err(panic)) => panic::resume_unwind(panic),
    }
}

struct Queue<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
}

struct State<T> {
    tasks: Vec<T>,
    /// Threads with a task. They may still add more, so the others cannot leave.
    working: usize,
    /// The first error, or the first panic.
    failed: Option<thread::Result<Error>>,
}

impl<T> Queue<T> {
    fn help<R>(&self, work: impl Fn(T, &mut Vec<T>) -> Result<R, Error>) -> Vec<R> {
        let mut done = Vec::new();
        let mut more = Vec::new();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            // The last one goes first: with directories, that keeps the queue short.
            if let Some(task) = state.tasks.pop() {
                state.working += 1;
                drop(state);
                // If a panic ended this thread, the others would wait for it forever.
                let result = panic::catch_unwind(AssertUnwindSafe(|| work(task, &mut more)));
                state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                state.working -= 1;
                let failed = match result {
                    Ok(Ok(result)) => {
                        done.push(result);
                        None
                    }
                    Ok(Err(error)) => Some(Ok(error)),
                    Err(panic) => Some(Err(panic)),
                };
                state.failed = state.failed.take().or(failed);
                state.tasks.append(&mut more);
                if state.failed.is_some() {
                    state.tasks.clear();
                }
                if state.tasks.len() > 1 || state.working == 0 {
                    self.changed.notify_all();
                }
            } else if state.working == 0 {
                return done;
            } else {
                state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_does_every_task_and_those_that_they_add() {
        let mut done = each(vec![4_u32, 7], |task, more| {
            more.extend((task > 0).then(|| task - 1));
            Ok(task)
        })
        .unwrap();
        done.sort_unstable();
        assert_eq!(done, [0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 6, 7]);
        assert!(each(Vec::<u8>::new(), |_, _| Ok(())).unwrap().is_empty());
    }

    #[test]
    fn one_error_stops_everything() {
        // Without the error, there would always be more to do.
        let result = each((0..100).collect(), |task, more| {
            more.push(task + 1);
            if task == 5000 { Err(Error::Git("no".into())) } else { Ok(()) }
        });
        assert!(matches!(result, Err(Error::Git(said)) if said == "no"));
    }

    /// To wait forever for a thread that is gone would be worse than anything that it could say.
    #[test]
    fn a_panic_stops_everything_too() {
        let work = |task, more: &mut Vec<_>| {
            more.push(task + 1);
            assert_ne!(task, 5000, "a mistake of ours");
            Ok(())
        };
        // Only the first one gets there, and the other one always has more to do.
        let said = panic::catch_unwind(|| each(vec![0, 10_000], work)).unwrap_err();
        assert!(said.downcast_ref::<String>().unwrap().contains("a mistake of ours"));
    }
}
