//! What can go wrong. None of it is an answer about the code.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::{fmt, io};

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

    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> Self {
        move |error| Self::Io { path: path.into(), error }
    }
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
