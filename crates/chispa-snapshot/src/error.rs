//! What can go wrong. None of it is an answer about the code.

use std::ffi::OsStr;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::{fmt, io};

use rustix::io::Errno;

/// Why there is no name, or no copy.
#[derive(Debug)]
pub enum Error {
    /// Git refused, and this is what it said.
    Git(String),
    /// This cannot be named, and a guess would be worse than nothing.
    CannotName {
        /// What is in the way, relative to the worktree.
        path: PathBuf,
        /// In words a person can act on.
        reason: String,
    },
    /// These files are no longer those of the snapshot.
    Moved(Vec<PathBuf>),
    /// The source needs something that is not in the worktree, so a copy elsewhere would not find it.
    Outside {
        /// The manifest, configuration or link that says so, relative to the worktree.
        from: PathBuf,
        /// Where it points, as written.
        to: PathBuf,
    },
    /// The system refused.
    Io {
        /// What we were working on.
        path: PathBuf,
        /// What it said.
        error: io::Error,
    },
}

impl Error {
    pub(crate) fn cannot_name(path: &[u8], reason: &str) -> Self {
        Self::CannotName { path: OsStr::from_bytes(path).into(), reason: reason.into() }
    }

    /// A commit has this file, and nobody has it here. Git could ask a server for it, and for us it asks none.
    pub(crate) fn never_fetched(path: &[u8]) -> Self {
        Self::cannot_name(path, "it is in the commit, and Git does not have what it says, as in a partial clone")
    }

    /// A commit asks for this version of a submodule, and the one here has never heard of it.
    pub(crate) fn never_brought(submodule: &[u8], commit: &str) -> Self {
        let reason = "the commit asks for a version of this submodule that is not here";
        Self::cannot_name(submodule, &format!("{reason}, {commit}. `git submodule update` brings it"))
    }

    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> Self {
        move |error| Self::Io { path: path.into(), error }
    }
}

/// What the system finds at a path, or nothing if there is nothing that a build could use either. That is so each time
/// that somebody looks. Whatever else goes wrong may be over in a moment, as when too many files are open, and whoever
/// took it for nothing would give another name to the same.
pub(crate) fn there<T>(path: &Path, found: io::Result<T>) -> Result<Option<T>, Error> {
    match found {
        Err(error) if is_for_good(&error) => Ok(None),
        found => found.map(Some).map_err(Error::io(path)),
    }
}

/// The same for what can be on a disk that is far away, as a directory of `PATH` or what a link leads to. If it does
/// not answer, a build finds nothing there either, and it can be so for days. What is wrong with us is still an error.
pub(crate) fn there_or_far<T>(path: &Path, found: io::Result<T>) -> Result<Option<T>, Error> {
    match found {
        Err(error) if !is_ours(&error) => Ok(None),
        found => there(path, found),
    }
}

/// Whether something goes wrong because of us, or of how busy the system is, and not because of the file.
pub(crate) fn is_ours(error: &io::Error) -> bool {
    let ours = [Errno::MFILE, Errno::NFILE, Errno::NOMEM, Errno::NOBUFS, Errno::AGAIN, Errno::INTR];
    Errno::from_io_error(error).is_some_and(|it| ours.contains(&it))
}

/// Whether an error is about the path, and not about this moment.
pub(crate) fn is_for_good(error: &io::Error) -> bool {
    use ErrorKind::{
        InvalidData, InvalidFilename, InvalidInput, IsADirectory, NotADirectory, NotFound, PermissionDenied,
    };
    let is_about_path = matches!(
        error.kind(),
        InvalidData | InvalidFilename | InvalidInput | IsADirectory | NotADirectory | NotFound | PermissionDenied
    );
    is_about_path || Errno::from_io_error(error) == Some(Errno::LOOP)
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Git(said) => f.write_str(said),
            Self::CannotName { path, reason } => write!(f, "cannot name {}: {reason}", path.display()),
            Self::Moved(paths) => {
                let first = paths.first().map(|it| it.display().to_string()).unwrap_or_default();
                write!(f, "the source changed: {first}")?;
                if paths.len() > 1 { write!(f, " and {} more", paths.len() - 1) } else { Ok(()) }
            }
            Self::Outside { from, to } => {
                write!(f, "{} needs {}, which is outside the worktree", from.display(), to.display())
            }
            Self::Io { path, error } => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { error, .. } => Some(error),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_wrong_now_is_not_the_same_as_nothing() {
        let found = |errno: Errno| there::<()>(Path::new("file"), Err(errno.into())).map_err(|error| error.to_string());
        for errno in [Errno::NOENT, Errno::NOTDIR, Errno::ISDIR, Errno::LOOP, Errno::ACCESS, Errno::PERM] {
            assert_eq!(found(errno), Ok(None), "{errno}");
        }
        for errno in [Errno::MFILE, Errno::NFILE, Errno::NOMEM, Errno::INTR, Errno::IO] {
            assert!(found(errno).unwrap_err().starts_with("file: "), "{errno}");
        }
    }

    #[test]
    fn a_disk_that_is_far_away_and_does_not_answer_has_nothing() {
        let found = |errno: Errno| there_or_far::<()>(Path::new("file"), Err(errno.into())).map_err(|_| "an error");
        for errno in [Errno::NOENT, Errno::IO, Errno::STALE, Errno::TIMEDOUT, Errno::HOSTDOWN] {
            assert_eq!(found(errno), Ok(None), "{errno}");
        }
        for errno in [Errno::MFILE, Errno::NFILE, Errno::NOMEM] {
            assert_eq!(found(errno), Err("an error"), "{errno}");
        }
    }
}
