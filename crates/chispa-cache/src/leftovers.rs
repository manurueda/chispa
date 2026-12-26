//! What nobody needs any more, and who takes it away.
//!
//! Whoever confirms answers does it once an hour, when there is nothing else to do. But many people only have us in the
//! place of rustc. So once an hour a compile looks at the date of one file ([`targets`](crate::targets)), and if nobody
//! has done it for so long, it starts [`TIDY`]. No build waits for that.
//!
//! What a cache keeps on purpose has a limit instead (`room`). What is here is what somebody was writing or deleting
//! when they were killed, and what only versions of us that are gone have used.

use std::fs::{self, DirBuilder, File, Metadata};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chispa_permits::Priority;
use chispa_process::files::if_there;

use crate::linking::{LINKERS, NAME};
use crate::room::{is_cleared, remove};
use crate::{behind, place};

/// The command of `chispa` that takes away all that nobody needs any more. Only we start it.
pub const TIDY: &str = "_tidy";

/// The file next to the verdicts whose date says when somebody did that.
const TIDIED: &str = "cleaned";

pub(crate) const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = HOUR.saturating_mul(24);

/// How long a library of ours stays that nobody uses. If somebody needs it after that, they write it again.
const UNUSED: Duration = DAY.saturating_mul(30);

/// Has somebody take away what nobody needs any more, if it is time. `state` is where the verdicts are.
pub(crate) fn send_for(state: &Path, priority: Priority) -> io::Result<()> {
    if is_needed(state, priority)? { behind::start([TIDY]) } else { Ok(()) }
}

/// Whether somebody has to do it now. The first time there is nothing to take away yet.
fn is_needed(state: &Path, priority: Priority) -> io::Result<bool> {
    place::check(state).map_err(io::Error::other)?;
    let is_first = !state.join(TIDIED).exists();
    // For the others it was there when they started. If it is not any more, somebody has taken away all that is ours,
    // and nothing of that may come back.
    if is_first && priority == Priority::Answer {
        DirBuilder::new().recursive(true).mode(0o700).create(state)?;
    }
    Ok(is_time_to_tidy(state)? && !is_first)
}

/// Whether nobody has done it for an hour. If so, somebody has to do it now.
pub fn is_time_to_tidy(state: &Path) -> io::Result<bool> {
    is_time(&state.join(TIDIED), HOUR)
}

/// Whether the date of a file is less than so long ago. If the clock was ahead then, it is not: nobody wants to wait
/// for that day.
pub(crate) fn is_recent(file: &Path, every: Duration) -> bool {
    let is_recent = |it: SystemTime| it.elapsed().is_ok_and(|ago| ago < every);
    fs::metadata(file).and_then(|it| it.modified()).is_ok_and(is_recent)
}

/// Whether nobody has done something for so long, going by the date of a file. If so, it counts as done from now on, so
/// that nobody else begins too.
pub fn is_time(mark: &Path, every: Duration) -> io::Result<bool> {
    if is_recent(mark, every) {
        return Ok(false);
    }
    let done = File::options().append(true).create(true).mode(0o600).open(mark)?;
    done.set_modified(SystemTime::now()).map(|()| true)
}

/// Takes away what nobody needs any more in the directory of a cache.
pub fn sweep(cache: &Path) -> io::Result<()> {
    let is_library = |name: &str| ["witness-", "watcher-"].iter().any(|it| name.starts_with(it));
    // Somebody may be deleting one of the first now, or comparing what is in it.
    let cleared = old(cache, HOUR, |name, about| about.is_dir() && is_cleared(name));
    let libraries = old(cache, UNUSED, |name, about| about.is_file() && is_library(name) && name.ends_with(".dylib"));
    // Somebody may have chosen a folder with files of their own, and a photo can have a number at its end too.
    let is_secret = |name: &str| name.strip_prefix("secret.").is_some_and(|it| is_digest(it, 64));
    let is_ours = |name: &str| is_secret(name) || is_library(name) && is_unfinished(name);
    let unfinished = old(cache, DAY, |name, about| about.is_file() && is_ours(name));
    // Each of these is only a link to a program of ours, and nobody starts one that is gone. What is called in another
    // way is of somebody who had a folder with that name before us.
    let is_unused = |it: &PathBuf| !it.join(NAME).exists();
    let linkers = old(&cache.join(LINKERS), HOUR, |name, about| about.is_dir() && is_digest(name, 16));
    let done = [
        cleared.and_then(|it| each(it, remove)),
        libraries.and_then(|it| each(it, |it| fs::remove_file(it))),
        linkers.and_then(|it| each(it.filter(is_unused), remove)),
        unfinished.and_then(|it| each(it, |it| fs::remove_file(it))),
    ];
    // What cannot be done in one place does not matter to the others.
    done.into_iter().collect()
}

/// Takes away the files that somebody was writing in a folder when they were killed. Nobody else keeps anything there.
pub fn sweep_unfinished(folder: &Path) -> io::Result<()> {
    each(old(folder, DAY, |name, about| about.is_file() && is_unfinished(name))?, |it| fs::remove_file(it))
}

/// Whether a file of ours with this name is not whole yet. Until then something comes after its name that only whoever
/// writes it has: their number, as in `tools.4711-0`, `key.4711.0` or `witness-….4711-0`, or a digest, as in
/// `secret.0af3…`.
fn is_unfinished(name: &str) -> bool {
    let is_number = |it: &str| !it.is_empty() && it.bytes().all(|it| it.is_ascii_digit() || it == b'-');
    name.rsplit_once('.').is_some_and(|(_, last)| is_number(last) || is_digest(last, 64))
}

/// Whether this can be so many letters of a digest.
fn is_digest(text: &str, letters: usize) -> bool {
    text.len() == letters && text.bytes().all(|it| it.is_ascii_hexdigit())
}

/// What there is in a folder that `is_one`, if nobody has changed it for so long. A link is only a link here, wherever
/// it leads. It looks at each one when somebody asks for it: the ones before may take long to go, and a program does
/// not start if a library that it needs goes in the meantime.
fn old<F>(folder: &Path, age: Duration, is_one: F) -> io::Result<impl Iterator<Item = PathBuf> + use<F>>
where
    F: Fn(&str, &Metadata) -> bool,
{
    let is_old = move |it: &Metadata| it.modified().is_ok_and(|it| it.elapsed().is_ok_and(|ago| ago >= age));
    let goes = move |it: &fs::DirEntry| {
        it.metadata().is_ok_and(|about| is_old(&about) && is_one(&it.file_name().to_string_lossy(), &about))
    };
    let entries: Vec<_> = if_there(fs::read_dir(folder))?.into_iter().flatten().flatten().collect();
    Ok(entries.into_iter().filter(goes).map(|it| it.path()))
}

/// Removes all of them. If one of them cannot go, the others do, and if somebody was quicker, that is fine.
fn each(paths: impl IntoIterator<Item = PathBuf>, remove: impl Fn(&Path) -> io::Result<()>) -> io::Result<()> {
    let removed: Vec<_> = paths.into_iter().map(|it| if_there(remove(&it)).map(drop)).collect();
    removed.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    /// Makes something look as if nobody had changed it for so long.
    fn age(path: &Path, age: Duration) {
        File::open(path).unwrap().set_modified(SystemTime::now() - age).unwrap();
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap().map(|it| it.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = entries.collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn it_is_time_once_in_a_while_also_if_the_clock_was_ahead() {
        let dir = tempfile::tempdir().unwrap();
        let mark = dir.path().join("mark");
        assert!(is_time(&mark, HOUR).unwrap(), "nobody has ever done it");
        assert!(!is_time(&mark, HOUR).unwrap());
        assert_eq!(fs::metadata(&mark).unwrap().permissions().mode() & 0o777, 0o600);
        age(&mark, HOUR / 2);
        assert!(!is_time(&mark, HOUR).unwrap());
        age(&mark, HOUR);
        assert!(is_time(&mark, HOUR).unwrap());
        File::open(&mark).unwrap().set_modified(SystemTime::now() + 1000 * DAY).unwrap();
        assert!(is_time(&mark, HOUR).unwrap());
        assert!(!is_time(&mark, HOUR).unwrap(), "and then the date is right again");
        assert!(is_time(&dir.path().join("gone/mark"), HOUR).is_err(), "it makes no folder");
    }

    #[test]
    fn a_compile_sends_for_somebody_once_an_hour_and_never_the_first_time() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("inner/state");
        let is_needed = || is_needed(&state, Priority::Answer).unwrap();
        assert!(!is_needed(), "there is nothing to take away yet");
        assert_eq!(fs::metadata(&state).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(!is_needed());
        age(&state.join(TIDIED), HOUR);
        assert!(is_needed());
        assert!(!is_needed(), "somebody is at it");
    }

    #[test]
    fn whoever_works_behind_does_not_bring_our_directory_back() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        for priority in [Priority::Awaited, Priority::Background] {
            assert!(is_needed(&state, priority).is_err());
        }
        assert!(!state.exists());
        fs::create_dir(&state).unwrap();
        assert!(!is_needed(&state, Priority::Background).unwrap());
        assert!(state.join(TIDIED).exists(), "it was there");
    }

    #[test]
    fn nothing_is_written_where_others_can_write() {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o770)).unwrap();
        assert!(is_needed(dir.path(), Priority::Answer).is_err());
        assert_eq!(names(dir.path()), [""; 0]);
    }

    const DIGEST: &str = "secret.0af30af30af30af30af30af30af30af30af30af30af30af30af30af30af30af3";

    /// The cache of somebody who has had us for long, and the names in it that have to go.
    fn cache_of_long_ago() -> (tempfile::TempDir, PathBuf, Vec<&'static str>) {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let stay = ["cleared-check-42", "store", "linkers", "parts", "copies"];
        for folder in ["cleared-1-store/blobs", "cleared-check-41"].iter().chain(&stay) {
            fs::create_dir_all(cache.join(folder)).unwrap();
        }
        // This one only looks like some of them.
        fs::create_dir(cache.join("cleared-2024")).unwrap();
        age(&cache.join("cleared-2024"), 100 * DAY);
        let files = [
            ("secret", 100 * DAY),
            ("journal", 100 * DAY),
            ("journal.old", 100 * DAY),
            ("peaks", 100 * DAY),
            ("witness-0123456789abcdef.dylib", UNUSED),
            ("watcher-0123456789abcdef.dylib", UNUSED),
            ("witness-fedcba9876543210.dylib", UNUSED - DAY),
            ("watcher-fedcba9876543210.dylib", Duration::ZERO),
            ("watcher-0123456789abcdef.4711-0", DAY),
            ("witness-0123456789abcdef.4711-0", DAY),
            ("witness-fedcba9876543210.4711-0", DAY / 2),
            (DIGEST, DAY),
            // These only look like some of them.
            ("libadded.a", 100 * DAY),
            ("secret.0af3", 100 * DAY),
            ("secret.2024", 100 * DAY),
            ("4711", 100 * DAY),
            ("photos.2024", 100 * DAY),
        ];
        for (name, of) in files {
            fs::write(cache.join(name), "").unwrap();
            age(&cache.join(name), of);
        }
        ["cleared-1-store", "cleared-check-41"].iter().for_each(|it| age(&cache.join(it), HOUR));
        let goes = vec![
            "cleared-1-store",
            "cleared-check-41",
            DIGEST,
            "watcher-0123456789abcdef.4711-0",
            "watcher-0123456789abcdef.dylib",
            "witness-0123456789abcdef.4711-0",
            "witness-0123456789abcdef.dylib",
        ];
        (dir, cache, goes)
    }

    #[test]
    fn what_nobody_needs_goes_and_what_only_looks_like_it_stays() {
        let (dir, cache, goes) = cache_of_long_ago();
        let theirs = dir.path().join("theirs");
        fs::create_dir(&theirs).unwrap();
        fs::write(theirs.join("photo"), "").unwrap();
        age(&theirs, 100 * DAY);
        symlink(&theirs, cache.join("cleared-2-store")).unwrap();
        let stays: Vec<_> = names(&cache).into_iter().filter(|it| !goes.contains(&&**it)).collect();
        sweep(&cache).unwrap();
        assert_eq!(names(&cache), stays);
        assert!(["cleared-2-store", "cleared-check-42", "secret"].iter().all(|it| stays.iter().any(|name| name == it)));
        assert_eq!(names(&theirs), ["photo"]);
        sweep(&dir.path().join("none")).unwrap();
        assert!(!dir.path().join("none").exists());
    }

    #[test]
    fn what_somebody_uses_while_others_go_stays() {
        let dir = tempfile::tempdir().unwrap();
        let both = ["one", "two"].map(|it| dir.path().join(it));
        for library in &both {
            fs::write(library, "").unwrap();
            age(library, UNUSED);
        }
        let old = old(dir.path(), UNUSED, |_, _| true).unwrap();
        let use_other = |it: &Path| both.iter().filter(|other| *other != it).for_each(|it| age(it, Duration::ZERO));
        each(old, |it| fs::remove_file(it).inspect(|()| use_other(it))).unwrap();
        assert_eq!(names(dir.path()).len(), 1);
    }

    #[test]
    fn a_linker_goes_with_its_program() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let program = |name: &str| dir.path().join(name);
        fs::write(program("here"), "").unwrap();
        let [used, unused, new] = ["0", "1", "2"].map(|it| it.repeat(16));
        // The last one is of somebody else.
        for (folder, name) in [(&*used, "here"), (&*unused, "gone"), (&*new, "gone"), ("mold", "gone")] {
            let folder = cache.join(LINKERS).join(folder);
            fs::create_dir_all(&folder).unwrap();
            symlink(program(name), folder.join(NAME)).unwrap();
            age(&folder, if folder.ends_with(&new) { Duration::ZERO } else { HOUR });
        }
        sweep(&cache).unwrap();
        assert_eq!(names(&cache.join(LINKERS)), [&*used, &*new, "mold"]);
        assert!(program("here").exists());
    }

    #[test]
    fn what_cannot_go_does_not_keep_the_rest() {
        // Of what goes, one is the first and the other is not.
        for place in ["cleared-1-store", "linkers/0123456789abcdef"] {
            let (_dir, cache, goes) = cache_of_long_ago();
            let inner = cache.join(place).join("blobs");
            fs::create_dir_all(&inner).unwrap();
            fs::write(inner.join("one"), "").unwrap();
            age(&cache.join(place), HOUR);
            let allow = |mode| fs::set_permissions(&inner, fs::Permissions::from_mode(mode)).unwrap();
            allow(0o500);
            let swept = sweep(&cache);
            // Whoever is the system may do everything.
            if crate::sys::user() != 0 {
                assert!(swept.is_err(), "nobody hears that {place} is still there");
                allow(0o700);
            }
            assert!(!goes.iter().any(|it| *it != place && cache.join(it).exists()));
        }
    }

    #[test]
    fn several_can_do_it_at_once() {
        for _ in 0..20 {
            let (_dir, cache, goes) = cache_of_long_ago();
            std::thread::scope(|scope| (0..4).for_each(|_| _ = scope.spawn(|| sweep(&cache).unwrap())));
            assert!(!goes.iter().any(|it| cache.join(it).exists()));
        }
    }
}
