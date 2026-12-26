//! Worktrees with the code of somebody else, which are only there to be reviewed.
//!
//! What is made there is not for the others, and [`chispa_cache::review`] says why. So such a worktree has a [`Home`]
//! of its own, with all that we keep: what is compiled, the verdicts, how often each engine was right and which tests
//! change their mind. The only thing that it takes from the others is what they have compiled.

use std::path::Path;

use chispa_cache::review;
use chispa_snapshot::Worktree;

use crate::home::Home;

/// What a person has to know when it begins.
pub const BEGUN: &str = "\
This worktree is under review. The others get nothing that is compiled or found out here from now on.
It still runs as you: its macros, build scripts and tests can read and write whatever you can, and that
includes what we keep about the others. Code that may be hostile belongs in a virtual machine.
What was compiled here before is with the others. `chispa cache clear` in one of them takes it away, but not
from what they have built since then.";

/// The same when it ends.
pub const ENDED: &str = "\
This worktree is like the others again. What it built is still in its target directory, and from now on
the others get what is made from that. `cargo clean` takes it away.";

/// Puts the worktree that contains a directory under review.
pub fn begin(dir: &Path, everybody: Home) -> Result<(), String> {
    let worktree = find(dir)?;
    mark(&worktree, everybody)?;
    if review::is_on(worktree.root()) {
        return Ok(());
    }
    // Whoever starts Cargo without us would not notice, and nothing would be apart.
    review::end(worktree.git_folder()).map_err(|error| error.to_string())?;
    Err(format!("{} has its Git directory somewhere else, so nobody could tell that it is apart", dir.display()))
}

/// Ends it. False if the worktree was not under review.
pub fn end(dir: &Path) -> Result<bool, String> {
    review::end(find(dir)?.git_folder()).map_err(|error| error.to_string())
}

/// The home for what is about a worktree, which is the one of everybody if it is not under review.
pub fn home_of(worktree: &Worktree, everybody: Home) -> Result<Home, String> {
    match review::name(worktree.git_folder()) {
        Ok(None) => Ok(everybody),
        // If the system cannot read it now, because too many files are open, perhaps it is not there. Whoever wrote it
        // for that would leave the worktree apart for ever.
        Err(error) if error.raw_os_error().is_some() => {
            Err(format!("nobody knows whether this worktree is under review: {error}"))
        }
        // Whatever it says, it is there. The worktree may have moved since.
        _ => mark(worktree, everybody),
    }
}

fn mark(worktree: &Worktree, everybody: Home) -> Result<Home, String> {
    let home = everybody.apart(worktree).map_err(|error| error.to_string())?;
    let (git, name) = (worktree.git_folder(), home.cache.file_name().unwrap_or_default().to_string_lossy());
    if !review::name(git).is_ok_and(|it| it.as_deref() == Some(&*name)) {
        review::begin(git, &name).map_err(|error| format!("cannot write in {}: {error}", git.display()))?;
    }
    Ok(home)
}

fn find(dir: &Path) -> Result<Worktree, String> {
    Worktree::find(dir).map_err(|error| format!("this is no worktree of Git: {error}"))
}
