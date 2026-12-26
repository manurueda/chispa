//! What Cargo holds while it builds in a directory, so that nobody else does.

use std::collections::BTreeSet;
use std::fs::{File, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{mem, thread};

use chispa_process::files::if_there;

use super::metadata;

/// Whoever builds is alone with this one.
const BUILD: &str = ".cargo-build-lock";
/// An older Cargo only knows this one, and takes it for itself. The others share it.
const OLDER: &str = ".cargo-lock";
/// Whoever leaves programs where people find them is alone with this one.
const ARTIFACT: &str = ".cargo-artifact-lock";

/// How often to look whether whoever is building has ended.
pub(super) const LOOK: Duration = Duration::from_millis(10);

/// What Cargo says while it waits for that.
pub(super) const WAITS: &str = "    Blocking waiting for file lock on build directory";

/// Takes a lock, or says that somebody has it.
type Take = fn(&File) -> Result<(), TryLockError>;

/// Being alone in some directories. Another Cargo waits until this is gone.
pub struct Lock(Vec<File>);

impl Lock {
    /// Whether Cargo takes it in this directory, because it is the one of a profile.
    pub fn is_in(directory: &Path) -> bool {
        [BUILD, OLDER].iter().any(|it| directory.join(it).exists())
    }

    /// Takes it as Cargo does. If somebody has a part of it we take nothing, because Cargo may take them in another
    /// order, and then each one could wait for the other. That there is nothing to take is another error.
    pub fn take(directories: &BTreeSet<PathBuf>) -> Result<Self, TryLockError> {
        const ALL: [(&str, Take); 3] =
            [(BUILD, File::try_lock), (OLDER, File::try_lock_shared), (ARTIFACT, File::try_lock)];
        let mut taken = Self(Vec::new());
        for (directory, (name, lock)) in directories.iter().flat_map(|it| ALL.map(|lock| (it, lock))) {
            let file = open(directory.join(name)).map_err(TryLockError::Error)?;
            lock(&file)?;
            taken.0.push(file);
        }
        if directories.is_empty() { Err(TryLockError::Error(ErrorKind::NotFound.into())) } else { Ok(taken) }
    }

    /// Takes all that there is of it for us alone, or says that somebody has a part of it. It is for whoever takes away
    /// what is built there, so it does not make what is not there. Every Cargo wants one of those that it finds.
    pub fn take_all(directories: &[PathBuf]) -> Result<Self, TryLockError> {
        let mut taken = Self(Vec::new());
        for lock in directories.iter().flat_map(|it| [BUILD, OLDER, ARTIFACT].map(|name| it.join(name))) {
            let file = if_there(File::options().read(true).write(true).open(lock)).map_err(TryLockError::Error)?;
            let Some(file) = file else { continue };
            file.try_lock()?;
            taken.0.push(file);
        }
        Ok(taken)
    }
}

/// To close them is not enough: a program that somebody is starting at this moment has them open too.
impl Drop for Lock {
    fn drop(&mut self) {
        self.0.iter().for_each(|it| _ = it.unlock());
    }
}

/// Waits until no Cargo builds in these directories of profiles, and keeps the others out while the lock is there. It
/// is for whoever looks at what there is before a Cargo builds. If another one has read the files of before and is not
/// done yet, what it makes comes later, and the next one would take that for new. And what rustc has left there with an
/// old date gets the one that Cargo needs.
///
/// Nothing if somebody sets `stop`, or if nobody can tell whether one is building. Then Cargo does not wait either.
pub fn alone(profiles: &[PathBuf], stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Option<Lock> {
    let lock = wait(profiles, stop, say)?;
    metadata::date(profiles);
    Some(lock)
}

fn wait(profiles: &[PathBuf], stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Option<Lock> {
    let mut waits = false;
    loop {
        match Lock::take_all(profiles) {
            Err(TryLockError::WouldBlock) if !stop.load(Ordering::Relaxed) => {}
            lock => return lock.ok(),
        }
        if !mem::replace(&mut waits, true) {
            say(WAITS);
        }
        thread::sleep(LOOK);
    }
}

/// The directories where Cargo had a lock while it built these files. They are several if it builds for another
/// machine, or if it leaves programs in another place.
pub(super) fn places<'a>(built: impl Iterator<Item = &'a Path>) -> BTreeSet<PathBuf> {
    let directories: BTreeSet<_> = built.filter_map(Path::parent).collect();
    directories.into_iter().filter_map(|it| it.ancestors().find(|it| Lock::is_in(it))).map(Path::to_owned).collect()
}

fn open(path: PathBuf) -> io::Result<File> {
    File::options().read(true).write(true).create(true).truncate(false).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(directories: &[&Path]) -> Result<Lock, TryLockError> {
        Lock::take(&directories.iter().map(|it| (*it).to_owned()).collect())
    }

    #[test]
    fn only_one_builds_in_a_directory() {
        let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let [one, two] = dirs.each_ref().map(|it| it.path());
        let lock = take(&[one]).unwrap();
        assert!(matches!(take(&[one]), Err(TryLockError::WouldBlock)));
        assert!(matches!(take(&[one, two]), Err(TryLockError::WouldBlock)));
        assert!(take(&[two]).is_ok(), "whoever got only half of it has let it go");
        drop(lock);
        assert!(take(&[one, two]).is_ok());
        assert!(matches!(take(&[&one.join("nothing")]), Err(TryLockError::Error(_))), "nobody has built there");
        assert!(matches!(take(&[]), Err(TryLockError::Error(_))), "nobody knows where");
    }

    #[test]
    fn whoever_takes_away_what_is_built_is_alone_and_makes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let [one, two] = ["one", "two"].map(|it| dir.path().join(it));
        let take_all = || Lock::take_all(&[one.clone(), two.clone()]);
        std::fs::create_dir_all(&two).unwrap();
        assert!(take_all().is_ok());
        assert_eq!(std::fs::read_dir(&two).unwrap().count(), 0);
        // A newer Cargo shares the one that an older one has for itself.
        let locks: [(&str, Take); 4] = [
            (BUILD, File::try_lock),
            (OLDER, File::try_lock),
            (OLDER, File::try_lock_shared),
            (ARTIFACT, File::try_lock),
        ];
        for (name, lock) in locks {
            let cargo = open(two.join(name)).unwrap();
            lock(&cargo).unwrap();
            assert!(matches!(take_all(), Err(TryLockError::WouldBlock)), "{name}");
            cargo.unlock().unwrap();
            let ours = take_all().unwrap();
            assert!(matches!(lock(&cargo), Err(TryLockError::WouldBlock)), "{name}");
            drop(ours);
        }
    }

    #[test]
    fn the_place_of_a_file_is_where_cargo_locks() {
        let dir = tempfile::tempdir().unwrap();
        let [build, programs] = ["build/debug", "target/debug"].map(|it| dir.path().join(it));
        for (directory, lock) in [(&build, BUILD), (&programs, OLDER)] {
            std::fs::create_dir_all(directory).unwrap();
            open(directory.join(lock)).unwrap();
        }
        let files =
            [build.join("build/leaf/1/out/leaf-1"), build.join("build/leaf/2/run/stdout"), programs.join("tool")];
        assert_eq!(places(files.iter().map(PathBuf::as_path)), [build, programs].into());
        assert!(places([dir.path()].into_iter()).is_empty());
    }

    #[test]
    fn no_cargo_builds_next_to_us() {
        let dir = tempfile::tempdir().unwrap();
        for name in [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"] {
            let theirs = open(dir.path().join(name)).unwrap();
            theirs.lock().unwrap();
            assert!(matches!(take(&[dir.path()]), Err(TryLockError::WouldBlock)), "{name}");
            theirs.unlock().unwrap();
        }
    }

    #[test]
    fn whoever_waits_is_alone_when_the_other_one_has_ended() {
        let dir = tempfile::tempdir().unwrap();
        let (profiles, theirs) = ([dir.path().to_owned()], open(dir.path().join(BUILD)).unwrap());
        let stop = AtomicBool::new(false);
        let mut said = Vec::new();
        theirs.lock().unwrap();
        let lock = alone(&profiles, &stop, &mut |line| {
            said.push(line.to_owned());
            theirs.unlock().unwrap();
        });
        assert!(lock.is_some() && matches!(theirs.try_lock(), Err(TryLockError::WouldBlock)));
        drop(lock);

        theirs.lock().unwrap();
        let gives_up = alone(&profiles, &stop, &mut |line| {
            said.push(line.to_owned());
            stop.store(true, Ordering::Relaxed);
        });
        assert!(gives_up.is_none(), "the other one is still there");
        assert_eq!(said, [WAITS; 2]);
    }

    #[test]
    fn whoever_starts_at_this_moment_does_not_keep_it() {
        let dir = tempfile::tempdir().unwrap();
        let lock = take(&[dir.path()]).unwrap();
        // A process has these from when it starts until it is another program.
        let _theirs: Vec<_> = lock.0.iter().map(|it| it.try_clone().unwrap()).collect();
        drop(lock);
        assert!(take(&[dir.path()]).is_ok());
    }
}
