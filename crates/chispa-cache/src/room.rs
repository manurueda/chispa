//! Keeps the cache from filling the disk.
//!
//! Whoever stores something notes how much it was. When that adds up, a process of its own deletes what was
//! used longest ago, and no build waits for it.

use std::fs::{self, File};
use std::io::{self, Write};
use std::iter;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chispa_store::Store;

use crate::journal::Journal;
use crate::linking::PARTS;
use crate::{behind, review, sys};

/// What every worktree needs when it is new, and the results of edits, each in a store of its own.
pub(crate) const STORES: [&str; 2] = ["store", "edits"];

/// How the name of a store starts from when somebody decides to delete it until it is gone. Whoever is killed with
/// something else to delete calls it like this too.
pub(crate) const CLEARED: &str = "cleared-";

/// Its length is what was stored since the last time, one byte for each megabyte. Many processes can add to
/// that at once.
const GROWN: &str = "grown";

/// Megabytes that can be stored before somebody looks at the size of it all, which takes a moment.
const ENOUGH: u64 = 512;

/// How many times to try to delete a folder that others were using a moment ago.
const ATTEMPTS: usize = 9;

/// The hours without anybody using a part of programs after which it goes away. The first one is for when there is room.
const UNUSED: [u64; 4] = [7 * 24, 24, 4, 1];

/// Notes that the cache in a directory has grown by some bytes, and has somebody make room if it is time.
pub(crate) fn grew(cache: &Path, bytes: u64) -> io::Result<()> {
    if is_time(cache, bytes)? { behind::start([behind::MAKE_ROOM]) } else { Ok(()) }
}

fn is_time(cache: &Path, bytes: u64) -> io::Result<bool> {
    let mut grown = File::options().append(true).create(true).mode(0o600).open(cache.join(GROWN))?;
    grown.write_all(&vec![b'.'; bytes.div_ceil(1 << 20) as usize])?;
    let is_time = grown.metadata()?.len() > ENOUGH;
    if is_time {
        grown.set_len(0)?;
    }
    Ok(is_time)
}

/// Deletes what was used longest ago until the cache in a directory fits in `limit` bytes, with those of the worktrees
/// under review. If the disk is almost full, it takes no more than what it leaves free.
pub(crate) fn make(cache: &Path, limit: u64) -> io::Result<()> {
    let reviews = reviews(cache)?;
    let mut left = limit;
    for review in &reviews {
        // Each one is good for one worktree only, so all of them together get no more than half.
        make_in(review, limit / 2 / reviews.len() as u64)?;
        left = left.saturating_sub(size(review)?);
    }
    make_in(cache, left)
}

fn make_in(cache: &Path, limit: u64) -> io::Result<()> {
    delete_cleared(cache)?;
    clean_parts(cache, limit / 5)?;
    // There are always new edits, and what was there before them is worth more.
    for (store, limit) in STORES.into_iter().zip([limit / 5 * 3, limit / 5]) {
        let root = cache.join(store);
        if !fs::exists(&root)? {
            continue;
        }
        let store = Store::open(&root)?;
        let left = store.trim(limit)?.left;
        let free = sys::free_space(&root)?;
        if left > free {
            store.trim((left + free) / 2)?;
        }
    }
    Ok(())
}

/// Deletes the parts of programs that nobody uses any more. The programs that have them go on working.
fn clean_parts(cache: &Path, limit: u64) -> io::Result<()> {
    let parts = cache.join(PARTS);
    for hours in UNUSED {
        if_there(chispa_link::clean(&parts, Duration::from_secs(hours * 60 * 60)))?;
        if bytes(&parts)? <= limit {
            break;
        }
    }
    Ok(())
}

/// How many bytes the results in the cache of a directory take, with those of the worktrees under review. It only looks.
pub fn size(cache: &Path) -> io::Result<u64> {
    let ours = |name: &str| STORES.contains(&name) || name == PARTS || name.starts_with(CLEARED);
    let folders = with_reviews(cache)?.iter().map(|it| folders(it, ours)).collect::<io::Result<Vec<_>>>()?;
    folders.iter().flatten().map(|it| bytes(it)).sum()
}

/// Deletes all the results in the cache of a directory and in those of the worktrees under review, and says how many
/// bytes that was. Whoever is compiling goes on as if nothing had happened, and does not keep what comes out.
pub fn clear(cache: &Path) -> io::Result<u64> {
    with_reviews(cache)?.iter().map(|it| clear_one(it)).sum()
}

/// The caches of the worktrees under review.
fn reviews(cache: &Path) -> io::Result<Vec<PathBuf>> {
    folders(&cache.join(review::FOLDER), |name| !name.starts_with('.'))
}

/// A cache, and those of the worktrees under review.
fn with_reviews(cache: &Path) -> io::Result<Vec<PathBuf>> {
    Ok([vec![cache.into()], reviews(cache)?].concat())
}

fn clear_one(cache: &Path) -> io::Result<u64> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    for store in STORES.into_iter().chain([PARTS]) {
        // It goes in one step, so nobody ever finds half a store.
        if_there(fs::rename(cache.join(store), cache.join(format!("{CLEARED}{now}-{store}"))))?;
    }
    Journal::new(cache).clear()?;
    Journal::of_tests(cache).clear()?;
    if_there(fs::remove_file(cache.join(GROWN)))?;
    delete_cleared(cache)
}

/// Deletes the stores that somebody has put aside, now or before being killed.
fn delete_cleared(cache: &Path) -> io::Result<u64> {
    let mut freed = 0;
    for folder in folders(cache, |name| name.starts_with(CLEARED))? {
        freed += bytes(&folder)?;
        remove(&folder)?;
    }
    Ok(freed)
}

/// Deletes a folder where nobody starts to write any more. Those who were in the middle of it can still leave something
/// there, and somebody else can be deleting it too.
fn remove(folder: &Path) -> io::Result<()> {
    let once = || if_there(fs::remove_dir_all(folder)).map(drop);
    let is_not_empty = |it: &io::Result<()>| it.as_ref().is_err_and(|it| it.kind() == io::ErrorKind::DirectoryNotEmpty);
    iter::repeat_with(once).take(ATTEMPTS).find(|it| !is_not_empty(it)).unwrap_or_else(once)
}

/// The folders in a directory whose name is one of those.
fn folders(cache: &Path, is_one: impl Fn(&str) -> bool) -> io::Result<Vec<PathBuf>> {
    let entries = if_there(fs::read_dir(cache))?.into_iter().flatten();
    let folders = entries.filter(|it| !it.as_ref().is_ok_and(|it| !is_one(&it.file_name().to_string_lossy())));
    folders.map(|it| Ok(it?.path())).collect()
}

/// The size of all the files in a folder. Somebody may be deleting them.
fn bytes(folder: &Path) -> io::Result<u64> {
    let mut bytes = 0;
    for entry in if_there(fs::read_dir(folder))?.into_iter().flatten() {
        let entry = entry?;
        bytes += match if_there(entry.metadata())? {
            Some(it) if it.is_dir() => self::bytes(&entry.path())?,
            Some(it) if it.is_file() => it.len(),
            _ => 0,
        };
    }
    Ok(bytes)
}

/// It is not an error that something is not there.
fn if_there<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

#[cfg(test)]
mod tests {
    use chispa_store::Digest;
    use tempfile::TempDir;

    use super::*;

    /// A cache with something in both stores, and with things of others.
    fn cache() -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        for name in ["store", "edits"] {
            let store = Store::open(&cache.join(name)).unwrap();
            fs::write(dir.path().join("rlib"), [1; 1000]).unwrap();
            let blob = store.put(&dir.path().join("rlib")).unwrap();
            store.record(&Digest::of(b"leaf"), &"a record", &[blob]).unwrap();
        }
        for folder in ["copies", "parts"] {
            fs::create_dir(cache.join(folder)).unwrap();
        }
        for name in ["journal", "journal.old", GROWN, "secret", "peaks", "copies/one", "parts/one", "permits"] {
            fs::write(cache.join(name), "x").unwrap();
        }
        (dir, cache)
    }

    /// Makes everything in a folder look as if its last use had been an hour ago. What is in use stays.
    fn age(folder: &Path) {
        for path in fs::read_dir(folder).unwrap().map(|it| it.unwrap().path()) {
            if path.is_dir() {
                age(&path);
            } else if path.is_file() {
                File::open(path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
            }
        }
    }

    fn names(cache: &Path) -> Vec<String> {
        let mut names: Vec<_> =
            fs::read_dir(cache).unwrap().map(|it| it.unwrap().file_name().into_string().unwrap()).collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn its_size_is_that_of_the_results() {
        let (dir, cache) = cache();
        let size = size(&cache).unwrap();
        assert!((2000..3000).contains(&size), "{size}");
        assert_eq!(super::size(&dir.path().join("none")).unwrap(), 0);
        assert!(!dir.path().join("none").exists(), "to look creates nothing");
    }

    #[test]
    fn clearing_it_only_deletes_what_was_stored() {
        let (dir, cache) = cache();
        let taken = size(&cache).unwrap();
        // Somebody was killed while clearing it.
        fs::rename(cache.join("edits"), cache.join("cleared-1-edits")).unwrap();
        assert_eq!(size(&cache).unwrap(), taken, "it is still there");
        assert_eq!(clear(&cache).unwrap(), taken);
        assert_eq!(names(&cache), ["copies", "peaks", "permits", "secret"]);
        assert!(cache.join("copies/one").exists());
        assert_eq!((size(&cache).unwrap(), clear(&cache).unwrap()), (0, 0));
        assert_eq!(clear(&dir.path().join("none")).unwrap(), 0);
        Store::open(&cache.join("store")).unwrap();
    }

    #[test]
    fn those_of_the_worktrees_under_review_count_too() {
        let ((dir, cache), (_theirs, theirs)) = (cache(), self::cache());
        let one = size(&cache).unwrap();
        let review = cache.join(review::FOLDER).join("0123");
        fs::create_dir_all(review.parent().unwrap()).unwrap();
        fs::write(review.with_file_name(".DS_Store"), "of Finder").unwrap();
        fs::rename(theirs, &review).unwrap();
        assert_eq!((size(&cache).unwrap(), size(&review).unwrap()), (2 * one, one));
        assert_eq!(clear(&review).unwrap(), one);
        assert_eq!(size(&cache).unwrap(), one, "it has only cleared its own");
        fs::write(dir.path().join("rlib"), "another").unwrap();
        Store::open(&review.join("store")).unwrap().put(&dir.path().join("rlib")).unwrap();
        clear(&cache).unwrap();
        assert_eq!((size(&cache).unwrap(), size(&review).unwrap()), (0, 0));
        assert!(review.join("copies/one").exists(), "that is no result");
    }

    #[test]
    fn all_of_them_together_fit_in_the_limit_and_the_one_of_everybody_goes_last() {
        let (dir, cache) = cache();
        let everybody = size(&cache).unwrap();
        let reviews = ["0123", "4567"].map(|it| cache.join(review::FOLDER).join(it));
        for (which, review) in reviews.iter().enumerate() {
            let store = Store::open(&review.join("store")).unwrap();
            for number in 0..20 {
                fs::write(dir.path().join("rlib"), [which as u8, number].repeat(500)).unwrap();
                let blob = store.put(&dir.path().join("rlib")).unwrap();
                store.record(&Digest::of(&[number]), &"a record", &[blob]).unwrap();
            }
        }
        age(&cache);
        make(&cache, 20_000).unwrap();
        let theirs = reviews.map(|it| size(&it).unwrap());
        assert!(theirs.iter().all(|it| (1000..=5000).contains(it)), "{theirs:?}");
        assert_eq!(size(&cache).unwrap(), everybody + theirs.iter().sum::<u64>());
    }

    #[test]
    fn it_is_time_when_enough_was_stored() {
        let dir = tempfile::tempdir().unwrap();
        let megabytes = |count: u64| is_time(dir.path(), count << 20).unwrap();
        for _ in 0..2 {
            assert!(!megabytes(1));
            assert!(!is_time(dir.path(), 1).unwrap(), "even a small one counts");
            assert!(!megabytes(ENOUGH - 2));
            assert!(megabytes(1));
        }
    }
}
