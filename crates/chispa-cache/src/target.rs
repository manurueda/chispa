//! Target directories, as Cargo creates them.

use std::path::Path;
use std::{fs, io, process};

use crate::sys;

/// The mark of what can be made again. See <https://bford.info/cachedir/>.
const TAG_NAME: &str = "CACHEDIR.TAG";
const TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55\n# This directory is for Cargo. Chispa created it.\n";

/// Creates a target directory if it is not there, as Cargo would: it says that it can be made again, and it is not in
/// the backups. Cargo does not do that for one that somebody else created.
///
/// It gets ready `aside`, in a directory of ours on the same disk. If somebody kills us before that, nothing of it is
/// in the project, where nobody would ever take it away.
pub fn create_target(target: &Path, aside: &Path) -> io::Result<()> {
    if target.is_dir() {
        return Ok(());
    }
    let new = aside.join(format!("new-{}", process::id()));
    make(&new).and_then(|()| take_place(&new, target)).or_else(|error| {
        _ = fs::remove_dir_all(&new);
        // Somebody else was doing the same.
        if target.is_dir() { Ok(()) } else { Err(error) }
    })
}

/// The same for one where nobody builds but us. If somebody ran `cargo clean` in the middle of a build, whoever was
/// still at work has brought it back without its mark. Then nobody would know that it can go, and it would stay for
/// ever.
pub fn create_own_target(target: &Path, aside: &Path) -> io::Result<()> {
    create_target(target, aside)?;
    if target.join(TAG_NAME).exists() { Ok(()) } else { mark(target) }
}

fn make(new: &Path) -> io::Result<()> {
    fs::create_dir_all(new)?;
    mark(new)
}

/// Says that a directory can be made again.
fn mark(target: &Path) -> io::Result<()> {
    fs::write(target.join(TAG_NAME), TAG)?;
    // If that is not possible, there will be more in the backups.
    _ = sys::keep_out_of_backups(target);
    Ok(())
}

fn take_place(new: &Path, target: &Path) -> io::Result<()> {
    target.parent().map_or(Ok(()), fs::create_dir_all)?;
    fs::rename(new, target)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::{iter, thread};

    use super::*;

    #[test]
    fn it_is_created_as_cargo_would() {
        let [dir, aside] = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let create = |target: &Path| create_target(target, aside.path());
        let target = dir.path().join("inner/target");
        create(&target).unwrap();
        assert!(fs::read_to_string(target.join("CACHEDIR.TAG")).unwrap().starts_with("Signature: "));
        #[cfg(target_os = "macos")]
        {
            let said = process::Command::new("/usr/bin/xattr").arg(&target).output().unwrap().stdout;
            assert!(String::from_utf8(said).unwrap().contains("com_apple_backup_excludeItem"));
        }
        fs::write(target.join("program"), "").unwrap();
        create(&target).unwrap();
        assert!(target.join("program").exists(), "it stays as it is");
        assert_eq!(fs::read_dir(dir.path().join("inner")).unwrap().count(), 1);

        let file = dir.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(create(&file).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2, "nothing is left behind");
        assert_eq!(fs::read_dir(aside.path()).unwrap().count(), 0);
    }

    /// `cargo clean` can come while somebody builds there.
    #[test]
    fn only_ours_gets_its_mark_again_if_somebody_took_it_away() {
        let [dir, aside] = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let tag = dir.path().join(TAG_NAME);
        create_target(dir.path(), aside.path()).unwrap();
        assert!(!tag.exists(), "somebody else created it, and Cargo does not mark it either");
        create_own_target(dir.path(), aside.path()).unwrap();
        assert_eq!(fs::read_to_string(&tag).unwrap(), TAG);
        fs::write(&tag, "by cargo").unwrap();
        create_own_target(dir.path(), aside.path()).unwrap();
        assert_eq!(fs::read_to_string(&tag).unwrap(), "by cargo", "it stays as it is");
    }

    /// So whoever is killed in the middle leaves nothing in the project, and `git status` never says anything about us.
    #[test]
    fn nobody_sees_it_in_the_project_before_it_is_ready() {
        let [dir, aside] = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let (project, old) = (dir.path().join("project"), dir.path().join("old"));
        let target = project.join("target");
        fs::create_dir(&project).unwrap();
        let (is_over, look) = (&AtomicBool::new(false), || fs::read_dir(&project).unwrap().flatten());
        let names = thread::scope(|scope| {
            let looks = iter::from_fn(|| (!is_over.load(Ordering::Relaxed)).then(look));
            let names = scope.spawn(|| looks.flatten().map(|it| it.file_name()).collect::<BTreeSet<_>>());
            for _ in 0..300 {
                let several = || create_target(&target, aside.path()).unwrap();
                thread::scope(|scope| (0..4).for_each(|_| _ = scope.spawn(several)));
                assert_eq!(fs::read_to_string(target.join("CACHEDIR.TAG")).unwrap(), TAG);
                fs::rename(&target, &old).unwrap();
                fs::remove_dir_all(&old).unwrap();
            }
            is_over.store(true, Ordering::Relaxed);
            names.join().unwrap()
        });
        assert!(names.iter().all(|it| it == "target"), "{names:?}");
        assert_eq!(fs::read_dir(aside.path()).unwrap().count(), 0);
    }
}
