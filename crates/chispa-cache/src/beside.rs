//! How we write next to what Cargo builds.
//!
//! There are links in some worktrees, and some have files that are also in another one, because whoever made it did not
//! want to compile everything again (`cp -l`). Whoever writes in a file that is there writes in all of those places. So
//! a file of ours is always a new one, in the place of whatever has its name.
//!
//! Since 1.102 Cargo empties the folder of the outputs before each compile. So what is good without them has a folder
//! of its own next to that one, if every crate has one for itself. What is about a program has to go with it.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

use chispa_process::files::if_there;

/// The folder for what only we read about a crate, given that of its outputs: `<hash>/chispa` for `<hash>/out`. Before
/// 1.100 all the crates have their outputs in the same one, and Cargo leaves there what it does not know.
pub(crate) fn ours(out_dir: &Path) -> PathBuf {
    let is_own = out_dir.ends_with("out") && out_dir.with_file_name("fingerprint").is_dir();
    if is_own { out_dir.with_file_name("chispa") } else { out_dir.into() }
}

/// Makes a new file, which is empty.
pub(crate) fn create(file: &Path) -> io::Result<File> {
    remove(file)?;
    File::create_new(file)
}

/// Makes a new file with something in it, and [its folder](make_folder_of).
pub(crate) fn write(file: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    make_folder_of(file)?;
    create(file)?.write_all(content.as_ref())
}

/// Makes the folder of a file if there is none, because Cargo does not make that of `ours`. It makes nothing above it:
/// if somebody has deleted all of that while the compiler was running, it has to stay away.
pub(crate) fn make_folder_of(file: &Path) -> io::Result<()> {
    match file.parent().map(fs::create_dir) {
        Some(Err(error)) if error.kind() != ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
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
    if_there(fs::remove_file(file)).map(drop)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn what_has_to_last_is_not_where_cargo_deletes() {
        let dir = tempfile::tempdir().unwrap();
        let path = |it: &str| dir.path().join(it);
        ["1/out", "1/fingerprint", "debug/deps", "debug/fingerprint", "mine/out"]
            .iter()
            .for_each(|it| fs::create_dir_all(path(it)).unwrap());
        for (out_dir, found) in [("1/out", "1/chispa"), ("debug/deps", "debug/deps"), ("mine/out", "mine/out")] {
            assert_eq!(ours(&path(out_dir)), path(found));
        }
        write(&ours(&path("1/out")).join("leaf.chispa"), "it makes the folder").unwrap();
        fs::remove_dir_all(path("1/out")).unwrap();
        assert!(path("1/chispa/leaf.chispa").exists());
        fs::remove_dir_all(path("1")).unwrap();
        assert!(write(&path("1/chispa/leaf.chispa"), "somebody has deleted all of it").is_err() && !path("1").exists());
    }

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
