//! The directory where a run builds everything. It is ours: we make it, empty it and delete it, and we
//! write nowhere else.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

/// The names of our directories start like this. Whatever has another name belongs to somebody else.
const RUN: &str = "run-";
/// Whoever starts holds this one meanwhile, so that nobody takes a run that is starting for a dead one.
const DOOR: &str = "door";
/// A run holds the one in its directory for as long as it lives. The system lets go of it if the run dies.
const ALIVE: &str = "alive";
/// Nobody deletes a directory with this file in it, except a person.
const KEPT: &str = "kept";

/// The directory of one run. It is deleted together with this value.
///
/// If a run is killed there is nobody left to delete it, so the next one does.
#[derive(Debug)]
pub struct Workshop {
    root: PathBuf,
    _alive: File,
}

impl Workshop {
    /// Makes one inside `place`, after deleting what dead runs left there.
    pub fn open(place: &Path, run: &str) -> Result<Self, String> {
        let name = format!("{RUN}{run}");
        Self::make(place, &name).map_err(|error| format!("{}: {error}", place.join(name).display()))
    }

    fn make(place: &Path, name: &str) -> io::Result<Self> {
        fs::create_dir_all(place)?;
        let _door = enter(place)?;
        let root = place.canonicalize()?.join(name);
        fs::create_dir(&root)?;
        let alive = File::create(root.join(ALIVE))?;
        alive.lock()?;
        Ok(Self { root, _alive: alive })
    }

    /// Where it is.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Leaves everything there for whoever has to find out what happened.
    pub fn keep(&self) -> io::Result<()> {
        File::create(self.root.join(KEPT)).map(drop)
    }
}

impl Drop for Workshop {
    fn drop(&mut self) {
        // If something cannot be deleted, the next run tries again.
        if !self.root.join(KEPT).exists() {
            let _ = fs::remove_dir_all(&self.root);
        }
        let _ = self.root.parent().map(enter);
    }
}

/// Holds the door, and deletes what dead runs left behind it. What they had started may still be running,
/// and make a directory again after somebody deleted it.
fn enter(place: &Path) -> io::Result<File> {
    let door = File::create(place.join(DOOR))?;
    door.lock()?;
    for entry in fs::read_dir(place)? {
        let entry = entry?;
        let ours = entry.file_name().as_encoded_bytes().starts_with(RUN.as_bytes());
        if ours && !is_alive(&entry.path()) && !entry.path().join(KEPT).exists() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    Ok(door)
}

fn is_alive(root: &Path) -> bool {
    File::open(root.join(ALIVE)).is_ok_and(|alive| matches!(alive.try_lock(), Err(TryLockError::WouldBlock)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_left_when_it_ends() {
        let place = tempfile::tempdir().unwrap();
        let workshop = Workshop::open(place.path(), "1").unwrap();
        let root = workshop.root().to_owned();
        assert!(root.starts_with(place.path().canonicalize().unwrap()));
        fs::create_dir_all(root.join("a/b")).unwrap();
        drop(workshop);
        assert!(!root.exists());
    }

    #[test]
    fn what_a_killed_run_left_is_deleted_and_what_a_living_one_uses_is_not() {
        let place = tempfile::tempdir().unwrap();
        let living = Workshop::open(place.path(), "living").unwrap();
        let killed = Workshop::open(place.path(), "killed").unwrap();
        let left = killed.root().to_owned();
        fs::write(left.join("big"), "x").unwrap();
        // The system closes the files of a program that dies, and nothing else happens.
        let Workshop { root: _, _alive } = &killed;
        _alive.unlock().unwrap();
        let next = Workshop::open(place.path(), "next").unwrap();
        assert!(!left.exists());
        assert!(living.root().exists() && next.root().exists());
        std::mem::forget(killed);
    }

    /// What a killed run left running makes its directory again, without the file that says who lives there.
    #[test]
    fn a_directory_that_came_back_is_deleted_too() {
        let place = tempfile::tempdir().unwrap();
        let back = place.path().join("run-7/tree/target");
        fs::create_dir_all(&back).unwrap();
        let workshop = Workshop::open(place.path(), "8").unwrap();
        assert!(!place.path().join("run-7").exists());
        fs::create_dir_all(&back).unwrap();
        drop(workshop);
        assert!(!place.path().join("run-7").exists());
    }

    #[test]
    fn what_somebody_has_to_look_at_stays_there() {
        let place = tempfile::tempdir().unwrap();
        let workshop = Workshop::open(place.path(), "1").unwrap();
        let evidence = workshop.root().join("wrong");
        fs::write(&evidence, "x").unwrap();
        workshop.keep().unwrap();
        drop(workshop);
        drop(Workshop::open(place.path(), "2").unwrap());
        assert!(evidence.exists());
    }

    #[test]
    fn files_of_other_people_are_not_ours_to_delete() {
        let place = tempfile::tempdir().unwrap();
        fs::create_dir(place.path().join("theirs")).unwrap();
        fs::write(place.path().join("theirs/thesis.txt"), "x").unwrap();
        drop(Workshop::open(place.path(), "1").unwrap());
        assert!(place.path().join("theirs/thesis.txt").exists());
    }
}
