//! Worktrees that are only there to be reviewed, with the code of somebody else.
//!
//! Its macros and build scripts run next to our notes and to the libraries that have just been compiled, and can change
//! all of that. Then what comes out is not what its name says. So such a worktree has a cache of its own, below the one
//! of everybody. It takes what is in that one, and leaves nothing there.
//!
//! What says so is a file where Git keeps what is only about that worktree. No commit can put it there or take it away, it
//! goes with the worktree, and we find it whoever has started Cargo.
//!
//! This is about what a build does by itself. Code that looks for the cache of everybody can write in it, because it runs
//! as the person.

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::arguments::Reason;
use crate::inputs::Environment;

/// The folder with what is only for those worktrees, in the cache and wherever else we keep something. Each of them has
/// one in it.
pub const FOLDER: &str = "review";

/// Our file among those of Git. It says what the folder of the worktree is called.
const MARK: &str = "chispa-review";

/// Puts a worktree under review. `git` is where Git keeps what is only about it, and `name` is what its folder is called.
pub fn begin(git: &Path, name: &str) -> io::Result<()> {
    fs::write(git.join(MARK), name)
}

/// The worktree is like the others again. False if it was before.
pub fn end(git: &Path) -> io::Result<bool> {
    match fs::remove_file(git.join(MARK)) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        ended => ended.map(|()| true),
    }
}

/// What the folder of a worktree is called, if it is under review.
pub fn name(git: &Path) -> io::Result<Option<String>> {
    let name = match fs::read_to_string(git.join(MARK)) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        name => name?,
    };
    // It becomes part of a path.
    let is_name = name.len() == 32 && name.bytes().all(|it| matches!(it, b'0'..=b'9' | b'a'..=b'f'));
    if is_name { Ok(Some(name)) } else { Err(io::Error::other(format!("{MARK} is damaged"))) }
}

/// Whether we find out by ourselves that what is compiled in a directory is under review.
pub fn is_on(directory: &Path) -> bool {
    directory.ancestors().filter_map(git_folder).any(|it| name(&it).is_ok_and(|it| it.is_some()))
}

/// The cache for whoever writes in `output`: the one of `everybody`, or the one of a worktree under review.
///
/// What Cargo downloads is compiled where it is, so then only `output` says whose it is. If that is not in the worktree
/// either, there is still the directory where somebody typed.
pub(crate) fn cache(everybody: &Path, output: Option<&Path>, environment: &Environment) -> Result<PathBuf, Reason> {
    let folder = everybody.join(FOLDER);
    let here = env::current_dir().ok();
    let typed = environment.get("PWD").map(Path::new);
    let places: Vec<_> = [here.as_deref(), output, typed].into_iter().flatten().collect();
    // The copy where stock Rust confirms is in there.
    if let Ok(real) = folder.canonicalize()
        && let Some(own) = places.iter().find_map(|it| it.strip_prefix(&real).ok()?.components().next())
    {
        return Ok(folder.join(own));
    }
    let tops: BTreeSet<_> = places.into_iter().flat_map(Path::ancestors).collect();
    for git in tops.into_iter().filter_map(git_folder) {
        let name = name(&git).map_err(|error| format!("nobody knows whether this is under review: {error}"))?;
        if let Some(name) = name {
            return Ok(folder.join(name));
        }
    }
    Ok(everybody.into())
}

/// Where Git keeps what is only about the worktree with this top directory, if it is one.
fn git_folder(top: &Path) -> Option<PathBuf> {
    let git = top.join(".git");
    let found = fs::metadata(&git).ok()?;
    if !found.is_file() {
        return found.is_dir().then_some(git);
    }
    let text = fs::read(git).ok()?;
    Some(top.join(OsStr::from_bytes(text.strip_prefix(b"gitdir: ")?.trim_ascii_end())))
}

#[cfg(test)]
mod tests {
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
    fn a_name_is_never_a_way_to_somewhere_else() {
        let dir = tempfile::tempdir().unwrap();
        for damaged in ["", "..", "../../../../../../etc/etc/etc/etc", &NAME.to_uppercase(), &format!("{NAME}\n")] {
            begin(dir.path(), damaged).unwrap();
            assert!(name(dir.path()).is_err(), "{damaged:?}");
        }
        begin(dir.path(), NAME).unwrap();
        assert_eq!(name(dir.path()).unwrap().as_deref(), Some(NAME));
    }
}
