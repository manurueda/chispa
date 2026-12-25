//! What was read to link one program, for the next one.
//!
//! The programs above an edit have almost everything in common: the tables of the shared part, and the libraries that
//! change. Whoever links several of them, one after another or in threads, reads each of those files once. It is read
//! again if it is another one, because its stamp is looked at each time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chispa_ld::{First, Input};

use crate::Reason;
use crate::part::{Inside, Library};
use crate::stamp::Stamp;

/// What somebody who links several programs has read for all of them. With an empty one for each program it only takes
/// longer.
#[derive(Debug, Default)]
pub struct Shelf {
    /// By the file that says what is in the stable libraries of a part.
    pub(crate) parts: Files<Inside>,
    /// By the file that says where everything is in one of the libraries of a part.
    pub(crate) libraries: Files<Library>,
    /// By the file that says what the system has for the programs of a part.
    pub(crate) systems: Files<First>,
    /// The libraries that end up in the programs, as our own linker reads them.
    pub(crate) inputs: Files<Input>,
}

/// What is in each file, by its path.
#[derive(Debug)]
pub(crate) struct Files<T>(Mutex<HashMap<PathBuf, Slot<T>>>);

/// What a file was like when somebody read it, and what is in it.
type Slot<T> = Arc<Mutex<Option<(Stamp, Arc<T>)>>>;

impl<T> Default for Files<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T> Files<T> {
    /// What is in a file. If somebody is reading it now, this waits for them. A failure is not remembered.
    pub fn get(&self, file: &Path, read: impl FnOnce() -> Result<T, Reason>) -> Result<Arc<T>, Reason> {
        let slot = Arc::clone(lock(&self.0).entry(file.to_owned()).or_default());
        let mut slot = lock(&slot);
        // It is from before reading, so a change in the meantime makes this worthless.
        let stamp = Stamp::of(file).map_err(|error| format!("we cannot read {}: {error}", file.display()))?;
        if let Some((before, it)) = &*slot
            && *before == stamp
        {
            return Ok(Arc::clone(it));
        }
        let it = Arc::new(read()?);
        *slot = Some((stamp, Arc::clone(&it)));
        Ok(it)
    }
}

/// Whoever panicked with one of these has changed nothing in it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use super::*;

    /// A file, and how many times somebody has read it.
    struct Counted {
        dir: tempfile::TempDir,
        files: Files<String>,
        times: AtomicUsize,
    }

    impl Counted {
        fn new() -> Self {
            let it = Self { dir: tempfile::tempdir().unwrap(), files: Files::default(), times: AtomicUsize::new(0) };
            it.write("one");
            it
        }

        fn path(&self) -> PathBuf {
            self.dir.path().join("file")
        }

        fn write(&self, text: &str) {
            fs::write(self.path(), text).unwrap();
        }

        /// What is in it, and how many times it has been read until now.
        fn get(&self) -> (Result<String, Reason>, usize) {
            let read = || {
                self.times.fetch_add(1, Ordering::Relaxed);
                fs::read_to_string(self.path()).map_err(|error| error.to_string()).and_then(|it| match it.as_str() {
                    "bad" => Err("it is bad".to_owned()),
                    "odd" => panic!("nobody expected this"),
                    _ => Ok(it),
                })
            };
            let it = self.files.get(&self.path(), read);
            (it.map(|it| it.to_string()), self.times.load(Ordering::Relaxed))
        }
    }

    #[test]
    fn a_file_is_read_again_only_if_it_is_another_one() {
        let file = Counted::new();
        assert_eq!([file.get(), file.get()], [(Ok("one".into()), 1), (Ok("one".into()), 1)]);
        file.write("another");
        assert_eq!([file.get(), file.get()], [(Ok("another".into()), 2), (Ok("another".into()), 2)]);
        fs::remove_file(file.path()).unwrap();
        assert!(file.get().0.unwrap_err().contains("file"), "what is not there is not what it was");
    }

    #[test]
    fn what_goes_wrong_is_tried_again() {
        let file = Counted::new();
        file.write("bad");
        assert_eq!([file.get(), file.get()], [(Err("it is bad".into()), 1), (Err("it is bad".into()), 2)]);
        file.write("odd");
        assert!(catch_unwind(AssertUnwindSafe(|| file.get())).is_err());
        file.write("two");
        assert_eq!(file.get(), (Ok("two".into()), 4));
    }

    #[test]
    fn many_at_once_read_it_once() {
        let file = Counted::new();
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let read = || {
                        file.times.fetch_add(1, Ordering::Relaxed);
                        thread::sleep(Duration::from_millis(50));
                        Ok("one".to_owned())
                    };
                    assert_eq!(**file.files.get(&file.path(), read).unwrap(), *"one");
                });
            }
        });
        assert_eq!(file.times.into_inner(), 1);
    }
}
