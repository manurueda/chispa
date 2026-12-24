//! Where the engines build.
//!
//! Each one has a directory of its own, except stock Cargo, which builds where it always does. So nobody waits for an
//! editor or another Cargo that is using the one of the project, and nobody can take what one of them leaves for the
//! work of another.
//!
//! They are in the one of the project if that is possible, because then they are at the same place in every worktree,
//! and what the compiler remembers in one is good for the others (`chispa_cache`). `cargo clean` takes them away. If
//! the project has none that is only for this worktree and that Git ignores, they are with everything else of ours.
//!
//! Wherever it is, there is a directory of ours for the worktree, and whoever builds shares it meanwhile. So nobody
//! [makes room](crate::room) with what is in use.

use std::collections::BTreeSet;
use std::ops::Deref;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, io, process};

use chispa_engine::{Cargo, Quick};
use chispa_snapshot::Claim;
use rustix::fs::{XattrFlags, setxattr};

use crate::desk::Desk;
use crate::diary::Diary;

/// What says where Cargo builds, besides the project itself.
const VARIABLES: [&str; 4] = ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_BUILD_BUILD_DIR", "CARGO_HOME"];

/// The mark of what can be made again. See <https://bford.info/cachedir/>.
const TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55\n# This directory is for Cargo. Chispa created it.\n";

/// Time Machine does not keep what has this, which is the same that Cargo writes: a binary list of properties with only
/// the text `com.apple.backupd`.
const NOT_IN_BACKUPS: (&str, &[u8]) = (
    "com.apple.metadata:com_apple_backup_excludeItem",
    b"bplist00\x5f\x10\x11com.apple.backupd\x08\0\0\0\0\0\0\x01\x01\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x1c",
);

/// The name of ours in the one of the project. [`Quick`] builds in it.
const OURS: &str = "chispa";

/// Where the others build in ours, each one in a directory with its name.
const OTHERS: &str = "engines";

/// One of those directories. Until this is dropped, nobody takes it away.
pub struct Place {
    dir: PathBuf,
    _claim: Claim,
}

impl Deref for Place {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.dir
    }
}

/// The directory where the engine with this name builds for whoever is at this desk. Only Cargo knows where the one of
/// the project is, and to ask it takes a moment, so we go by what it said the last time. Whoever confirms behind
/// [asks again](ask_again).
pub fn find(desk: &Desk, engine: &str) -> Result<Place, String> {
    let claim = desk.worktree.share_in(&desk.home.quick()).map_err(|error| error.to_string())?;
    let dir = desk.dir();
    let target = remembered(&memory(desk, &dir)).unwrap_or_else(|| ask_again(desk, &dir));
    let create_ours = |target: PathBuf| {
        let ours = target.join(OURS);
        create(&target).and_then(|()| create(&ours)).is_ok().then_some(ours)
    };
    let inside = target.filter(|it| is_in(it, desk.root())).and_then(create_ours);
    let ours = inside.unwrap_or_else(|| claim.dir().into());
    let dir = if engine == Quick::NAME { ours } else { ours.join(OTHERS).join(engine) };
    Ok(Place { dir, _claim: claim })
}

/// Asks Cargo where the project builds if somebody is in this directory, and remembers it. Nothing if we cannot build
/// there. If Cargo does not know, that is not remembered.
pub fn ask_again(desk: &Desk, dir: &Path) -> Option<PathBuf> {
    let places = Cargo::places(dir).ok()?;
    let fits = is_for_us(&places, desk.root(), &desk.home.cache);
    let [target, _] = places;
    let target = fits.then_some(target);
    // Without it, the next one has to ask too.
    _ = serde_json::to_vec(&target).map(|it| fs::write(memory(desk, dir), it));
    target
}

/// Where they have built in the project itself, for everybody who has asked in the worktree at `root`, which has its
/// diary in this directory. Only what says that it can be made again.
pub fn inside(root: &Path, diary: &Path) -> BTreeSet<PathBuf> {
    let targets = Diary::places(diary).filter_map(|it| remembered(&it)?).filter(|it| is_in(it, root));
    targets.map(|it| it.join(OURS)).filter(|it| it.join("CACHEDIR.TAG").is_file()).collect()
}

/// Where it is remembered for whoever asks from this directory with these variables.
fn memory(desk: &Desk, dir: &Path) -> PathBuf {
    let asker = format!("{:?}", (dir, VARIABLES.map(env::var_os)));
    desk.diary.place(&blake3::hash(asker.as_bytes()).to_hex()[..16])
}

/// What is in that file. Nothing if nobody has asked, or if somebody is writing it now.
fn remembered(memory: &Path) -> Option<Option<PathBuf>> {
    serde_json::from_slice(&fs::read(memory).ok()?).ok()
}

/// Whether we can build where Cargo does. With the cache on another disk everything would have to be copied, so we stay
/// there too.
fn is_for_us(places: &[PathBuf; 2], root: &Path, cache: &Path) -> bool {
    let disk = |it: &Path| it.ancestors().find_map(|it| fs::metadata(it).ok()).map(|it| it.dev());
    places.iter().all(|it| is_in(it, root) && is_ignored(it, root)) && disk(root) == disk(cache)
}

/// Whether something is below the top of a worktree, also if there are links on the way.
fn is_in(path: &Path, root: &Path) -> bool {
    let real = path.ancestors().find_map(|it| it.canonicalize().ok());
    path != root && path.starts_with(root) && real.is_some_and(|it| it.starts_with(root))
}

/// Whether Git does not see what is in a directory, which does not have to exist.
fn is_ignored(directory: &Path, root: &Path) -> bool {
    let git = Command::new("git").args(["check-ignore", "-q"]).arg(directory.join(OURS)).current_dir(root).output();
    git.is_ok_and(|it| it.status.success())
}

/// Creates a target directory if it is not there, as Cargo would: it says that it can be made again, and it is not in
/// the backups. Cargo does not do that for one that somebody else created.
fn create(target: &Path) -> io::Result<()> {
    if target.is_dir() {
        return Ok(());
    }
    let mut name = target.as_os_str().to_owned();
    name.push(format!(".chispa-{}", process::id()));
    let new = PathBuf::from(name);
    fs::create_dir_all(&new)?;
    fs::write(new.join("CACHEDIR.TAG"), TAG)?;
    if cfg!(target_os = "macos") {
        // If that is not possible, there will be more in the backups.
        _ = setxattr(&new, NOT_IN_BACKUPS.0, NOT_IN_BACKUPS.1, XattrFlags::empty());
    }
    // It gets its name when it is ready. Somebody else may be doing the same.
    fs::rename(&new, target).or_else(|error| {
        fs::remove_dir_all(&new)?;
        if target.is_dir() { Ok(()) } else { Err(error) }
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::home::Home;

    /// A repository that ignores `target`, with its real path, and a place for a cache that nobody has created yet.
    fn repository() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let [root, cache] = ["project", "cache"].map(|it| dir.path().canonicalize().unwrap().join(it));
        fs::create_dir(&root).unwrap();
        assert!(Command::new("git").args(["init", "-q"]).current_dir(&root).status().unwrap().success());
        fs::write(root.join(".gitignore"), "/target/\n/inner/target\n").unwrap();
        (dir, root, cache)
    }

    #[test]
    fn it_has_to_be_in_the_worktree_and_ignored() {
        let (dir, root, cache) = repository();
        let fits = |target: &str, build: &str| is_for_us(&[target, build].map(|it| root.join(it)), &root, &cache);
        assert!(fits("target", "target") && fits("inner/target", "inner/target"));
        for (target, build) in [("other", "other"), ("target", "other"), ("", ""), ("target", "/fast"), ("/x", "/x")] {
            assert!(!fits(target, build), "{target} {build}");
        }
        symlink(dir.path(), root.join("target")).unwrap();
        assert!(!fits("target", "target"), "it is not really there");
        assert!(!is_for_us(&["inner/target"; 2].map(|it| root.join(it)), &root, Path::new("/dev")), "another disk");
    }

    #[test]
    fn each_engine_has_a_directory_of_its_own() {
        let (_dir, root, cache) = repository();
        let desk = Desk::open(&root, Home::new(cache.join("state"), cache)).unwrap();
        let places = || ["quick", "ohm", "forge"].map(|it| find(&desk, it).unwrap().to_path_buf());
        // Nobody knows where this project builds, because it is none.
        let [ours, ohm, forge] = places();
        assert!(ours.starts_with(desk.home.quick()));
        assert_eq!([ohm, forge], ["ohm", "forge"].map(|it| ours.join("engines").join(it)));

        fs::write(memory(&desk, &desk.dir()), serde_json::to_vec(&root.join("target")).unwrap()).unwrap();
        let ours = root.join("target/chispa");
        assert_eq!(places(), [ours.clone(), ours.join("engines/ohm"), ours.join("engines/forge")]);
        let diary =
            desk.home.worktrees().join(desk.worktree.place_in(&desk.home.quick()).unwrap().file_name().unwrap());
        assert_eq!(inside(&root, &diary), [ours].into(), "all of it goes away together, whoever has built");
    }

    #[test]
    fn it_is_created_as_cargo_would() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("inner/target");
        create(&target).unwrap();
        assert!(fs::read_to_string(target.join("CACHEDIR.TAG")).unwrap().starts_with("Signature: "));
        if cfg!(target_os = "macos") {
            let mut mark = [0; 128];
            let length = rustix::fs::getxattr(&target, NOT_IN_BACKUPS.0, &mut mark).unwrap();
            assert_eq!(&mark[..length], NOT_IN_BACKUPS.1);
        }
        fs::write(target.join("program"), "").unwrap();
        create(&target).unwrap();
        assert!(target.join("program").exists(), "it stays as it is");
        assert_eq!(fs::read_dir(dir.path().join("inner")).unwrap().count(), 1);

        let file = dir.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(create(&file).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2, "nothing is left behind");
    }

    #[test]
    fn what_is_half_written_is_not_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let memory = dir.path().join("memory");
        assert_eq!(remembered(&memory), None);
        for (text, expected) in
            [("", None), ("\"/w/tar", None), ("null", Some(None)), ("\"/w/target\"", Some(Some("/w/target".into())))]
        {
            fs::write(&memory, text).unwrap();
            assert_eq!(remembered(&memory), expected, "{text}");
        }
    }
}
