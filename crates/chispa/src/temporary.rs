//! Where the tests of one directory put what they need for a moment.
//!
//! Many tests use the same names there every time. The ones of two worktrees at once, or those of a worktree and of the
//! copy that is being confirmed, would take their files from each other. So each directory has a place of its own.

use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown};
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use rustix::process::getuid;

/// The one of the tests that run in `root`. Nothing if there cannot be one: then they use the place that everybody uses,
/// as with Cargo.
pub fn directory(root: &Path) -> Option<PathBuf> {
    let place = place(root, &env::temp_dir()).ok()?;
    // Those of macOS end with a slash too, and some scripts count on it.
    Some(place.join(""))
}

/// The place for `root`, which is made if it is not there.
fn place(root: &Path, everybody: &Path) -> io::Result<PathBuf> {
    let name = blake3::hash(root.as_os_str().as_encoded_bytes()).to_hex();
    let place = around(everybody).join(format!("chispa-{}", &name[..8]));
    match fs::DirBuilder::new().mode(0o700).create(&place) {
        // On macOS files belong to the group of their directory, and that of `/tmp` is not one of ours.
        Ok(()) => chown(&place, None, Some(fs::metadata(everybody)?.gid()))?,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    // Everybody can write in `/tmp`, so somebody else may have made it first.
    let found = fs::symlink_metadata(&place)?;
    let is_ours = found.is_dir() && found.uid() == getuid().as_raw() && found.mode() & 0o077 == 0;
    if is_ours { Ok(place) } else { Err(io::Error::other("it is not only ours")) }
}

/// Where to make it: in the place that everybody uses. But that of macOS has 49 bytes already, and the path of a socket
/// cannot have more than 104. What fits there has to fit in ours, so it is somewhere shorter.
fn around(everybody: &Path) -> &Path {
    let is_of_macos = everybody.starts_with("/var/folders") && everybody.ends_with("T");
    if is_of_macos { Path::new("/tmp") } else { everybody }
}

#[cfg(test)]
mod tests {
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
        let elsewhere = tempfile::tempdir().unwrap();
        symlink(elsewhere.path(), &ours).unwrap();
        assert!(place(root, everybody.path()).is_err(), "it can point to anywhere");
        assert!(place(root, Path::new("/nowhere")).is_err());
    }
}
