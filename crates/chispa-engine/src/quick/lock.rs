//! What Cargo holds while it builds in a directory, so that nobody else does.

use std::collections::BTreeSet;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

/// Whoever builds is alone with this one.
const BUILD: &str = ".cargo-build-lock";
/// An older Cargo only knows this one, and takes it for itself. The others share it.
const OLDER: &str = ".cargo-lock";
/// Whoever leaves programs where people find them is alone with this one.
const ARTIFACT: &str = ".cargo-artifact-lock";

/// Takes a lock, or says that somebody has it.
type Take = fn(&File) -> Result<(), TryLockError>;

/// Being alone in some directories. Another Cargo waits until this is gone.
pub(super) struct Lock(Vec<File>);

impl Lock {
    /// Takes it as Cargo does, unless somebody has it or there is nothing to take.
    pub fn take(directories: &BTreeSet<PathBuf>) -> Option<Self> {
        const ALL: [(&str, Take); 3] =
            [(BUILD, File::try_lock), (OLDER, File::try_lock_shared), (ARTIFACT, File::try_lock)];
        let mut taken = Self(Vec::new());
        for (directory, (name, lock)) in directories.iter().flat_map(|it| ALL.map(|lock| (it, lock))) {
            let file = open(directory.join(name))?;
            lock(&file).ok()?;
            taken.0.push(file);
        }
        (!directories.is_empty()).then_some(taken)
    }
}

/// To close them is not enough: a program that somebody is starting at this moment has them open too.
impl Drop for Lock {
    fn drop(&mut self) {
        self.0.iter().for_each(|it| _ = it.unlock());
    }
}

/// The directories where Cargo had a lock while it built these files. They are several if it builds for another
/// machine, or if it leaves programs in another place.
pub(super) fn places<'a>(built: impl Iterator<Item = &'a Path>) -> BTreeSet<PathBuf> {
    let is_one = |it: &&Path| [BUILD, OLDER].iter().any(|lock| it.join(lock).exists());
    let directories: BTreeSet<_> = built.filter_map(Path::parent).collect();
    directories.into_iter().filter_map(|it| it.ancestors().find(is_one)).map(Path::to_owned).collect()
}

fn open(path: PathBuf) -> Option<File> {
    File::options().read(true).write(true).create(true).truncate(false).open(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_builds_in_a_directory() {
        let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let [one, two] = dirs.each_ref().map(|it| it.path().to_owned());
        let lock = Lock::take(&[one.clone()].into()).unwrap();
        assert!(Lock::take(&[one.clone()].into()).is_none());
        assert!(Lock::take(&[one.clone(), two.clone()].into()).is_none());
        assert!(Lock::take(&[two.clone()].into()).is_some(), "whoever got only half of it has let it go");
        drop(lock);
        assert!(Lock::take(&[one.clone(), two].into()).is_some());
        assert!(Lock::take(&[one.join("nothing")].into()).is_none(), "nobody has built there");
        assert!(Lock::take(&BTreeSet::new()).is_none(), "nobody knows where");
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
    fn an_older_cargo_does_not_build_next_to_us_either() {
        let dir = tempfile::tempdir().unwrap();
        let older = open(dir.path().join(".cargo-lock")).unwrap();
        older.lock().unwrap();
        assert!(Lock::take(&[dir.path().to_owned()].into()).is_none());
    }
}
