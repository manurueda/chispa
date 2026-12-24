//! Where the worktrees are, and how Cargo gets to what is in them.

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::lab::{Given, Lab};

/// One way to have two worktrees. A cache goes by where things usually are, and people have them everywhere.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    /// Two copies next to each other, and no repository.
    #[default]
    Plain,
    /// The workspace is a folder of a repository, and the second worktree is inside of the first one, where some
    /// programs put them.
    Nested,
    /// The second worktree of a repository is deeper than the first one, with spaces in its path, and the target
    /// directories are not in any of them.
    Far,
    /// The workspace is a folder of a repository, and Cargo hears of it by a link that leads there.
    Linked,
    /// Two copies on another disk, with an old format that only writes whole seconds. The workspace is a folder, and
    /// there is no repository to say of what.
    OldDisk,
}

/// Where a worktree is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The worktree.
    pub root: PathBuf,
    /// The workspace in it, which is where commands run.
    pub workspace: PathBuf,
    /// Where Cargo puts what it builds, with the name that it gives it.
    pub target: PathBuf,
    /// What Cargo has to be told for that.
    pub given: Given,
}

impl Layout {
    /// All that there can be here.
    pub const ALL: &[Self] = {
        const EVERYWHERE: &[Layout] = &[Layout::Plain, Layout::Nested, Layout::Far, Layout::Linked];
        const ON_MACOS: &[Layout] = &[Layout::Plain, Layout::Nested, Layout::Far, Layout::Linked, Layout::OldDisk];
        if cfg!(target_os = "macos") { ON_MACOS } else { EVERYWHERE }
    };

    /// The one of a seed. A few seeds in a row have all of them.
    pub fn of(seed: u64) -> Self {
        let index = usize::try_from(seed % Self::ALL.len() as u64).unwrap_or(0);
        Self::ALL[index]
    }

    /// Its name, as people and reports write it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Nested => "nested",
            Self::Far => "far",
            Self::Linked => "linked",
            Self::OldDisk => "old-disk",
        }
    }

    /// Whether the worktrees are of a repository.
    pub fn has_git(self) -> bool {
        matches!(self, Self::Nested | Self::Far | Self::Linked)
    }

    /// The folder of a worktree where our own workspace is, because there is more in it.
    pub fn folder(self) -> &'static Path {
        Path::new(if matches!(self, Self::Nested | Self::Linked | Self::OldDisk) { "rust" } else { "" })
    }

    /// Where the first worktree goes.
    pub fn first(self, lab: &Lab) -> PathBuf {
        lab.path(if self == Self::OldDisk { DISK } else { "" }).join("one")
    }

    /// Where the second one goes, given where the first one is.
    pub fn second(self, lab: &Lab, first: &Path) -> PathBuf {
        match self {
            Self::Plain | Self::Linked | Self::OldDisk => first.with_file_name("two"),
            Self::Nested => first.join(".claude/worktrees/two"),
            Self::Far => lab.path("far away/from the other/two"),
        }
    }

    /// The link by which Cargo hears of a worktree, if there is one.
    pub fn link(self, lab: &Lab, name: &str) -> Option<PathBuf> {
        (self == Self::Linked).then(|| lab.path("links").join(name))
    }

    /// What there is to know of a worktree with this name that is there, given the folder of its workspace.
    pub fn place(self, lab: &Lab, name: &str, root: &Path, folder: &Path) -> Place {
        let text = |path: PathBuf| path.to_string_lossy().into_owned();
        let workspace = root.join(folder);
        let (mut target, mut given) = (workspace.join("target"), Given::default());
        if self == Self::Far {
            target = lab.path("built").join(name);
            given.env = BTreeMap::from([("CARGO_TARGET_DIR".into(), text(target.clone()))]);
        }
        if let Some(link) = self.link(lab, name) {
            target = link.join(folder).join("target");
            given.arguments = vec!["--manifest-path".into(), text(link.join(folder).join("Cargo.toml"))];
        }
        Place { root: root.into(), workspace, target, given }
    }
}

/// Where the other disk is, if there is one.
pub const DISK: &str = "old disk/files";

impl Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Plain => "two copies next to each other",
            Self::Nested => {
                "the workspace is a folder of a repository, and the second worktree is inside of the first one"
            }
            Self::Far => {
                "the second worktree is deeper than the first one, with spaces in its path, and the target \
                 directories are somewhere else"
            }
            Self::Linked => "the workspace is a folder of a repository, and Cargo hears of it by a link",
            Self::OldDisk => "the workspace is a folder of two copies on another disk, which only writes whole seconds",
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn a_few_seeds_in_a_row_have_every_layout() {
        let count = Layout::ALL.len();
        for first in [0, 7, 202_612_240] {
            let names: BTreeSet<_> = (first..).take(count).map(|seed| Layout::of(seed).name()).collect();
            assert_eq!(names.len(), count);
        }
    }

    #[test]
    fn its_name_is_the_one_that_it_is_written_with() {
        for layout in Layout::ALL {
            assert_eq!(serde_json::to_string(&layout).unwrap(), format!("{:?}", layout.name()));
        }
    }
}
