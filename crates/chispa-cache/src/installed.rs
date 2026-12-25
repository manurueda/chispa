//! What is installed where the linker always looks, seen once in each build.
//!
//! On a Mac with Intel, Homebrew puts all its libraries there. They are links, and to ask for the stamps of a thousand
//! takes some milliseconds. Every program, macro and build script depends on them, so whoever looks first writes down
//! what was there, for the rest of their build and for all the others that had started by then.
//!
//! On Linux there are thousands of them in the folders of the system, and to know which folders those are we have to
//! start GCC and `ld` four times. What they answer is written down in the same way.
//!
//! It is as if the whole build had linked when the first one looked. If something comes, goes or takes the place of
//! something else, the folder is another one, and somebody looks again. Whoever keeps a program looks too, with their
//! own eyes, before they do.
//!
//! On Linux a library can be a text that has the linker read others, and only who opens it knows. That is so in every
//! folder of the system, with thousands of files. So what they name is written down too, and as long as every stamp is
//! the same nobody opens them again.

use std::io;
use std::path::Path;

use chispa_store::{Digest, Store};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::arguments::Reason;
use crate::key::Key;
use crate::libraries::{Found, Installed};
use crate::stamp::{Moment, Stamp};

/// A folder with less than a hundred names takes no time. On the disks of a Mac each one makes it 32 bytes larger. On
/// most disks of Linux no folder is smaller than this, so there it goes for all of them.
const LARGE: i64 = 100 * 32;

/// What somebody has seen in a folder.
#[derive(Serialize, Deserialize)]
struct Seen {
    /// When they started to look.
    at: Moment,
    /// How the folder was then.
    folder: Stamp,
    libraries: Digest,
}

/// What the libraries of a folder name.
#[derive(Serialize, Deserialize)]
struct Texts {
    /// The digest of the folder without that.
    folder: Digest,
    /// Also what was not there, because it can come.
    named: Vec<Found>,
}

/// The digest of the libraries in a folder as they are now. Somebody asks for the stamp of each, and opens them only if
/// one is not as it was.
fn now(folder: &Path, store: &Store) -> io::Result<Digest> {
    let at = Moment::now();
    let installed = Installed::look(folder)?;
    let mut name = Key::new("what the libraries of a folder name");
    name.add("folder", &folder.to_string_lossy());
    let (name, alone) = (name.digest(), installed.digest(&[]));
    let is_as_it_was = |(file, stamp): &Found| Stamp::of(file).ok() == *stamp;
    let is_good = |it: &Texts| it.folder == alone && it.named.iter().all(is_as_it_was);
    if let Some(known) = store.records::<Texts>(&name).into_iter().find(is_good) {
        return Ok(installed.digest(&known.named));
    }
    let named = installed.named()?;
    let digest = installed.digest(&named);
    // One that is as new as this can change again and not show it.
    let mut stamps = installed.libraries().iter().chain(&named).filter_map(|it| it.1.as_ref());
    if stamps.all(|it| it.is_older_than(at)) {
        // Without this the next one opens them too.
        let _ = store.replace(&name, &Texts { folder: alone, named }, &[]);
    }
    Ok(digest)
}

/// What somebody has been told.
#[derive(Serialize, Deserialize)]
struct Told<T> {
    /// When they started to ask.
    at: Moment,
    answer: T,
}

/// Who looks at what is installed.
pub(crate) struct Eyes<'a> {
    /// When the build started that they belong to. Whoever has none looks with their own eyes.
    started: Option<Moment>,
    /// Where everybody writes down what they see.
    store: &'a Store,
}

impl<'a> Eyes<'a> {
    /// For a build that started then, if we know when.
    pub fn since(started: Option<Moment>, store: &'a Store) -> Self {
        Self { started, store }
    }

    /// For whoever has to see it as it is now.
    pub fn of_ones_own(store: &'a Store) -> Self {
        Self::since(None, store)
    }

    /// The digest of the libraries in a folder, as somebody has seen them since this build started, or as they are now.
    pub fn at(&self, folder: &Path) -> io::Result<Digest> {
        let store = self.store;
        let look = || now(folder, store);
        let (Some(started), Ok(stamp)) = (self.started, Stamp::of(folder)) else { return look() };
        if stamp.size < LARGE {
            return look();
        }
        let mut name = Key::new("look at what is installed");
        name.add("folder", &folder.to_string_lossy());
        let (name, at) = (name.digest(), Moment::now());
        let is_good = |it: &Seen| it.folder == stamp && (started..=at).contains(&it.at);
        if let Some(known) = store.records::<Seen>(&name).into_iter().find(is_good) {
            return Ok(known.libraries);
        }
        let libraries = look()?;
        // One that is as new as this can change again and not show it.
        if stamp.is_older_than(at) {
            // Without this the next one looks too.
            let _ = store.replace(&name, &Seen { at, folder: stamp, libraries }, &[]);
        }
        Ok(libraries)
    }

    /// What some programs answer, as they have told somebody since this build started, or as they do now. All that the
    /// answer depends on and that can be another in the same build is in the `question`.
    pub fn told<T: Serialize + DeserializeOwned>(
        &self,
        question: Key,
        ask: impl FnOnce() -> Result<T, Reason>,
    ) -> Result<T, Reason> {
        let (Some(started), store) = (self.started, self.store) else { return ask() };
        let (name, at) = (question.digest(), Moment::now());
        let known = store.records::<Told<T>>(&name).into_iter().find(|it| (started..=at).contains(&it.at));
        if let Some(known) = known {
            return Ok(known.answer);
        }
        let told = Told { at, answer: ask()? };
        // Without this the next one asks too.
        let _ = store.replace(&name, &told, &[]);
        Ok(told.answer)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::thread::sleep;
    use std::time::{Duration, UNIX_EPOCH};

    use tempfile::TempDir;

    use super::*;

    /// A folder with some libraries in it, and a store.
    struct Desk {
        dir: TempDir,
        store: Store,
    }

    impl Desk {
        fn with(libraries: usize) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(&dir.path().join("store")).unwrap();
            let desk = Self { dir, store };
            fs::create_dir(desk.folder()).unwrap();
            (0..libraries).for_each(|it| desk.install(&format!("library-{it}"), "old"));
            desk
        }

        fn folder(&self) -> PathBuf {
            self.dir.path().join("lib")
        }

        fn install(&self, name: &str, text: &str) {
            fs::write(self.folder().join(format!("lib{name}.dylib")), text).unwrap();
        }

        /// What a build that started then finds there.
        fn seen(&self, started: Moment) -> Digest {
            later();
            Eyes::since(Some(started), &self.store).at(&self.folder()).unwrap()
        }

        fn now(&self) -> Digest {
            crate::libraries::installed(&self.folder()).unwrap()
        }
    }

    /// Until the clock says something else.
    fn later() {
        sleep(Duration::from_millis(20));
    }

    /// The name of the library stays, so the folder does not show that it is another one.
    #[test]
    fn a_build_looks_once_and_the_next_one_looks_again() {
        let desk = Desk::with(200);
        let first = Moment::now();
        let before = desk.seen(first);
        assert_eq!(before, desk.now());
        desk.install("library-7", "new");
        assert_eq!(desk.seen(first), before, "somebody has looked at all of them again");
        let second = Moment::now();
        assert_eq!(desk.seen(second), desk.now());
        assert_ne!(desk.seen(second), before);
        assert_eq!(desk.seen(first), desk.now(), "what the others see is as good");
    }

    #[test]
    fn a_library_that_comes_or_goes_is_seen_at_once() {
        let desk = Desk::with(200);
        let build = Moment::now();
        desk.seen(build);
        desk.install("another", "");
        assert_eq!(desk.seen(build), desk.now());
        fs::remove_file(desk.folder().join("liblibrary-7.dylib")).unwrap();
        assert_eq!(desk.seen(build), desk.now());
    }

    #[test]
    fn who_does_not_know_when_the_build_started_looks() {
        let desk = Desk::with(200);
        desk.seen(Moment::now());
        desk.install("library-7", "new");
        assert_eq!(Eyes::since(None, &desk.store).at(&desk.folder()).unwrap(), desk.now());
        // Somebody has put the clock back since then.
        let in_an_hour = Moment::from(UNIX_EPOCH.elapsed().unwrap() + Duration::from_secs(3600));
        assert_eq!(desk.seen(in_an_hour), desk.now());
    }

    /// `libc.so` is a text in most Linux, and what it names is in another folder.
    #[test]
    fn what_a_text_names_counts_also_if_nobody_opens_it_again() {
        let desk = Desk::with(3);
        let [other, last] = ["other.so.6", "last.so.6"].map(|it| desk.dir.path().join(it));
        fs::write(desk.folder().join("libc.so"), format!("GROUP ( {} {} )", other.display(), last.display())).unwrap();
        fs::write(&other, "\0one").unwrap();
        let look = || {
            later();
            let seen = now(&desk.folder(), &desk.store).unwrap();
            assert_eq!(seen, desk.now());
            assert_eq!(now(&desk.folder(), &desk.store).unwrap(), seen, "from what somebody has written down");
            seen
        };
        let first = look();
        fs::write(&other, "\0two").unwrap();
        let second = look();
        fs::write(&last, "\0it was not there before").unwrap();
        let third = look();
        fs::write(desk.folder().join("libc.so"), format!("GROUP ( {} )", last.display())).unwrap();
        let fourth = look();
        let all = [first, second, third, fourth];
        assert!((1..4).all(|it| !all[..it].contains(&all[it])), "{all:?}");
    }

    #[test]
    fn a_folder_that_is_not_there_has_no_libraries() {
        let desk = Desk::with(0);
        fs::remove_dir(desk.folder()).unwrap();
        assert_eq!(desk.seen(Moment::now()), desk.now());
    }

    #[test]
    fn a_build_asks_once_and_the_next_one_asks_again() {
        let desk = Desk::with(0);
        let ask = |started: Option<Moment>, what: &str, answer: u32| {
            later();
            let mut question = Key::new("question");
            question.add("what", what);
            Eyes::since(started, &desk.store).told(question, || Ok(answer)).unwrap()
        };
        let first = Some(Moment::now());
        assert_eq!(ask(first, "where", 1), 1);
        assert_eq!(ask(first, "where", 2), 1, "somebody has asked again");
        assert_eq!(ask(first, "when", 3), 3, "that is another question");
        assert_eq!(ask(None, "where", 4), 4);
        let second = Some(Moment::now());
        assert_eq!(ask(second, "where", 5), 5);
        assert_eq!(ask(first, "where", 6), 5, "what the others hear is as good");
        let refused = Eyes::since(second, &desk.store).told::<u32>(Key::new("another"), || Err("no".into()));
        assert_eq!(refused, Err("no".into()));
        assert_eq!(Eyes::since(second, &desk.store).told(Key::new("another"), || Ok(7)), Ok(7), "that was no answer");
    }
}
