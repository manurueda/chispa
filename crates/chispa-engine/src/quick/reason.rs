//! Why Cargo has to build, although it did before.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The first Cargo that gives each crate a directory of its own. In what an older one has built we find nothing, so it
/// always has to build.
pub const OLDEST_CARGO: u32 = 100;

/// The newest Cargo of which the [list](Reason) is whole: 101 is 1.101. A newer one may have one more reason to build,
/// so whoever has it says nothing of what is [around the source](crate::Around). `docs/new-rust.md` says how to look.
pub const NEWEST_CARGO: u32 = 101;

/// Why a question cannot be answered without Cargo. This is the whole list: if none of these is true, Cargo would find
/// what we find.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Whoever asks does not say where to build, or what there is around the source.
    Unprepared,
    /// We do not know what this argument does.
    Argument(String),
    /// Nobody has asked this before in this directory, with these tools and these variables.
    New,
    /// This file says what there is to build, or how, and it is not as it was. A link counts too.
    Setting(PathBuf),
    /// There is one source more, or one less, where Cargo [goes](super::names) by the names of files. It finds tests,
    /// examples and programs like that.
    Names,
    /// Something changed that the build script of this package looks at.
    Watched(String),
    /// Somebody has touched or deleted this file, which Cargo had left there.
    Output(PathBuf),
    /// This has to be made again, and nobody has seen how Cargo does it, or not with the settings that there are now.
    Edited(String),
    /// The build script of this package has to be made again, and what it says then is for Cargo.
    Script(String),
    /// We had this made again, and it did not go well. If that is because of a mistake in a source, there is no need
    /// for this, because we can say what Cargo would.
    Failed(String),
    /// rustc has said something new that only Cargo understands.
    Aside,
    /// Cargo runs these tests without telling us how: they are for another target, or somebody else says who starts
    /// them. Without Cargo nobody would run them.
    Unseen(String),
    /// This is part of what is built, and it is not in the worktree, so we would not see its changes.
    Outside(PathBuf),
    /// We cannot find out what rustc read to make this.
    Unread(String),
    /// The build script of this package runs every time, or we cannot see all that it looks at.
    Restless(String),
    /// A build script looks at this variable, or something that Cargo has downloaded does, and there is something else
    /// in it now.
    Variable(String),
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unprepared => write!(f, "nobody has said where to build, or what is around the source"),
            Self::Argument(it) => write!(f, "we do not know what `{it}` does"),
            Self::New => write!(f, "nobody has asked this here before with these tools and variables"),
            Self::Setting(it) => write!(f, "{} has changed, and it says how to build", it.display()),
            Self::Names => write!(f, "a source file is new, or gone"),
            Self::Watched(it) => write!(f, "something changed that the build script of `{it}` looks at"),
            Self::Output(it) => write!(f, "{} is not as Cargo left it", it.display()),
            Self::Edited(it) => write!(f, "{it} has to be made again, and only Cargo knows how"),
            Self::Script(it) => write!(f, "{it} has to be made again, and then it has to run"),
            Self::Failed(it) => write!(f, "{it} could not be made"),
            Self::Aside => write!(f, "rustc has said something new that only Cargo understands"),
            Self::Unseen(it) => write!(f, "Cargo ran the tests of {it} without us"),
            Self::Outside(it) => write!(f, "{} is outside the worktree", it.display()),
            Self::Unread(it) => write!(f, "nobody knows what rustc read for {it}"),
            Self::Restless(it) => write!(f, "nobody can tell when the build script of `{it}` has to run"),
            Self::Variable(it) => write!(f, "something looks at `{it}`, and there is something else in it now"),
        }
    }
}
