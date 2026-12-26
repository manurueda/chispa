//! Where the real Cargo builds, as [`chispa_cache::targets`] writes it down for whoever cleans up.

use std::fs;
use std::path::{Path, PathBuf};

use chispa_cache::targets::{Note, notes};

use crate::desk::{Desk, host};

/// The target directories that are written down, and for whom, in order.
fn known(desk: &Desk) -> Vec<[PathBuf; 2]> {
    let notes = notes(&desk.path("home/state")).unwrap();
    let both = |it: Note| [it.target.directory.path, it.target.worktree.unwrap().path];
    let mut known: Vec<_> = notes.into_iter().map(both).collect();
    known.sort_unstable();
    known.dedup();
    known
}

#[test]
fn every_target_directory_is_written_down_with_the_worktrees_that_build_there() {
    let desk = Desk::new();
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let shared = desk.path("shared");
    one.build("build");
    one.build_in(&shared, "build --release");
    two.build_in(&shared, "build");
    let expected = |target: &Path, worktree: &str| [target.to_owned(), desk.path(worktree)];
    let all = [expected(&desk.path("one/target"), "one"), expected(&shared, "one"), expected(&shared, "two")];
    assert_eq!(known(&desk), all);
    // For another machine it has one more folder in there.
    fs::remove_dir_all(desk.path("home/state/targets")).unwrap();
    two.build(&format!("build --target {}", host()));
    assert_eq!(known(&desk), [expected(&desk.path("two/target"), "two")]);
}
