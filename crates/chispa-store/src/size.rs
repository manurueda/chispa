//! What files take on the disk, and what would come back without them.
//!
//! On a Mac a file and its copies share their blocks until somebody writes in one of them, and everywhere a file can
//! have several names. The disk gets the blocks back when the last one goes. So what would come back without a folder
//! is less than what `du` says of it, and more than what each file would give back alone.

use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::sys;

/// What some files and folders take.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Size {
    /// What would come back if all of them went at once.
    pub own: u64,
    /// What `du` counts besides. Other files have it too, so it takes no room of its own.
    pub shared: u64,
}

/// Looks at some files, and at every one in some folders. What we may not look at does not count, and links are not
/// followed.
pub fn size_of(paths: &[PathBuf]) -> Size {
    let mut files = HashMap::new();
    paths.iter().for_each(|it| look(it, &mut files));
    let mut families: HashMap<_, Vec<&Content>> = HashMap::new();
    for file in files.values().filter(|it| it.names <= it.found) {
        families.entry(file.family).or_default().push(file);
    }
    let own: u64 = families.values().map(|it| come_back(it)).sum();
    Size { own, shared: files.values().map(|it| it.whole).sum::<u64>() - own }
}

/// How many bytes would come back if a file went alone.
pub(crate) fn own_size(file: &Path, about: &Metadata) -> u64 {
    Content::of(file, about).private
}

/// What has one or more names in the file system.
struct Content {
    whole: u64,
    /// How much of it is in no other file.
    private: u64,
    /// The same for all those that share all their blocks, and how many those are if they are more than one.
    family: Family,
    clones: usize,
    /// How many names it has, and how many of them we have come across.
    names: u64,
    found: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Family {
    /// The volume and what macOS calls the clones.
    Clones(u64, u64),
    /// The volume and the number of the only file.
    Alone(u64, u64),
}

impl Content {
    fn of(file: &Path, about: &Metadata) -> Self {
        // A compressed one has fewer blocks than its length says, and one that was written just now may have none yet.
        let blocks = Some(about.blocks() * 512).filter(|it| cfg!(target_vendor = "apple") && *it > 0);
        let whole = blocks.map_or(about.len(), |it| it.min(about.len()));
        let shared = sys::clones(file);
        let has_clones = shared.files > 1;
        let family = if has_clones {
            Family::Clones(about.dev(), shared.family)
        } else {
            Family::Alone(about.dev(), about.ino())
        };
        // One without clones can say that nothing of it is private: a snapshot of the disk still has it. When that
        // goes, so does what we have deleted. If it says that a part is, somebody has written in a clone of it. That
        // one is none any more, and still has all the rest.
        let private = if has_clones || shared.private > 0 { whole.min(shared.private) } else { whole };
        Self { whole, private, family, clones: shared.files as usize, names: about.nlink(), found: 0 }
    }
}

/// How many bytes would come back if these files of a family went. If they are all of it, what they share does too.
fn come_back(family: &[&Content]) -> u64 {
    let is_all = family.len() > 1 && family.len() >= family[0].clones;
    if is_all { family[0].whole } else { family.iter().map(|it| it.private).sum() }
}

/// Adds a file, or those below a folder, to those that we have come across.
fn look(path: &Path, files: &mut HashMap<(u64, u64), Content>) {
    let Ok(about) = fs::symlink_metadata(path) else { return };
    if about.is_dir() {
        fs::read_dir(path).into_iter().flatten().flatten().for_each(|it| look(&it.path(), files));
    } else if about.is_file() {
        files.entry((about.dev(), about.ino())).or_insert_with(|| Content::of(path, &about)).found += 1;
    }
}

#[cfg(test)]
mod tests {
    use std::slice::from_ref;

    use super::*;

    /// A folder with a file of 100,000 bytes, and another folder.
    fn desk() -> (tempfile::TempDir, [PathBuf; 2]) {
        let dir = tempfile::tempdir().unwrap();
        let folders = ["ours", "theirs"].map(|it| dir.path().join(it));
        folders.iter().for_each(|it| fs::create_dir(it).unwrap());
        fs::write(folders[0].join("one"), [7; 100_000]).unwrap();
        (dir, folders)
    }

    #[test]
    fn a_folder_takes_what_its_files_take() {
        let (_dir, [ours, theirs]) = desk();
        fs::create_dir(ours.join("below")).unwrap();
        fs::write(ours.join("below/two"), [8; 5000]).unwrap();
        std::os::unix::fs::symlink(&ours, theirs.join("link")).unwrap();
        assert_eq!(size_of(&[ours.clone(), theirs.clone()]), Size { own: 105_000, shared: 0 });
        assert_eq!(size_of(&[ours.join("one"), ours.join("one")]), Size { own: 100_000, shared: 0 });
        assert_eq!(size_of(&[theirs.join("link"), theirs.join("none"), theirs]), Size::default());
    }

    #[test]
    fn a_file_with_two_names_counts_once_and_goes_with_the_last_one() {
        let (_dir, [ours, theirs]) = desk();
        fs::hard_link(ours.join("one"), ours.join("two")).unwrap();
        assert_eq!(size_of(from_ref(&ours)), Size { own: 100_000, shared: 0 });
        fs::hard_link(ours.join("one"), theirs.join("three")).unwrap();
        assert_eq!(size_of(from_ref(&ours)), Size { own: 0, shared: 100_000 });
        assert_eq!(size_of(&[ours, theirs]), Size { own: 100_000, shared: 0 });
    }

    #[test]
    #[cfg(target_vendor = "apple")]
    fn clones_count_once_and_go_with_the_last_one() {
        let (_dir, [ours, theirs]) = desk();
        let one = fs::File::open(ours.join("one")).unwrap();
        assert!(crate::sys::clone(&one, &ours.join("two")).unwrap());
        assert_eq!(size_of(from_ref(&ours)), Size { own: 100_000, shared: 100_000 });
        assert!(crate::sys::clone(&one, &theirs.join("three")).unwrap());
        assert_eq!(size_of(from_ref(&ours)), Size { own: 0, shared: 200_000 });
        assert_eq!(size_of(&[ours, theirs]), Size { own: 100_000, shared: 200_000 });
    }

    /// Whoever puts a program in another worktree writes other names in it.
    #[test]
    #[cfg(target_vendor = "apple")]
    fn a_clone_that_somebody_has_written_in_still_has_the_rest() {
        let (_dir, [ours, theirs]) = desk();
        let one = fs::File::open(ours.join("one")).unwrap();
        assert!(crate::sys::clone(&one, &theirs.join("two")).unwrap());
        let two = fs::File::options().write(true).open(theirs.join("two")).unwrap();
        std::os::unix::fs::FileExt::write_all_at(&two, b"another name", 50_000).unwrap();
        two.sync_all().unwrap();
        let Size { own, shared } = size_of(from_ref(&ours));
        assert!((1..50_000).contains(&own) && own + shared == 100_000, "{own} and {shared}");
        // Nothing of a file goes while somebody has it open.
        drop(two);
        fs::remove_file(theirs.join("two")).unwrap();
        assert_eq!(size_of(&[ours]), Size { own: 100_000, shared: 0 });
    }
}
