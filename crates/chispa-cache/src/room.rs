//! Keeps the cache from filling the disk.
//!
//! Whoever stores something notes how much it was. When that adds up, a process of its own deletes what was
//! used longest ago, and no build waits for it. On a disk where hardly anything fits any more nobody can store
//! or note anything, so there every compile sends for that process if it has not come for a while.
//!
//! What counts is what would come back. On a Mac the copies in a worktree share their blocks with what is here, so
//! that is nothing until the worktree goes. Nobody tells us when, so somebody looks once an hour too.

use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::iter;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chispa_store::{Store, own_size};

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

/// Its date says when somebody looked at the size of it all for the last time.
const LOOKED: &str = "looked";

/// How long to wait before looking again on a disk that stays full. There may be nothing of ours to delete, and to find
/// that out every file has to be looked at.
const A_WHILE: Duration = Duration::from_secs(60);

/// How long to wait before looking again, however little was stored.
const AN_HOUR: Duration = Duration::from_secs(60 * 60);

/// Megabytes that can be stored before somebody looks at the size of it all, which takes a moment. If fewer are free,
/// so many may never be stored.
const ENOUGH: u64 = 512;

/// How many times to try to delete a folder that others were using a moment ago.
const ATTEMPTS: usize = 9;

/// The hours without anybody using a part of programs after which it goes away. The first one is for when there is room.
const UNUSED: [u64; 4] = [7 * 24, 24, 4, 1];

/// Notes that the cache in a directory has grown by some bytes, and has somebody make room if it is time.
pub(crate) fn grew(cache: &Path, bytes: u64) -> io::Result<()> {
    if is_time(cache, bytes)? { behind::start([behind::MAKE_ROOM]) } else { Ok(()) }
}

/// Has somebody make room if the disk is almost full, whoever filled it.
pub(crate) fn watch(cache: &Path) -> io::Result<()> {
    if needs_room(cache, sys::free_space(cache)?) { behind::start([behind::MAKE_ROOM]) } else { Ok(()) }
}

/// Whether to look at a cache when so many bytes are free on its disk.
fn needs_room(cache: &Path, free: u64) -> bool {
    free < ENOUGH << 20 && last_look(cache).is_none_or(|ago| ago > A_WHILE)
}

/// How long ago somebody looked at the size of it all, if we know.
fn last_look(cache: &Path) -> Option<Duration> {
    fs::metadata(cache.join(LOOKED)).and_then(|it| it.modified()).ok()?.elapsed().ok()
}

fn is_time(cache: &Path, bytes: u64) -> io::Result<bool> {
    let mut grown = File::options().append(true).create(true).mode(0o600).open(cache.join(GROWN))?;
    grown.write_all(&vec![b'.'; bytes.div_ceil(1 << 20) as usize])?;
    let is_time = grown.metadata()?.len() > ENOUGH || last_look(cache).is_some_and(|ago| ago > AN_HOUR);
    if is_time {
        grown.set_len(0)?;
    }
    Ok(is_time)
}

/// Deletes what was used longest ago until the cache in a directory fits in `limit` bytes, with those of the worktrees
/// under review. If the disk is almost full, it takes no more than what it leaves free. It does nothing if somebody else
/// is doing it, because many can send for it at once.
pub(crate) fn make(cache: &Path, limit: u64) -> io::Result<()> {
    let ours = File::open(cache)?;
    if matches!(ours.try_lock(), Err(TryLockError::WouldBlock)) {
        return Ok(());
    }
    // If the disk is so full that this does not fit, the next one looks again at once.
    let looked = File::options().append(true).create(true).mode(0o600).open(cache.join(LOOKED));
    let _ = looked.and_then(|it| it.set_modified(SystemTime::now()));
    let reviews = reviews(cache)?;
    let (mut left, mut done) = (limit, Vec::new());
    for review in &reviews {
        // Each one is good for one worktree only, so all of them together get no more than half.
        done.push(make_in(review, limit / 2 / reviews.len() as u64));
        left = left.saturating_sub(size(review).unwrap_or_default());
    }
    done.push(make_in(cache, left));
    // What cannot be deleted in one place does not keep the rest from going.
    done.into_iter().collect()
}

fn make_in(cache: &Path, limit: u64) -> io::Result<()> {
    let [store, edits] = STORES.map(|it| cache.join(it));
    let cleared = delete_cleared(cache);
    // What one of them does not need is for the next. There are always new edits, and what was there before them is
    // worth more, so those get what is left.
    let parts = clean_parts(cache, limit / 5);
    let limit = limit.saturating_sub(*parts.as_ref().unwrap_or(&(limit / 5)));
    let store = trim(&store, limit / 4 * 3);
    let limit = limit.saturating_sub(*store.as_ref().unwrap_or(&(limit / 4 * 3)));
    let edits = trim(&edits, limit);
    [cleared, parts, store, edits].into_iter().try_for_each(|it| it.map(drop))
}

/// Deletes what was used longest ago until a store fits in `limit` bytes, or in what it leaves free. Says how many are
/// left.
fn trim(root: &Path, limit: u64) -> io::Result<u64> {
    if !fs::exists(root)? {
        return Ok(0);
    }
    let store = Store::open(root)?;
    let left = store.trim(limit)?.left;
    let free = sys::free_space(root)?;
    if left > free { Ok(store.trim((left + free) / 2)?.left) } else { Ok(left) }
}

/// Deletes the parts of programs that nobody uses any more, and says how many bytes are left. The programs that have
/// them go on working.
fn clean_parts(cache: &Path, limit: u64) -> io::Result<u64> {
    let parts = cache.join(PARTS);
    let mut left = 0;
    for hours in UNUSED {
        if_there(chispa_link::clean(&parts, Duration::from_secs(hours * 60 * 60)))?;
        left = bytes(&parts);
        if left <= limit {
            break;
        }
    }
    Ok(left)
}

/// How many bytes the results in the cache of a directory take, with those of the worktrees under review. It only looks.
pub fn size(cache: &Path) -> io::Result<u64> {
    let ours = |name: &str| STORES.contains(&name) || name == PARTS || name.starts_with(CLEARED);
    let size = |it: &Path| folders(it, ours).map(|it| it.iter().map(|it| bytes(it)).sum::<u64>());
    Ok(size(cache)? + reviews(cache)?.iter().filter_map(|it| size(it).ok()).sum::<u64>())
}

/// Deletes all the results in the cache of a directory and in those of the worktrees under review, and says how many
/// bytes that was. Whoever is compiling goes on as if nothing had happened, and does not keep what comes out.
pub fn clear(cache: &Path) -> io::Result<u64> {
    let cleared: Vec<_> = iter::once(cache.to_owned()).chain(reviews(cache)?).map(|it| clear_one(&it)).collect();
    cleared.into_iter().sum()
}

/// The caches of the worktrees under review.
fn reviews(cache: &Path) -> io::Result<Vec<PathBuf>> {
    folders(&cache.join(review::FOLDER), |name| !name.starts_with('.'))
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

/// Deletes the stores that somebody has put aside, now or before being killed. It goes on with the others if one cannot
/// be deleted.
fn delete_cleared(cache: &Path) -> io::Result<u64> {
    let delete = |folder: &PathBuf| {
        let bytes = bytes(folder);
        remove(folder).map(|()| bytes)
    };
    let deleted: Vec<_> = folders(cache, |name| name.starts_with(CLEARED))?.iter().map(delete).collect();
    deleted.into_iter().sum()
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

/// How many bytes would come back without a folder. Somebody may be deleting its files, and what we may not look at does
/// not count.
fn bytes(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let size = |it: fs::DirEntry| match it.metadata() {
        Ok(about) if about.is_dir() => bytes(&it.path()),
        Ok(about) if about.is_file() => own_size(&it.path(), &about),
        _ => 0,
    };
    entries.map(size).sum()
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
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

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
            // Otherwise it would be the same bytes on the disk.
            fs::remove_file(dir.path().join("rlib")).unwrap();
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
        for review in &reviews {
            fill(&review.join("store"), dir.path());
        }
        age(&cache);
        make(&cache, 20_000).unwrap();
        let theirs = reviews.map(|it| size(&it).unwrap());
        assert!(theirs.iter().all(|it| (1000..=5000).contains(it)), "{theirs:?}");
        assert_eq!(size(&cache).unwrap(), everybody + theirs.iter().sum::<u64>());
    }

    /// Puts twenty results of 1000 bytes in a store.
    fn fill(store: &Path, dir: &Path) {
        let store = Store::open(store).unwrap();
        for number in 0..20 {
            fs::write(dir.join("rlib"), [number; 1000]).unwrap();
            let blob = store.put(&dir.join("rlib")).unwrap();
            store.record(&Digest::of(&[number]), &"a record", &[blob]).unwrap();
        }
    }

    #[test]
    fn what_one_store_does_not_need_is_for_the_other() {
        let (dir, cache) = cache();
        let sizes = || STORES.map(|it| bytes(&cache.join(it)) / 1000);
        fill(&cache.join("edits"), dir.path());
        age(&cache);
        make(&cache, 20_000).unwrap();
        assert!(matches!(sizes(), [1, 16..=18]), "{:?}: there is room", sizes());
        fill(&cache.join("store"), dir.path());
        age(&cache);
        make(&cache, 20_000).unwrap();
        assert!(matches!(sizes(), [13..=15, 3..=6]), "{:?}: the edits get what is left", sizes());
    }

    /// Somebody has built once with `sudo`, and since then there is a folder that only the system can enter.
    #[test]
    fn what_we_may_not_enter_does_not_keep_the_rest_from_going() {
        let (_dir, cache) = cache();
        let folder = cache.join("cleared-1-store/blobs");
        fs::create_dir_all(folder.join("ab")).unwrap();
        age(&cache);
        let taken = size(&cache).unwrap();
        let allow = |mode| fs::set_permissions(&folder, Permissions::from_mode(mode)).unwrap();
        allow(0);
        let (still_taken, made) = (size(&cache), make(&cache, 0));
        allow(0o700);
        assert_eq!(still_taken.unwrap(), taken);
        assert!(made.is_err() && folder.exists(), "{made:?}");
        assert_eq!(STORES.map(|it| bytes(&cache.join(it))), [0, 0]);
    }

    #[test]
    fn one_at_a_time_makes_room() {
        let (_dir, cache) = cache();
        let taken = size(&cache).unwrap();
        age(&cache);
        let somebody = File::open(&cache).unwrap();
        somebody.lock().unwrap();
        make(&cache, 0).unwrap();
        assert_eq!(size(&cache).unwrap(), taken, "somebody else is at it");
        drop(somebody);
        make(&cache, 0).unwrap();
        assert!(size(&cache).unwrap() < taken);
    }

    #[test]
    fn a_disk_that_stays_full_is_looked_at_once_in_a_while() {
        let (_dir, cache) = cache();
        assert!(needs_room(&cache, 0) && !needs_room(&cache, ENOUGH << 20));
        make(&cache, u64::MAX).unwrap();
        assert!(!needs_room(&cache, 0), "somebody has just done it");
        looked(&cache, A_WHILE);
        assert!(needs_room(&cache, 0));
    }

    /// As if somebody had looked for the last time a bit longer ago than this.
    fn looked(cache: &Path, ago: Duration) {
        let then = SystemTime::now() - ago - Duration::from_secs(1);
        File::open(cache.join(LOOKED)).unwrap().set_modified(then).unwrap();
    }

    /// What a worktree had too is only here once it is gone, and nobody says so.
    #[test]
    fn it_is_time_again_after_an_hour() {
        let (_dir, cache) = cache();
        make(&cache, u64::MAX).unwrap();
        for (ago, is_wanted) in [(A_WHILE, false), (AN_HOUR, true)] {
            looked(&cache, ago);
            assert_eq!(is_time(&cache, 1).unwrap(), is_wanted, "{ago:?}");
        }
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
