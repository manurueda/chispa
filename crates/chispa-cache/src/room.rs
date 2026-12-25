//! Keeps the cache from filling the disk.
//!
//! Whoever stores something notes how much it was. When that adds up, a process of its own deletes what was
//! used longest ago, and no build waits for it. On a disk where hardly anything fits any more nobody can store
//! or note anything, so there every compile sends for that process if it has not come for a while.
//!
//! What counts is what would come back. On a Mac the copies in a worktree share their blocks with what is here, so that
//! is nothing until the worktree goes. Nobody tells us when, so every compile sees to it that somebody looks once an
//! hour, also if it has found everything and stores nothing.

use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::iter;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chispa_process::files::if_there;
use chispa_store::{Size, Store, size_of};

use crate::journal::Journal;
use crate::linking::PARTS;
use crate::{behind, review, sys};

/// What every worktree needs when it is new, and the results of edits, each in a store of its own.
pub(crate) const STORES: [&str; 2] = ["store", "edits"];

/// How the name of a store starts from when somebody decides to delete it until it is gone: a number comes after it,
/// and what it was called. Whoever can be killed with something else to delete calls it like this too, with one of
/// these words.
pub(crate) const CLEARED: &str = "cleared-";
const FOR_A_MOMENT: [&str; 3] = ["asked", "check", "processor"];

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

/// The hours without anybody using a part of programs after which it goes away. The first one is for when there is
/// room.
const UNUSED: [u64; 4] = [7 * 24, 24, 4, 1];

/// Has somebody make room, for whoever has taken away many copies of what is in the cache. What shared its room with
/// them counts from then on.
pub fn make_room() -> io::Result<()> {
    behind::start([behind::MAKE_ROOM])
}

/// Notes that the cache in a directory has grown by some bytes, and has somebody make room if it is time.
pub(crate) fn grew(cache: &Path, bytes: u64) -> io::Result<()> {
    if is_time(cache, bytes)? { behind::start([behind::MAKE_ROOM]) } else { Ok(()) }
}

/// Has somebody make room if the disk is almost full, whoever filled it, or if nobody has looked for long.
pub(crate) fn watch(cache: &Path) -> io::Result<()> {
    if needs_room(cache, sys::free_space(cache)?) { behind::start([behind::MAKE_ROOM]) } else { Ok(()) }
}

/// Whether to look at a cache when so many bytes are free on its disk.
fn needs_room(cache: &Path, free: u64) -> bool {
    let is_full = free < ENOUGH << 20;
    // Where nobody has ever looked there is little yet.
    last_look(cache).map_or(is_full, |ago| ago > if is_full { A_WHILE } else { AN_HOUR })
}

/// How long ago somebody looked at the size of it all, if we know.
fn last_look(cache: &Path) -> Option<Duration> {
    fs::metadata(cache.join(LOOKED)).and_then(|it| it.modified()).ok()?.elapsed().ok()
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
/// under review. It does nothing if somebody else is doing it, because many can send for it at once.
pub(crate) fn make(cache: &Path, limit: u64) -> io::Result<()> {
    let ours = File::open(cache)?;
    if matches!(ours.try_lock(), Err(TryLockError::WouldBlock)) {
        return Ok(());
    }
    // If the disk is so full that this does not fit, the next one looks again at once.
    let looked = File::options().append(true).create(true).mode(0o600).open(cache.join(LOOKED));
    let _ = looked.and_then(|it| it.set_modified(SystemTime::now()));
    let limit = most(limit, sys::free_space(cache)?, || Ok(size(cache)?.own))?;
    let reviews = reviews(cache)?;
    let (mut left, mut done) = (limit, Vec::new());
    for review in &reviews {
        // Each one is good for one worktree only, so all of them together get no more than half.
        done.push(make_in(review, limit / 2 / reviews.len() as u64));
        left = left.saturating_sub(size(review).unwrap_or_default().own);
    }
    done.push(make_in(cache, left));
    // What cannot be deleted in one place does not keep the rest from going.
    done.into_iter().collect()
}

/// How much may stay. On a disk that is almost full that is less than the limit: as much as is free then.
fn most(limit: u64, free: u64, taken: impl FnOnce() -> io::Result<u64>) -> io::Result<u64> {
    // To know what it takes, somebody has to look at every file.
    if free >= limit { Ok(limit) } else { Ok(limit.min((taken()? + free) / 2)) }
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
    cleared.and([parts, store, edits].into_iter().try_for_each(|it| it.map(drop)))
}

/// Deletes what was used longest ago until a store fits in `limit` bytes, and says how many are left.
fn trim(root: &Path, limit: u64) -> io::Result<u64> {
    if fs::exists(root)? { Ok(Store::open(root)?.trim(limit)?.left) } else { Ok(0) }
}

/// Deletes the parts of programs that nobody uses any more, and says how many bytes are left. The programs that have
/// them go on working.
fn clean_parts(cache: &Path, limit: u64) -> io::Result<u64> {
    let parts = [cache.join(PARTS)];
    let mut left = 0;
    for hours in UNUSED {
        if_there(chispa_link::clean(&parts[0], Duration::from_secs(hours * 60 * 60)))?;
        left = size_of(&parts).own;
        if left <= limit {
            break;
        }
    }
    Ok(left)
}

/// What the results in the cache of a directory take, with those of the worktrees under review. It only looks.
pub fn size(cache: &Path) -> io::Result<Size> {
    let ours = |name: &str| STORES.contains(&name) || name == PARTS || is_cleared(name);
    let mut all = folders(cache, ours)?;
    all.extend(reviews(cache)?.iter().filter_map(|it| folders(it, ours).ok()).flatten());
    Ok(size_of(&all))
}

/// Deletes all the results in the cache of a directory and in those of the worktrees under review, and says how many
/// bytes come back. Whoever is compiling goes on as if nothing had happened, and does not keep what comes out.
pub fn clear(cache: &Path) -> io::Result<u64> {
    let own = size(cache)?.own;
    let cleared: Vec<_> = iter::once(cache.to_owned()).chain(reviews(cache)?).map(|it| clear_one(&it)).collect();
    cleared.into_iter().collect::<io::Result<()>>().map(|()| own)
}

/// The caches of the worktrees under review.
fn reviews(cache: &Path) -> io::Result<Vec<PathBuf>> {
    folders(&cache.join(review::FOLDER), |name| !name.starts_with('.'))
}

fn clear_one(cache: &Path) -> io::Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    // Somebody may have chosen a folder where there was another one with this name.
    for store in STORES.into_iter().filter(|it| Store::is_in(&cache.join(it))) {
        // It goes in one step, so nobody ever finds half a store.
        if_there(fs::rename(cache.join(store), cache.join(format!("{CLEARED}{now}-{store}"))))?;
    }
    Journal::new(cache).clear()?;
    Journal::of_tests(cache).clear()?;
    forget(&cache.join(GROWN))?;
    let cleared = delete_cleared(cache);
    // Each of these goes in one step too. That takes a bit of room, and now there is some.
    cleared.and(if_there(chispa_link::clean(&cache.join(PARTS), Duration::ZERO)).map(drop))
}

/// Deletes a file of ours, if there is one. A folder with its name is of somebody else too.
pub(crate) fn forget(file: &Path) -> io::Result<()> {
    if file.is_dir() { Ok(()) } else { if_there(fs::remove_file(file)).map(drop) }
}

/// Deletes the stores that somebody has put aside, now or before being killed. It goes on with the others if one cannot
/// be deleted. What is only there for a moment can be in use now, and goes [an hour later](crate::leftovers::sweep).
fn delete_cleared(cache: &Path) -> io::Result<()> {
    let deleted: Vec<_> = folders(cache, is_put_aside)?.iter().map(|it| remove(it)).collect();
    deleted.into_iter().collect()
}

/// Whether a folder is called like those that we delete. Somebody may have chosen a folder with things of their own,
/// and `cleared-2024` can be one of them.
pub(crate) fn is_cleared(name: &str) -> bool {
    let word = name.strip_prefix(CLEARED).and_then(|it| it.split('-').next());
    is_put_aside(name) || word.is_some_and(|it| FOR_A_MOMENT.contains(&it))
}

/// Whether a folder is called like a store that somebody has put aside.
fn is_put_aside(name: &str) -> bool {
    let is_number = |it: &str| !it.is_empty() && it.bytes().all(|it| it.is_ascii_digit());
    let is_store = |it: &str| STORES.contains(&it) || it == PARTS;
    let parts = name.strip_prefix(CLEARED).and_then(|it| it.split_once('-'));
    parts.is_some_and(|(when, what)| is_number(when) && is_store(what))
}

/// Deletes a folder where nobody starts to write any more. Those who were in the middle of it can still leave something
/// there, and somebody else can be deleting it too.
pub fn remove(folder: &Path) -> io::Result<()> {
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

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::thread::sleep;

    use chispa_store::Digest;
    use tempfile::TempDir;

    use super::*;

    /// A cache with something in both stores, and with things of others.
    fn cache() -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let part = format!("parts/{}", Digest::of(b"part"));
        for name in ["store", "edits"] {
            let store = Store::open(&cache.join(name)).unwrap();
            fs::write(dir.path().join("rlib"), [1; 1000]).unwrap();
            let blob = store.put(&dir.path().join("rlib")).unwrap();
            store.record(&Digest::of(b"leaf"), &"a record", &[blob]).unwrap();
            // Otherwise it would be the same bytes on the disk.
            fs::remove_file(dir.path().join("rlib")).unwrap();
        }
        for folder in ["copies", &part] {
            fs::create_dir_all(cache.join(folder)).unwrap();
            fs::write(cache.join(folder).join("one"), "x").unwrap();
        }
        for name in ["journal", "journal.old", GROWN, "secret", "peaks", "permits"] {
            fs::write(cache.join(name), "x").unwrap();
        }
        // macOS may need a moment to see that nobody else has those bytes any more.
        (0..1000).take_while(|_| own(&cache) < 2000).for_each(|_| sleep(Duration::from_millis(5)));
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

    /// How many bytes would come back without the cache in a directory.
    fn own(cache: &Path) -> u64 {
        size(cache).unwrap().own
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
        let size = own(&cache);
        assert!((2000..3000).contains(&size), "{size}");
        assert_eq!(own(&dir.path().join("none")), 0);
        assert!(!dir.path().join("none").exists(), "to look creates nothing");
    }

    #[test]
    fn clearing_it_only_deletes_what_was_stored() {
        let (dir, cache) = cache();
        let taken = own(&cache);
        // Somebody was killed while clearing it.
        fs::rename(cache.join("edits"), cache.join("cleared-1-edits")).unwrap();
        assert_eq!(own(&cache), taken, "it is still there");
        assert_eq!(clear(&cache).unwrap(), taken);
        assert_eq!(names(&cache), ["copies", "parts", "peaks", "permits", "secret"]);
        assert!(cache.join("copies/one").exists() && names(&cache.join("parts")).is_empty());
        assert_eq!((own(&cache), clear(&cache).unwrap()), (0, 0));
        assert_eq!(clear(&dir.path().join("none")).unwrap(), 0);
        Store::open(&cache.join("store")).unwrap();
    }

    /// A check can be comparing what is in one of them, and whoever makes room does not know.
    #[test]
    fn what_somebody_may_be_using_does_not_go_with_the_stores() {
        let (_dir, cache) = cache();
        let store = cache.join("cleared-42-store");
        let in_use = FOR_A_MOMENT.map(|it| cache.join(format!("{CLEARED}{it}-42")));
        let ways: [fn(&Path) -> io::Result<()>; 2] = [|it| make_in(it, u64::MAX), |it| clear(it).map(drop)];
        for delete in ways {
            in_use.iter().chain([&store]).for_each(|it| fs::create_dir_all(it).unwrap());
            delete(&cache).unwrap();
            assert!(in_use.iter().all(|it| it.exists()) && !store.exists());
        }
    }

    /// Somebody can choose a folder of theirs for it, where something was called like this before.
    #[test]
    fn what_others_have_with_the_same_names_stays() {
        let dir = tempfile::tempdir().unwrap();
        let theirs = ["store/shop.ts", "parts/engine/drawing", "cleared-2024/invoice", "tests/login.ts", "journal/may"]
            .map(|it| dir.path().join(it));
        Store::open(&dir.path().join("edits")).unwrap();
        for file in &theirs {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "theirs").unwrap();
        }
        let last_year = SystemTime::now() - Duration::from_secs(365 * 24 * 3600);
        File::open(theirs[1].parent().unwrap()).unwrap().set_modified(last_year).unwrap();
        clean_parts(dir.path(), 0).unwrap();
        clear(dir.path()).unwrap();
        assert!(theirs.iter().all(|it| it.exists()));
        assert_eq!(names(dir.path()), ["cleared-2024", "journal", "parts", "store", "tests"], "ours has gone");
    }

    #[test]
    fn those_of_the_worktrees_under_review_count_too() {
        let ((dir, cache), (_theirs, theirs)) = (cache(), self::cache());
        let one = own(&cache);
        let review = cache.join(review::FOLDER).join("0123");
        fs::create_dir_all(review.parent().unwrap()).unwrap();
        fs::write(review.with_file_name(".DS_Store"), "of Finder").unwrap();
        fs::rename(theirs, &review).unwrap();
        assert_eq!((own(&cache), own(&review)), (2 * one, one));
        assert_eq!(clear(&review).unwrap(), one);
        assert_eq!(own(&cache), one, "it has only cleared its own");
        fs::write(dir.path().join("rlib"), "another").unwrap();
        Store::open(&review.join("store")).unwrap().put(&dir.path().join("rlib")).unwrap();
        clear(&cache).unwrap();
        assert_eq!((own(&cache), own(&review)), (0, 0));
        assert!(review.join("copies/one").exists(), "that is no result");
    }

    #[test]
    fn all_of_them_together_fit_in_the_limit_and_the_one_of_everybody_goes_last() {
        let (dir, cache) = cache();
        let everybody = own(&cache);
        let reviews = ["0123", "4567"].map(|it| cache.join(review::FOLDER).join(it));
        for review in &reviews {
            fill(&review.join("store"), dir.path());
        }
        age(&cache);
        make(&cache, 20_000).unwrap();
        let theirs = reviews.map(|it| own(&it));
        assert!(theirs.iter().all(|it| (1000..=5000).contains(it)), "{theirs:?}");
        assert_eq!(own(&cache), everybody + theirs.iter().sum::<u64>());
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
        let sizes = || STORES.map(|it| size_of(&[cache.join(it)]).own / 1000);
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
        let taken = own(&cache);
        let allow = |mode| fs::set_permissions(&folder, Permissions::from_mode(mode)).unwrap();
        allow(0);
        let (still_taken, made) = (size(&cache), make(&cache, 0));
        allow(0o700);
        assert_eq!(still_taken.unwrap().own, taken);
        assert!(made.is_err() && folder.exists(), "{made:?}");
        assert_eq!(STORES.map(|it| size_of(&[cache.join(it)]).own), [0, 0]);
    }

    #[test]
    fn one_at_a_time_makes_room() {
        let (_dir, cache) = cache();
        let taken = own(&cache);
        age(&cache);
        let somebody = File::open(&cache).unwrap();
        somebody.lock().unwrap();
        make(&cache, 0).unwrap();
        assert_eq!(own(&cache), taken, "somebody else is at it");
        // To close it would not be enough: what another test starts at this moment has it open too.
        somebody.unlock().unwrap();
        make(&cache, 0).unwrap();
        assert!(own(&cache) < taken);
    }

    /// All of it together, and not each of its stores.
    #[test]
    fn it_takes_no_more_than_what_it_leaves_free() {
        let most = |taken, free| most(30, free, || Ok(taken)).unwrap();
        let cases = [(5, 90), (90, 30), (0, 29), (20, 10), (3, 1)];
        assert_eq!(cases.map(|(taken, free)| most(taken, free)), [30, 30, 14, 15, 2]);
        assert_eq!(super::most(30, 30, || unreachable!("it takes a while to look")).unwrap(), 30);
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
    fn it_is_looked_at_once_an_hour_also_if_there_is_room() {
        let (_dir, cache) = cache();
        assert!(!needs_room(&cache, u64::MAX), "nobody has stored much yet");
        make(&cache, u64::MAX).unwrap();
        for (ago, is_wanted) in [(A_WHILE, false), (AN_HOUR, true)] {
            looked(&cache, ago);
            assert_eq!(needs_room(&cache, u64::MAX), is_wanted, "{ago:?}");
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
