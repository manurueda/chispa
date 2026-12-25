//! Where the tests of one directory put what they need for a moment.
//!
//! Many tests use the same names there every time. The ones of two worktrees at once, or those of a worktree and of the
//! copy that is being confirmed, would take their files from each other. So each directory has a place of its own.

use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{env, fs, io, process};

use rustix::process::getuid;

use crate::cleaning::DAY;

/// How the name of one begins. Eight digits of a digest follow.
const OURS: &str = "chispa-";

/// How long one stays where nobody runs tests any more. macOS waits as long before it takes something out of `/tmp`, so
/// a test loses nothing with us that it would not lose without us. Linux may wait for the next start.
const UNUSED: Duration = DAY.saturating_mul(3);

/// The one of the tests that run in `root`. Nothing if there cannot be one: then they use the place that everybody
/// uses, as with Cargo.
pub fn directory(root: &Path) -> Option<PathBuf> {
    let place = place(root, &env::temp_dir()).ok()?;
    // Those of macOS end with a slash too, and some scripts count on it.
    Some(place.join(""))
}

/// The place for `root`, which is made if it is not there.
fn place(root: &Path, everybody: &Path) -> io::Result<PathBuf> {
    let name = blake3::hash(root.as_os_str().as_encoded_bytes()).to_hex();
    let place = around(everybody).join(format!("{OURS}{}", &name[..8]));
    match fs::DirBuilder::new().mode(0o700).create(&place) {
        // On macOS files belong to the group of their directory, and that of `/tmp` is not one of ours.
        Ok(()) => chown(&place, None, Some(fs::metadata(everybody)?.gid()))?,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    // Everybody can write in `/tmp`, so somebody else may have made it first.
    if !is_only_ours(&fs::symlink_metadata(&place)?) {
        return Err(io::Error::other("it is not only ours"));
    }
    // The system takes away from `/tmp` what nobody has changed for some days, also while tests run. On macOS that is
    // at midnight, and after three days.
    _ = fs::File::open(&place).and_then(|it| it.set_modified(SystemTime::now()));
    Ok(place)
}

fn is_only_ours(it: &fs::Metadata) -> bool {
    it.is_dir() && it.uid() == getuid().as_raw() && it.mode() & 0o077 == 0
}

/// Takes away those where nobody has run tests for long. Their worktrees may be gone, and tests leave things there. If
/// one cannot go, that is a matter of whoever wrote the test, and nothing else has to stay for it.
pub fn clean_up() {
    sweep(around(&env::temp_dir()));
}

fn sweep(folder: &Path) {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let named = entries.filter(|it| it.file_name().to_str().is_some_and(is_name)).map(|it| it.path());
    named.filter(|it| is_unused(it)).for_each(|it| take_away(&it));
}

/// Whether we give such names: one of a place, or that of [one that is going](take_away).
fn is_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(OURS) else { return false };
    let (digest, number) = rest.split_once('.').unwrap_or((rest, "0"));
    let is_digest = digest.len() == 8 && digest.bytes().all(|it| matches!(it, b'0'..=b'9' | b'a'..=b'f'));
    is_digest && number.parse::<u32>().is_ok()
}

/// Whether one is ours, and nobody has started tests there for so long.
fn is_unused(place: &Path) -> bool {
    let is_old = |it: SystemTime| it.elapsed().is_ok_and(|it| it >= UNUSED);
    fs::symlink_metadata(place).is_ok_and(|it| is_only_ours(&it) && it.modified().is_ok_and(is_old))
}

/// Takes one away. Whoever starts tests there [says so in its date](place) first. So it gets another name, and if
/// somebody has said so by then, it goes back before they have started anything. If we are killed, the next one finds
/// it.
fn take_away(place: &Path) {
    let aside = place.with_extension(process::id().to_string());
    if fs::rename(place, &aside).is_err() {
        return;
    }
    // If somebody has made another one meanwhile, they use that one.
    if is_unused(&aside) || fs::rename(&aside, place).is_err() {
        _ = chispa_cache::remove(&aside);
    }
}

/// Where to make it: in the place that everybody uses. But that of macOS has 49 bytes already, and the path of a socket
/// cannot have more than 104. What fits there has to fit in ours, so it is somewhere shorter.
fn around(everybody: &Path) -> &Path {
    let is_of_macos = everybody.starts_with("/var/folders") && everybody.ends_with("T");
    if is_of_macos { Path::new("/tmp") } else { everybody }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs::Permissions;
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    #[test]
    fn each_directory_has_its_own_every_time() {
        let everybody = tempfile::tempdir().unwrap();
        let [one, two] = ["/w/one", "/w/two"].map(|it| place(Path::new(it), everybody.path()).unwrap());
        assert_ne!(one, two);
        fs::write(one.join("mine"), "").unwrap();
        assert_eq!(place(Path::new("/w/one"), everybody.path()).unwrap(), one);
        assert!(one.join("mine").exists(), "what is there stays");
        assert_eq!(fs::metadata(&one).unwrap().gid(), fs::metadata(everybody.path()).unwrap().gid());
    }

    /// Nobody cleans up while the tests run.
    #[test]
    fn whoever_starts_tests_there_uses_it_now() {
        let everybody = tempfile::tempdir().unwrap();
        let ours = place(Path::new("/w/one"), everybody.path()).unwrap();
        let four_days = Duration::from_secs(4 * 24 * 60 * 60);
        fs::File::open(&ours).unwrap().set_modified(SystemTime::now() - four_days).unwrap();
        place(Path::new("/w/one"), everybody.path()).unwrap();
        let age = fs::metadata(&ours).unwrap().modified().unwrap().elapsed().unwrap();
        assert!(age < four_days / 2, "{age:?}");
    }

    #[test]
    fn it_goes_when_nobody_has_run_tests_there_for_long_and_nothing_else_does() {
        let everybody = tempfile::tempdir().unwrap();
        let path = |it: &str| everybody.path().join(it);
        let [old, new, open] =
            ["/w/old", "/w/new", "/w/open"].map(|it| place(Path::new(it), everybody.path()).unwrap());
        // rustdoc leaves this if somebody kills it. The second name is of one that somebody was taking away.
        fs::create_dir_all(old.join("rustdoctestB7kq2x/deep")).unwrap();
        fs::write(old.join("rustdoctestB7kq2x/deep/main.rs"), "").unwrap();
        fs::set_permissions(&open, Permissions::from_mode(0o755)).unwrap();
        let theirs = ["chispa-projects", "chispa-0123abc", "chispa-0123abcd.old", "chispa-0123ABCD", "0123abcd"];
        for name in theirs.iter().chain(&["chispa-0123abcd.4711", "elsewhere"]) {
            fs::DirBuilder::new().mode(0o700).create(path(name)).unwrap();
        }
        fs::write(path("elsewhere/photo"), "").unwrap();
        symlink(path("elsewhere"), path("chispa-01234567")).unwrap();
        fs::write(path("chispa-89abcdef"), "").unwrap();
        for it in fs::read_dir(everybody.path()).unwrap().map(|it| it.unwrap().path()).filter(|it| *it != new) {
            fs::File::open(it).unwrap().set_modified(SystemTime::now() - UNUSED).unwrap();
        }
        fs::File::open(&new).unwrap().set_modified(SystemTime::now() - UNUSED / 2).unwrap();

        let gone = [old, path("chispa-0123abcd.4711")];
        let names = || fs::read_dir(everybody.path()).unwrap().map(|it| it.unwrap().path()).collect::<BTreeSet<_>>();
        let stays: BTreeSet<_> = names().into_iter().filter(|it| !gone.contains(it)).collect();
        sweep(everybody.path());
        assert_eq!(names(), stays);
        assert!(path("elsewhere/photo").exists());
        sweep(&path("nowhere"));
    }

    /// They have said so between our look and the moment when it gets another name.
    #[test]
    fn whoever_starts_tests_at_that_moment_keeps_it() {
        let everybody = tempfile::tempdir().unwrap();
        let ours = place(Path::new("/w/one"), everybody.path()).unwrap();
        fs::write(ours.join("mine"), "").unwrap();
        take_away(&ours);
        assert!(ours.join("mine").exists());
        assert_eq!(fs::read_dir(everybody.path()).unwrap().count(), 1);
    }

    #[test]
    fn it_is_never_longer_than_that_of_macos() {
        assert_eq!(around(Path::new("/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/T/")), Path::new("/tmp"));
        // Somebody chose this one, perhaps because there is no other where they can write.
        for theirs in ["/tmp/somebody", "/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/T/theirs"] {
            assert_eq!(around(Path::new(theirs)), Path::new(theirs));
        }
    }

    #[test]
    fn a_place_that_others_can_change_is_not_ours() {
        let everybody = tempfile::tempdir().unwrap();
        let root = Path::new("/w/one");
        let ours = place(root, everybody.path()).unwrap();
        fs::set_permissions(&ours, Permissions::from_mode(0o770)).unwrap();
        assert!(place(root, everybody.path()).is_err());

        fs::remove_dir(&ours).unwrap();
        fs::write(&ours, "").unwrap();
        fs::set_permissions(&ours, Permissions::from_mode(0o600)).unwrap();
        assert!(place(root, everybody.path()).is_err(), "it is no directory");
        fs::remove_file(&ours).unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        symlink(elsewhere.path(), &ours).unwrap();
        assert!(place(root, everybody.path()).is_err(), "it can point to anywhere");
        assert!(place(root, Path::new("/nowhere")).is_err());
    }
}
