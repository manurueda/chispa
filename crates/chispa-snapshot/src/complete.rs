//! Whether the files that count are all that the source needs.
//!
//! If it needs something else, a change in that would not change the name, and a copy would not find it.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use crate::Error;
use crate::error::there;
use crate::needs::{Need, Needs, Says};
use crate::paths::plain;
use crate::pattern::Pattern;
use crate::read::whole;
use crate::tools;
use crate::tree::Tree;

/// Fails if something that is needed is there, and it is not one of the files that count. Those that are known not to
/// count are given too.
pub(crate) fn check(root: &Path, tree: &Tree, all: &[Needs], apart: &[&Path]) -> Result<(), Error> {
    let links = all.iter().filter(|it| it.says == Says::Link).map(|it| &*it.from);
    let apart: Vec<_> = apart.iter().copied().chain(links.filter(|it| !tree.has(it))).collect();
    for needs in all {
        for need in &needs.paths {
            // Cargo goes by the letters, and the system by the disk. Which of them it is depends on what it is for.
            if needs.says != Says::Link {
                check_place(root, tree, needs, need, &plain(&need.place))?;
            }
            // Without links both are the same.
            if needs.says == Says::Link || tree.has_links() || goes_back(&need.written) {
                check_place(root, tree, needs, need, &need.place)?;
            }
        }
        check_crates(root, needs, &apart)?;
    }
    check_above(root, all)
}

/// Whether a path goes up after a name. What Git ignores may be a link too.
fn goes_back(path: &Path) -> bool {
    let is_name = |it: &Component| matches!(it, Component::Normal(_));
    path.components().skip_while(|it| !is_name(it)).any(|it| it == Component::ParentDir)
}

fn check_place(root: &Path, tree: &Tree, needs: &Needs, need: &Need, place: &Path) -> Result<(), Error> {
    if tree.has(place) {
        return Ok(());
    }
    let outside = || Err(Error::Outside { from: needs.from.clone(), to: need.written.clone() });
    // In a copy, a whole path would lead back to the original.
    if place.starts_with(root) {
        return outside();
    }
    // What is not there cannot change what a build does. One day it may be, so we always look.
    let whole = root.join(place);
    let Some(real) = there(&whole, fs::canonicalize(&whole))? else { return Ok(()) };
    let is_for_cargo = needs.says != Says::Link || Says::by_name(needs.from.as_os_str().as_bytes()).is_some();
    match real.strip_prefix(root) {
        Ok(_) if place.is_absolute() => outside(),
        Ok(real) if tree.has(real) || !is_for_cargo => Ok(()),
        Ok(real) => Err(does_not_count(needs, real)),
        Err(_) => outside(),
    }
}

fn does_not_count(needs: &Needs, what: &Path) -> Error {
    let reason = format!("{} needs it, and Git ignores it or it is in another repository", needs.from.display());
    Error::CannotName { path: what.into(), reason }
}

/// Cargo takes every directory that matches a pattern for a crate of the workspace.
fn check_crates(root: &Path, needs: &Needs, apart: &[&Path]) -> Result<(), Error> {
    for pattern in &needs.crates {
        let names: Vec<_> = pattern.iter().map(|it| Pattern::read(it.as_bytes())).collect();
        for path in apart {
            let parts: Vec<_> = path.iter().collect();
            let Some((above, below)) = names.split_at_checked(parts.len()) else { continue };
            if above.iter().zip(parts).all(|(name, it)| is_called(it, name.as_ref()))
                && let Some(found) = find_crate(root, path, below, &needs.no_crates)?
            {
                return Err(does_not_count(needs, &found));
            }
        }
    }
    Ok(())
}

/// The first crate in a directory, or in those below it with the names that are left of a pattern.
fn find_crate(
    root: &Path,
    dir: &Path,
    names: &[Option<Pattern>],
    except: &[PathBuf],
) -> Result<Option<PathBuf>, Error> {
    let Some((name, names)) = names.split_first() else {
        let manifest = root.join(dir).join("Cargo.toml");
        let is_there = there(&manifest, fs::metadata(&manifest))?.is_some();
        return Ok((is_there && !except.iter().any(|it| dir.starts_with(it))).then(|| dir.into()));
    };
    let below = tools::names(&root.join(dir))?;
    let below = below.iter().filter_map(|it| it.file_name()).filter(|it| is_called(it, name.as_ref()));
    let mut found = below.map(|it| find_crate(root, &dir.join(it), names, except));
    found.find_map(Result::transpose).transpose()
}

/// Where a pattern is only a name, Cargo asks the disk, and many disks do not mind capital letters.
fn is_called(name: &OsStr, pattern: Option<&Pattern>) -> bool {
    pattern.is_some_and(|it| it.matches(name.as_bytes(), true, true))
}

/// Cargo looks for the workspace of a package in every directory above it, and that does not end at the top of
/// the worktree.
fn check_above(root: &Path, all: &[Needs]) -> Result<(), Error> {
    let manifests = || all.iter().filter(|it| it.says == Says::Manifest);
    let workspaces: Vec<_> = manifests().filter(|it| it.has_workspace).filter_map(|it| it.from.parent()).collect();
    let looks_above = |it: &&Needs| !it.has_workspace && !workspaces.iter().any(|dir| it.from.starts_with(dir));
    let Some(alone) = manifests().find(looks_above) else { return Ok(()) };
    for above in root.ancestors().skip(1).map(|it| it.join("Cargo.toml")) {
        let Some(text) = there(&above, whole(&above))? else { continue };
        if Needs::read(Path::new("Cargo.toml"), Says::Manifest, &text).has_workspace {
            return Err(Error::Outside { from: alone.from.clone(), to: above });
        }
    }
    Ok(())
}
