//! What is built: something that has versions and edits.

use std::hash::Hash;
use std::path::Path;

use crate::lab::Given;
use crate::tree::Tree;

/// Two files of a workspace whose compilers can wait once they have read their sources. The one that waits locks the
/// first file, and then it wants to share the second one. Both are always there, and nobody ever writes them.
pub const HERE: &str = "pause/here.txt";
/// See [`HERE`].
pub const UNTIL: &str = "pause/until.txt";

/// Something that changes and can be built.
pub trait Project {
    /// One version of it.
    type Version: Clone + Eq + Hash;
    /// What makes one version out of another. It says where it ends and not how to get there, so that
    /// it means the same when the edits before it are taken away.
    type Edit: Clone + PartialEq;

    /// The version it starts with.
    fn start(&self) -> Self::Version;

    /// The version after an edit.
    fn after(&self, version: &Self::Version, edit: &Self::Edit) -> Self::Version;

    /// The files of a version.
    fn tree(&self, version: &Self::Version) -> Tree;

    /// Where the workspace is, among those files.
    fn workspace(&self) -> &Path {
        Path::new("")
    }

    /// The files that a folder has besides a worktree, given its path in the lab. They are never of a version, and some
    /// macros look there.
    fn around(&self, _folder: &Path) -> Tree {
        Tree::new()
    }

    /// What Cargo would have downloaded, by its path in the home of Cargo.
    fn downloads(&self) -> Tree {
        Tree::new()
    }

    /// What a version gives to the build besides its files.
    fn given(&self, _version: &Self::Version) -> Given {
        Given::default()
    }

    /// Whether Cargo has no way to know that something changed between two versions.
    fn is_hidden(&self, _before: &Self::Version, _after: &Self::Version) -> bool {
        false
    }

    /// Edits that do less than this one.
    fn simpler(&self, _edit: &Self::Edit) -> Vec<Self::Edit> {
        Vec::new()
    }
}
