//! Directories for what we have about a worktree: one for each, and they go away with it.

use std::ffi::OsStr;
use std::fs::{self, DirBuilder, File, Permissions};
use std::io::{self, ErrorKind, Read, Seek, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chispa_process::files::{disk, if_there, is_at, is_free};

use crate::Error;

/// How long a lock has to be taken before we believe it. If somebody was killed while they were starting a program,
/// that program keeps their files open until it really starts, and with them their locks.
const PATIENCE: Duration = Duration::from_secs(2);

/// How the name of a directory starts from when somebody discards it until it is gone.
const DISCARDED: &str = "discarded-";

/// Locks a file, for one alone or for several at the same time.
type How = fn(&File) -> Result<(), fs::TryLockError>;

/// A directory of ours for a worktree. While this lives, nobody takes it away.
#[derive(Debug)]
pub struct Claim {
    pub(crate) dir: PathBuf,
    /// The file that says which worktree it is. It is locked, and the lock goes away with us, however we end.
    marker: File,
}

/// A directory of ours for a worktree, which somebody may have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// Where it is.
    pub dir: PathBuf,
    /// The top directory of the worktree.
    pub root: PathBuf,
    /// When somebody took it for the last time.
    pub used: SystemTime,
}

impl Drop for Claim {
    fn drop(&mut self) {
        // To close it would not be enough: a program that another thread is starting has it open for a moment too.
        _ = self.marker.unlock();
    }
}

impl Claim {
    /// Takes the directory for a worktree, and creates it if there is none. Nobody else can have it meanwhile.
    pub(crate) fn take(home: &Path, root: &Path) -> Result<Self, Error> {
        Self::take_by(File::try_lock, home, root).map(Self::used)
    }

    /// Takes the directory for a worktree together with everybody who shares it, and creates it if there is none.
    pub(crate) fn share(home: &Path, root: &Path) -> Result<Self, Error> {
        Self::take_by(File::try_lock_shared, home, root).map(Self::used)
    }

    /// Takes a directory that is there already, unless somebody has it.
    pub fn of_nobody(dir: &Path) -> Result<Option<Self>, Error> {
        let marker = dir.join("worktree");
        let file = if_there(File::options().read(true).write(true).open(&marker)).map_err(Error::io(&marker))?;
        let Some(file) = file else { return Ok(None) };
        let is_ours = is_free(&file).map_err(Error::io(&marker))? && is_at(&file, &marker);
        Ok(is_ours.then(|| Self { dir: dir.into(), marker: file }))
    }

    /// The directories in `home`, whoever has them.
    pub fn all(home: &Path) -> Result<Vec<Kept>, Error> {
        let about = |dir: PathBuf| {
            let marker = dir.join("worktree");
            // Somebody may be removing it.
            let text = fs::read(&marker).ok()?;
            let used = fs::metadata(&marker).and_then(|it| it.modified()).ok()?;
            let root = named(&dir, &text)?.0.into();
            Some(Kept { dir, root, used })
        };
        Ok(directories(home)?.into_iter().filter_map(about).collect())
    }

    /// Where it is.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Removes it, with all that is in it. That can take long, but whoever needs one for the same worktree gets a new
    /// one at once. If somebody stops us in the middle, [`Shadow::clean_up`](crate::Shadow::clean_up) finishes it.
    pub fn discard(self) -> Result<(), Error> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let old = self.dir.with_file_name(format!("{DISCARDED}{now}"));
        fs::rename(&self.dir, &old).map_err(Error::io(&self.dir))?;
        drop(self);
        remove(&old).map_err(Error::io(&old))
    }

    fn take_by(how: How, home: &Path, root: &Path) -> Result<Self, Error> {
        let private = |dir: &Path| DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(Error::io(dir));
        // Before creating anything, because an ignored directory of the worktree would be copied into itself.
        let existing = home.ancestors().find_map(|it| fs::canonicalize(it).ok()).unwrap_or_default();
        if existing.starts_with(root) {
            let error = io::Error::new(ErrorKind::InvalidInput, "it cannot be inside the worktree");
            return Err(Error::io(home)(error));
        }
        private(home)?;
        let dir = fs::canonicalize(home).map_err(Error::io(home))?.join(name(root));
        let marker = loop {
            private(&dir)?;
            if let Some(marker) = lock(how, &dir.join("worktree"), true)? {
                break marker;
            }
        };
        note(&marker, root).map_err(Error::io(&dir))?;
        Ok(Self { dir, marker })
    }

    /// Leaves a trace of when somebody took it. If that is not possible, it looks as if nobody had for longer.
    fn used(self) -> Self {
        _ = self.marker.set_modified(SystemTime::now());
        self
    }
}

/// The directory for a worktree, which is created if there is none. Nobody holds it afterwards, and those who only want
/// to know it do not wait for each other. They all write the same in the marker.
pub(crate) fn place(home: &Path, root: &Path) -> Result<PathBuf, Error> {
    Ok(Claim::take_by(File::try_lock_shared, home, root)?.dir.clone())
}

/// What there is in `home`, ours or not.
fn directories(home: &Path) -> Result<Vec<PathBuf>, Error> {
    let dirs = if_there(fs::read_dir(home)).map_err(Error::io(home))?.into_iter().flatten();
    dirs.map(|it| Ok(it?.path())).collect::<io::Result<_>>().map_err(Error::io(home))
}

/// Removes the directories of worktrees that no longer exist, and says which worktrees they were. If one cannot be
/// removed, the others go away before it says why. It also finishes what somebody was discarding.
pub(crate) fn clean_up(home: &Path) -> Result<Vec<PathBuf>, Error> {
    let (mut removed, mut failed) = (Vec::new(), None);
    for dir in directories(home)? {
        let is_discarded = dir.file_name().is_some_and(|it| it.as_bytes().starts_with(DISCARDED.as_bytes()));
        match if is_discarded { remove(&dir).map(|()| None) } else { remove_if_gone(&dir) } {
            Ok(root) => removed.extend(root),
            Err(error) => failed = failed.or(Some(Error::io(&dir)(error))),
        }
    }
    removed.sort();
    failed.map_or(Ok(removed), Err)
}

/// Removes a directory if its worktree is gone, and says which one it was. Whatever else there is, is not ours.
fn remove_if_gone(dir: &Path) -> io::Result<Option<PathBuf>> {
    let marker = dir.join("worktree");
    let Ok(text) = fs::read(&marker) else { return Ok(None) };
    let Some(root) = root_if_gone(dir, &text) else { return Ok(None) };
    let Ok(Some(_lock)) = lock(File::try_lock, &marker, false) else { return Ok(None) };
    // It may have come back while we waited. From now on, whoever needs this directory waits for us.
    if root_if_gone(dir, &text).is_none() {
        return Ok(None);
    }
    // The marker goes last. Without it, nobody would know that the rest is ours.
    let result = empty(dir, &marker).and_then(|()| remove(&marker)).and_then(|()| fs::remove_dir(dir));
    let Err(error) = result else { return Ok(Some(root.into())) };
    let again = File::options().write(true).create_new(true).mode(0o600).open(&marker);
    _ = again.and_then(|mut it| it.write_all(&text));
    // Somebody is still writing there, and the next time that will be over.
    if error.kind() == ErrorKind::DirectoryNotEmpty { Ok(None) } else { Err(error) }
}

/// The worktree that a marker names, if it is gone and the marker is in its place. If its disk is not connected, nobody
/// knows.
fn root_if_gone<'a>(dir: &Path, marker: &'a [u8]) -> Option<&'a Path> {
    let (root, disk_then) = named(dir, marker)?;
    let is_gone = matches!(fs::symlink_metadata(root.join(".git")), Err(error) if error.kind() == ErrorKind::NotFound);
    let is_connected = || disk_then.is_dir() && disk(disk_then) == disk_then;
    (is_gone && is_connected()).then_some(root)
}

/// The worktree that a marker names, and the disk where that is, if the marker is in its place.
fn named<'a>(dir: &Path, marker: &'a [u8]) -> Option<(&'a Path, &'a Path)> {
    let end = marker.iter().position(|it| *it == 0)?;
    let [root, disk] = [&marker[..end], &marker[end + 1..]].map(|it| Path::new(OsStr::from_bytes(it)));
    (dir.file_name() == Some(OsStr::new(&name(root)))).then_some((root, disk))
}

/// Removes all that there is in a directory but one file. What cannot be removed does not stop the rest.
fn empty(dir: &Path, except: &Path) -> io::Result<()> {
    let mut result = Ok(());
    for child in fs::read_dir(dir)? {
        let child = child?.path();
        if child != except {
            result = remove(&child).and(result);
        }
    }
    result
}

/// The name of the directory for a worktree.
fn name(root: &Path) -> String {
    blake3::hash(root.as_os_str().as_bytes()).to_hex()[..32].into()
}

/// Locks a file, which may have to be created. Nothing, if somebody removed it at the same moment.
fn lock(how: How, path: &Path, create: bool) -> Result<Option<File>, Error> {
    let file = File::options().read(true).write(true).create(create).truncate(false).mode(0o600).open(path);
    let Some(file) = if_there(file).map_err(Error::io(path))? else { return Ok(None) };
    let start = Instant::now();
    while let Err(error) = how(&file) {
        match error {
            fs::TryLockError::WouldBlock if start.elapsed() < PATIENCE => thread::sleep(PATIENCE / 200),
            fs::TryLockError::WouldBlock => {
                let error = io::Error::new(ErrorKind::ResourceBusy, "another process is using it");
                return Err(Error::io(path.parent().unwrap_or(path))(error));
            }
            fs::TryLockError::Error(error) => return Err(Error::io(path)(error)),
        }
    }
    Ok(is_at(&file, path).then_some(file))
}

/// Writes down which worktree a directory is for, and the disk where that is.
fn note(mut file: &File, root: &Path) -> io::Result<()> {
    let text = [root.as_os_str().as_bytes(), b"\0", disk(root).as_os_str().as_bytes()].concat();
    let mut known = Vec::new();
    file.read_to_end(&mut known)?;
    if known != text {
        file.set_len(0)?;
        file.rewind()?;
        file.write_all(&text)?;
    }
    Ok(())
}

/// Makes sure that something does not exist.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    let result = match fs::symlink_metadata(path) {
        Ok(it) if it.is_dir() => match fs::remove_dir_all(path) {
            Err(error) if is_closed(&error, path) => fs::remove_dir_all(path),
            result => result,
        },
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    if_there(result).map(drop)
}

/// Whether we could not do something because somebody has closed one of our directories, which is open now.
///
/// A test takes the permissions of a directory away to see what a program says then. If somebody stops the test there,
/// nobody gives them back.
pub(crate) fn is_closed(error: &io::Error, dir: &Path) -> bool {
    error.kind() == ErrorKind::PermissionDenied && open_all(dir).unwrap_or(false)
}

/// Opens a directory of ours and all those below it, and says whether one was closed.
pub(crate) fn open_all(dir: &Path) -> io::Result<bool> {
    let mode = fs::symlink_metadata(dir)?.permissions().mode();
    let mut was_closed = mode & 0o700 != 0o700;
    if was_closed {
        fs::set_permissions(dir, Permissions::from_mode(mode | 0o700))?;
    }
    for child in fs::read_dir(dir)? {
        let child = child?;
        if child.file_type()?.is_dir() {
            was_closed |= open_all(&child.path())?;
        }
    }
    Ok(was_closed)
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn it_is_free_as_soon_as_we_leave_it() {
        let (home, root) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let claim = Claim::take(home.path(), root.path()).unwrap();
        assert!(Claim::take(home.path(), root.path()).is_err());
        // This is what a program has while it starts.
        let _theirs = claim.marker.try_clone().unwrap();
        drop(claim);
        Claim::take(home.path(), root.path()).unwrap();
    }

    /// The directory for a worktree. There is no repository in any of these, so all of them are gone.
    fn place(home: &TempDir, root: &TempDir) -> PathBuf {
        super::place(home.path(), root.path()).unwrap()
    }

    #[test]
    fn what_somebody_is_still_writing_goes_away_the_next_time() {
        let (home, busy, quiet) = (TempDir::new().unwrap(), TempDir::new().unwrap(), TempDir::new().unwrap());
        for round in 0..200 {
            let (dir, other) = (place(&home, &busy), place(&home, &quiet));
            let is_over = AtomicBool::new(false);
            thread::scope(|scope| {
                scope.spawn(|| {
                    for it in (0..50).cycle().take_while(|_| !is_over.load(Ordering::Relaxed)) {
                        _ = fs::create_dir(dir.join(format!("{it}")));
                        _ = fs::write(dir.join(format!("{it}/file")), "");
                    }
                });
                let removed = clean_up(home.path());
                is_over.store(true, Ordering::Relaxed);
                assert!(removed.unwrap().contains(&quiet.path().into()) && !other.exists(), "round {round}");
                assert!(!dir.exists() || dir.join("worktree").exists(), "round {round}: nobody would remove it");
            });
            clean_up(home.path()).unwrap();
            assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0, "round {round}");
        }
    }

    /// If somebody stops us in the middle, the next time has to know that the rest is ours.
    #[test]
    fn the_marker_stays_until_nothing_else_is_left() {
        let (home, root) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let dir = place(&home, &root);
        fs::create_dir(dir.join("answers")).unwrap();
        fs::write(dir.join("zero"), "").unwrap();
        empty(&dir, &dir.join("worktree")).unwrap();
        let left: Vec<_> = fs::read_dir(&dir).unwrap().map(|it| it.unwrap().file_name()).collect();
        assert_eq!(left, ["worktree"]);
    }

    #[test]
    fn what_cannot_be_removed_does_not_stop_the_rest() {
        let (home, roots) = (TempDir::new().unwrap(), [(); 3].map(|()| TempDir::new().unwrap()));
        let dirs = roots.each_ref().map(|it| place(&home, it));
        for dir in &dirs {
            fs::create_dir(dir.join("answers")).unwrap();
            fs::write(dir.join("answers/one"), "").unwrap();
            fs::write(dir.join("diary"), "").unwrap();
        }
        // On a Mac, somebody can say that one of the things in it stays, whatever its permissions are.
        let is_mac = cfg!(target_os = "macos");
        let lock = |is_locked| {
            let (flag, mode) = if is_locked { ("uchg", 0o500) } else { ("nouchg", 0o700) };
            if is_mac {
                assert!(Command::new("chflags").arg(flag).arg(dirs[1].join("answers")).status().unwrap().success());
            } else {
                fs::set_permissions(&dirs[1], Permissions::from_mode(mode)).unwrap();
            }
        };
        lock(true);
        let said = clean_up(home.path()).unwrap_err().to_string();
        assert!(said.contains(&name(roots[1].path())) && said.contains("not permitted") == is_mac, "{said}");
        assert_eq!(dirs.each_ref().map(|it| it.exists()), [false, true, false]);
        assert!(dirs[1].join("worktree").exists() && dirs[1].join("diary").exists() != is_mac);
        lock(false);
        assert_eq!(clean_up(home.path()).unwrap(), [roots[1].path()]);
    }

    #[test]
    fn what_a_test_has_closed_goes_away_too() {
        let (home, root) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let closed = place(&home, &root).join("made/target/tmp/closed");
        fs::create_dir_all(closed.join("more")).unwrap();
        fs::write(closed.join("more/file"), "").unwrap();
        for (dir, mode) in [(closed.join("more"), 0), (closed, 0o500)] {
            fs::set_permissions(dir, Permissions::from_mode(mode)).unwrap();
        }
        assert_eq!(clean_up(home.path()).unwrap(), [root.path()]);
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    }

    #[test]
    fn those_who_only_ask_for_the_place_do_not_wait_for_each_other() {
        let (home, root) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let dir = place(&home, &root);
        let marker = File::open(dir.join("worktree")).unwrap();
        marker.lock_shared().unwrap();
        let start = Instant::now();
        assert_eq!(place(&home, &root), dir);
        assert!(start.elapsed() < PATIENCE / 4);
        // Whoever wants it for themselves has to wait for all of them, and the other way round.
        assert!(Claim::take(home.path(), root.path()).is_err());
        marker.unlock().unwrap();
        let _claim = Claim::take(home.path(), root.path()).unwrap();
        assert!(super::place(home.path(), root.path()).is_err());
    }

    #[test]
    fn only_what_nobody_has_can_be_discarded() {
        let (home, root) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let dir = place(&home, &root);
        fs::create_dir(dir.join("target")).unwrap();
        for take in [Claim::take, Claim::share] {
            let _theirs = take(home.path(), root.path()).unwrap();
            assert!(Claim::of_nobody(&dir).unwrap().is_none(), "somebody has it");
        }
        Claim::of_nobody(&dir).unwrap().unwrap().discard().unwrap();
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
        assert!(Claim::of_nobody(&dir).unwrap().is_none(), "there is nothing left to take");
    }

    #[test]
    fn whoever_comes_while_somebody_discards_it_gets_a_new_one() {
        let (home, root) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let dir = place(&home, &root);
        fs::write(dir.join("old"), "").unwrap();
        let ours = Claim::of_nobody(&dir).unwrap().unwrap();
        thread::scope(|scope| {
            let coming = scope.spawn(|| Claim::share(home.path(), root.path()).unwrap());
            thread::sleep(PATIENCE / 10);
            ours.discard().unwrap();
            let theirs = coming.join().unwrap();
            assert!(theirs.dir().join("worktree").exists() && !theirs.dir().join("old").exists());
            assert!(Claim::of_nobody(&dir).unwrap().is_none(), "and it is theirs");
        });
    }

    #[test]
    fn what_somebody_was_discarding_goes_away_the_next_time() {
        let home = TempDir::new().unwrap();
        for name in ["discarded-1/target", "of-somebody-else"] {
            fs::create_dir_all(home.path().join(name)).unwrap();
        }
        assert_eq!(clean_up(home.path()).unwrap(), Vec::<PathBuf>::new());
        let left: Vec<_> = fs::read_dir(home.path()).unwrap().map(|it| it.unwrap().file_name()).collect();
        assert_eq!(left, ["of-somebody-else"]);
    }

    #[test]
    fn it_says_when_somebody_took_it_for_the_last_time() {
        let (home, root) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        assert_eq!(Claim::all(&home.path().join("nothing")).unwrap(), []);
        let dir = fs::canonicalize(place(&home, &root)).unwrap();
        fs::create_dir(home.path().join("of-somebody-else")).unwrap();
        let used = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        File::options().write(true).open(dir.join("worktree")).unwrap().set_modified(used).unwrap();
        let all = || Claim::all(&fs::canonicalize(home.path()).unwrap()).unwrap();
        assert_eq!(all(), [Kept { dir, root: root.path().into(), used }]);
        place(&home, &root);
        assert_eq!(all()[0].used, used, "to know where it is, is not to use it");
        drop(Claim::share(home.path(), root.path()).unwrap());
        assert!(all()[0].used > used + Duration::from_secs(1));
    }

    #[test]
    fn several_may_clean_up_at_the_same_time() {
        let home = TempDir::new().unwrap();
        for _ in 0..20 {
            let roots: Vec<_> = (0..20).map(|_| TempDir::new().unwrap()).collect();
            for root in &roots {
                fs::create_dir(place(&home, root).join("target")).unwrap();
            }
            thread::scope(|scope| (0..4).for_each(|_| _ = scope.spawn(|| clean_up(home.path()).unwrap())));
            assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
        }
    }

    #[test]
    fn a_worktree_may_come_back_while_somebody_cleans_up() {
        let (home, root) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let claim = Claim::take(home.path(), root.path()).unwrap();
        let dir = claim.dir.clone();
        thread::scope(|scope| {
            let cleaning = scope.spawn(|| clean_up(home.path()).unwrap());
            // It has seen that the worktree is gone, and waits for us.
            thread::sleep(PATIENCE / 10);
            fs::create_dir(root.path().join(".git")).unwrap();
            drop(claim);
            assert_eq!(cleaning.join().unwrap(), Vec::<PathBuf>::new());
        });
        assert!(dir.join("worktree").exists());
    }

    #[test]
    fn whoever_comes_while_somebody_cleans_up_waits_and_makes_it_again() {
        let (home, root) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let claim = Claim::take(home.path(), root.path()).unwrap();
        fs::write(claim.dir.join("old"), "").unwrap();
        thread::scope(|scope| {
            let coming = scope.spawn(|| place(&home, &root));
            thread::sleep(PATIENCE / 10);
            fs::remove_dir_all(&claim.dir).unwrap();
            drop(claim);
            let dir = coming.join().unwrap();
            assert!(dir.join("worktree").exists() && !dir.join("old").exists());
        });
    }
}
