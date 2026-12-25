//! Worktrees that are only there to be reviewed, with the code of somebody else.
//!
//! Its macros and build scripts run next to our notes and to the libraries that have just been compiled, and can change
//! all of that. Then what comes out is not what its name says. So such a worktree has a cache of its own, below the one
//! of everybody. It takes what is in that one, and leaves nothing there.
//!
//! What says so is a file where Git keeps what is only about that worktree. No commit can put it there or take it away,
//! it goes with the worktree, and we find it whoever has started Cargo.
//!
//! This is about what a build does by itself. Code that looks for the cache of everybody can write in it, because it
//! runs as the person.

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use chispa_process::files::if_there;

use crate::arguments::Reason;
use crate::inputs::Environment;

/// The folder with what is only for those worktrees, in the cache and wherever else we keep something. Each of them has
/// one in it.
pub const FOLDER: &str = "review";

/// Our file among those of Git. It says what the folder of the worktree is called.
const MARK: &str = "chispa-review";

/// Puts a worktree under review. `git` is where Git keeps what is only about it, and `name` is what its folder is
/// called.
pub fn begin(git: &Path, name: &str) -> io::Result<()> {
    fs::write(git.join(MARK), name)
}

/// The worktree is like the others again. False if it was before.
pub fn end(git: &Path) -> io::Result<bool> {
    if_there(fs::remove_file(git.join(MARK))).map(|it| it.is_some())
}

/// What the folder of a worktree is called, if it is under review.
pub fn name(git: &Path) -> io::Result<Option<String>> {
    let Some(name) = if_there(fs::read_to_string(git.join(MARK)))? else { return Ok(None) };
    // It becomes part of a path.
    let is_name = name.len() == 32 && name.bytes().all(|it| matches!(it, b'0'..=b'9' | b'a'..=b'f'));
    if is_name { Ok(Some(name)) } else { Err(io::Error::other(format!("{MARK} is damaged"))) }
}

/// Whether we find out by ourselves that what is compiled in a directory is under review.
pub fn is_on(directory: &Path) -> bool {
    let mut folders = directory.ancestors().filter_map(|it| git_folder(it).ok()?);
    folders.any(|it| name(&it).is_ok_and(|it| it.is_some()))
}

/// The cache for whoever writes in `output`: the one of `everybody`, or the one of a worktree under review.
///
/// What Cargo downloads is compiled where it is, so then only `output` says whose it is. If that is not in the worktree
/// either, there is still the directory where somebody typed.
pub(crate) fn cache(everybody: &Path, output: Option<&Path>, environment: &Environment) -> Result<PathBuf, Reason> {
    cache_from(env::current_dir().ok().as_deref(), everybody, output, environment)
}

/// The same for somebody who is `here`, and we may be somewhere else.
pub(crate) fn cache_from(
    here: Option<&Path>,
    everybody: &Path,
    output: Option<&Path>,
    environment: &Environment,
) -> Result<PathBuf, Reason> {
    let folder = everybody.join(FOLDER);
    let typed = environment.get("PWD").map(Path::new);
    let places: Vec<_> = [here, output, typed].into_iter().flatten().collect();
    // The copy where stock Rust confirms is in there.
    if let Ok(real) = folder.canonicalize()
        && let Some(own) = places.iter().find_map(|it| it.strip_prefix(&real).ok()?.components().next())
    {
        return Ok(folder.join(own));
    }
    let tops: BTreeSet<_> = places.into_iter().flat_map(Path::ancestors).collect();
    let unknown = |error| format!("nobody knows whether this is under review: {error}");
    for top in tops {
        let Some(git) = git_folder(top).map_err(unknown)? else { continue };
        if let Some(name) = name(&git).map_err(unknown)? {
            return Ok(folder.join(name));
        }
    }
    Ok(everybody.into())
}

/// Where Git keeps what is only about the worktree with this top directory, if it is one.
fn git_folder(top: &Path) -> io::Result<Option<PathBuf>> {
    use ErrorKind::{NotADirectory, NotFound, PermissionDenied};
    let git = top.join(".git");
    let found = match fs::metadata(&git) {
        // Whoever builds in a sandbox may not look at the directories above it.
        Err(error) if matches!(error.kind(), NotADirectory | NotFound | PermissionDenied) => return Ok(None),
        found => found?,
    };
    if !found.is_file() {
        return Ok(found.is_dir().then_some(git));
    }
    // It is there, so if we cannot read it now, because too many files are open, nobody knows.
    let text = fs::read(git)?;
    Ok(text.strip_prefix(b"gitdir: ").map(|it| top.join(OsStr::from_bytes(it.trim_ascii_end()))))
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const NAME: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn it_is_found_from_every_directory_of_the_worktree_and_from_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let [main, whole, relative] = ["main", "whole", "relative"].map(|it| dir.path().join(it));
        for name in ["whole", "relative"] {
            fs::create_dir_all(main.join(".git/worktrees").join(name)).unwrap();
            fs::create_dir_all(dir.path().join(name).join("src/deep")).unwrap();
        }
        let git = main.join(".git/worktrees");
        fs::write(whole.join(".git"), format!("gitdir: {}\n", git.join("whole").display())).unwrap();
        fs::write(relative.join(".git"), "gitdir: ../main/.git/worktrees/relative\n").unwrap();
        let all = [&main, &whole, &relative];
        let found = || all.map(|it| is_on(&it.join("src/deep")));

        assert_eq!(found(), [false; 3]);
        for (at, git) in [main.join(".git"), git.join("whole"), git.join("relative")].iter().enumerate() {
            begin(git, NAME).unwrap();
            assert_eq!(found(), [0, 1, 2].map(|it| it == at));
            assert!(end(git).unwrap() && !end(git).unwrap());
        }
    }

    #[test]
    fn what_is_in_the_folder_of_one_is_of_that_one() {
        let dir = tempfile::tempdir().unwrap();
        let everybody = dir.path().canonicalize().unwrap().join("cache");
        let own = everybody.join(FOLDER).join(NAME);
        let find = |output: &Path| cache(&everybody, Some(output), &Environment::new()).unwrap();
        assert_eq!(find(&own.join("copies/1/source/target/debug")), everybody, "there is no such folder");
        fs::create_dir_all(&own).unwrap();
        assert_eq!(find(&own.join("copies/1/source/target/debug")), own);
        assert_eq!(find(&everybody.join("copies/1/source/target/debug")), everybody);
    }

    #[test]
    fn if_nobody_can_tell_it_is_not_the_one_of_everybody() {
        let dir = tempfile::tempdir().unwrap();
        let [everybody, worktree, git] = ["cache", "worktree", "main/.git/worktrees/one"].map(|it| dir.path().join(it));
        [&worktree, &git].iter().for_each(|it| fs::create_dir_all(it).unwrap());
        fs::write(worktree.join(".git"), format!("gitdir: {}\n", git.display())).unwrap();
        begin(&git, NAME).unwrap();
        let find = || cache(&everybody, Some(&worktree.join("target/debug")), &Environment::new());
        assert_eq!(find(), Ok(everybody.join(FOLDER).join(NAME)));
        // With too many files open it is the same, for a moment. The administrator can read it all the same.
        fs::set_permissions(worktree.join(".git"), Permissions::from_mode(0o000)).unwrap();
        assert_ne!(find(), Ok(everybody.clone()));
    }

    #[test]
    fn one_sign_that_it_is_under_review_is_enough() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        fs::create_dir_all(path("worktree/.git")).unwrap();
        begin(&path("worktree/.git"), NAME).unwrap();
        let everybody = path("cache");
        let find = |output: &str, typed: &str| {
            let environment = [("PWD".to_owned(), path(typed).display().to_string())].into();
            cache(&everybody, Some(&path(output)), &environment).unwrap()
        };
        let own = everybody.join(FOLDER).join(NAME);
        assert_eq!(find("worktree/target/debug", "elsewhere"), own);
        assert_eq!(find("elsewhere", "worktree/leaf"), own);
        assert_eq!(find("elsewhere", "elsewhere"), everybody);
    }

    #[test]
    fn a_name_is_never_a_way_to_somewhere_else() {
        let dir = tempfile::tempdir().unwrap();
        for damaged in ["", "..", "../../../../../../etc/etc/etc/etc", &NAME.to_uppercase(), &format!("{NAME}\n")] {
            begin(dir.path(), damaged).unwrap();
            assert!(name(dir.path()).is_err(), "{damaged:?}");
        }
        begin(dir.path(), NAME).unwrap();
        assert_eq!(name(dir.path()).unwrap().as_deref(), Some(NAME));
        // If nobody can read it, that is not to say that it is not there.
        fs::remove_file(dir.path().join(MARK)).unwrap();
        fs::create_dir(dir.path().join(MARK)).unwrap();
        assert!(name(dir.path()).is_err() && end(dir.path()).is_err());
    }
}
