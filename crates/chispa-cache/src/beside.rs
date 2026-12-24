//! How we write next to what Cargo builds.
//!
//! There are links in some worktrees, and some have files that are also in another one, because whoever made it did not
//! want to compile everything again (`cp -l`). Whoever writes in a file that is there writes in all of those places. So a
//! file of ours is always a new one, in the place of whatever has its name.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Component, Path};

/// Makes a new file, which is empty.
pub(crate) fn create(file: &Path) -> io::Result<File> {
    remove(file)?;
    File::create_new(file)
}

/// Makes a new file with something in it.
pub(crate) fn write(file: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    create(file)?.write_all(content.as_ref())
}

/// Opens a file to add something at its end. Only a link is replaced, because what others have in the same file is good
/// for everybody or for nobody.
pub(crate) fn append(file: &Path) -> io::Result<File> {
    if fs::symlink_metadata(file).is_ok_and(|it| !it.is_file()) {
        remove(file)?;
    }
    File::options().append(true).create(true).open(file)
}

/// Whether a name from the store is of something inside the directory where we are going to put it.
pub(crate) fn is_inside(name: &str) -> bool {
    !name.is_empty() && Path::new(name).components().all(|it| matches!(it, Component::Normal(_)))
}

fn remove(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn only_the_file_with_that_name_changes() {
        let dir = tempfile::tempdir().unwrap();
        let [ours, theirs] = ["ours", "theirs"].map(|it| dir.path().join(it));
        let is_untouched = || fs::read_to_string(&theirs).is_ok_and(|it| it == "not ours");
        fs::write(&theirs, "not ours").unwrap();
        for lead in [|from: &Path, to: &Path| symlink(from, to), |from: &Path, to: &Path| fs::hard_link(from, to)] {
            lead(&theirs, &ours).unwrap();
            write(&ours, "one").unwrap();
            assert_eq!(fs::read_to_string(&ours).unwrap(), "one");
            write(&ours, "2").unwrap();
            assert!(fs::read_to_string(&ours).unwrap() == "2" && is_untouched());
            fs::remove_file(&ours).unwrap();
        }
        symlink(&theirs, &ours).unwrap();
        append(&ours).unwrap().write_all(b"one").unwrap();
        append(&ours).unwrap().write_all(b"two").unwrap();
        assert!(fs::read_to_string(&ours).unwrap() == "onetwo" && is_untouched());
        fs::remove_file(&ours).unwrap();
        fs::create_dir(&ours).unwrap();
        assert!(write(&ours, "").is_err(), "a folder is something else");
    }

    #[test]
    fn a_name_that_leads_out_of_its_directory_is_not_ours() {
        assert!(["a", "a/b", "...", "a b"].into_iter().all(is_inside));
        assert!(!["", "..", "a/../../b", "/a", "./a"].into_iter().any(is_inside));
    }
}
