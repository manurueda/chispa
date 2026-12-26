//! What the directories above a worktree say about builds in it.
//!
//! Cargo and rustup look for their files in every directory above the one where they start, and so do Clippy and some
//! tests. Those that are not above a copy too have to come along, or the copy would be built in another way.

use std::fs;
use std::io;
use std::path::Path;

use toml::Table;

use crate::configurations::first;
use crate::content::Oid;
use crate::error::{there, there_or_far};
use crate::needs::{Needs, Says};
use crate::read::whole;
use crate::{Error, Snapshot};

/// The files that somebody looks for in every directory above. If there are both of a pair, the first one counts.
pub(crate) const NAMES: [&str; 7] =
    [CONFIGS[0], CONFIGS[1], TOOLCHAINS[0], TOOLCHAINS[1], OTHERS[0][0], OTHERS[0][1], OTHERS[1][0]];
const CONFIGS: [&str; 2] = [".cargo/config", ".cargo/config.toml"];
const TOOLCHAINS: [&str; 2] = ["rust-toolchain", "rust-toolchain.toml"];
/// What Clippy goes by, and the variables of whoever asks a library like `dotenvy` for them, as tests do.
const OTHERS: [&[&str]; 2] = [&[".clippy.toml", "clippy.toml"], &[".env"]];

/// A file that is above the source, by the name that it has there and with what it says.
pub(crate) type Along = (&'static str, Vec<u8>);

/// What has to come along for a copy in this directory. It fails if it would mean something else there.
pub(crate) fn above(to: &Snapshot, copy: &Path) -> Result<Vec<Along>, Error> {
    let others = nearest(&only_above(to, copy).collect::<Vec<_>>())?.into_iter().map(|it| it.1);
    Ok(config(to, copy)?.into_iter().chain(toolchain(to, copy)?).chain(others).collect())
}

/// What Clippy and the tests find when they go up through these directories, and in which one. Of each kind they only
/// take the nearest, and what is no file they pass by: some have a folder called `.env`.
pub(crate) fn nearest<'a>(dirs: &[&'a Path]) -> Result<Vec<(&'a Path, Along)>, Error> {
    let places =
        |names: &'static [&'static str]| dirs.iter().flat_map(move |dir| names.iter().map(move |name| (*dir, *name)));
    let read = |(dir, name): (&'a Path, &'static str)| {
        let place = dir.join(name);
        let text = there_or_far(&place, whole(&place));
        text.map(|it| it.map(|text| (dir, (name, text)))).transpose()
    };
    OTHERS.into_iter().filter_map(|names| places(names).find_map(read)).collect()
}

/// The directories above the worktree and not above the copy, the nearest first.
fn only_above<'a>(to: &'a Snapshot, copy: &Path) -> impl Iterator<Item = &'a Path> {
    to.worktree.root().ancestors().skip(1).filter(|it| !copy.starts_with(it))
}

/// The configuration of Cargo from above. Cargo mixes all those that it finds, so one can come along and more cannot.
fn config(to: &Snapshot, copy: &Path) -> Result<Option<Along>, Error> {
    let home = to.worktree.shell().home("CARGO_HOME", ".cargo");
    let mut found = None;
    for dir in only_above(to, copy).filter(|it| Some(it.join(".cargo")) != home) {
        let Some((name, text)) = first(dir, CONFIGS)? else { continue };
        let ours = CONFIGS.iter().find_map(|it| content(to, it));
        let is_same = ours == Some(to.worktree.format.name_bytes(&text));
        let means_the_same = Needs::read(Path::new(name), Says::Configuration, &text).mean_the_same_elsewhere(is_same);
        if found.is_some() || !means_the_same {
            return Err(Error::Outside { from: "Cargo.toml".into(), to: dir.join(name) });
        }
        found = Some((name, text));
    }
    Ok(found)
}

/// What chooses the toolchain, if it is not in the worktree. The nearest directory decides, and in each one, what
/// somebody chose with rustup comes before its file.
fn toolchain(to: &Snapshot, copy: &Path) -> Result<Option<Along>, Error> {
    let settings = to.worktree.shell().home("RUSTUP_HOME", ".rustup").unwrap_or_default().join("settings.toml");
    let chosen = there(&settings, fs::read_to_string(&settings))?;
    let chosen = chosen.and_then(|it| it.parse::<Table>().ok()).unwrap_or_default();
    let chosen = chosen.get("overrides").and_then(|it| it.as_table());
    let chosen = |dir: &Path| {
        let name = chosen?.get(dir.to_str()?)?.as_str()?;
        Some((TOOLCHAINS[1], format!("[toolchain]\nchannel = {name:?}\n").into_bytes()))
    };
    let root = to.worktree.root();
    if let Some(ours) = TOOLCHAINS.into_iter().find(|it| content(to, it).is_some()) {
        let is_ignored = chosen(root).is_some();
        return if is_ignored { Err(Error::Outside { from: ours.into(), to: settings }) } else { Ok(None) };
    }
    if let Some(chosen) = chosen(root) {
        return Ok(Some(chosen));
    }
    for dir in only_above(to, copy) {
        if let Some(found) = chosen(dir).map(Ok).or_else(|| first(dir, TOOLCHAINS).transpose()) {
            return found.map(Some);
        }
    }
    Ok(None)
}

/// The name of what a file of the snapshot says.
fn content(of: &Snapshot, path: &str) -> Option<Oid> {
    let (path, any_case) = (path.as_bytes(), of.worktree.habits.any_case);
    let is_it = |it: &[u8]| it == path || any_case && it.eq_ignore_ascii_case(path);
    of.files.iter().find(|(it, file)| is_it(it) && file.kind.is_there()).map(|it| it.1.content)
}

/// Writes what comes along, and removes what does not any more.
pub(crate) fn bring(copy: &Path, along: &[Along]) -> io::Result<()> {
    for name in NAMES {
        let path = copy.join(name);
        let known = fs::read(&path).ok();
        match along.iter().find(|it| it.0 == name) {
            Some((_, text)) if known.as_ref() == Some(text) => {}
            Some((_, text)) => {
                fs::create_dir_all(path.parent().unwrap_or(copy))?;
                let unfinished = copy.join("unfinished");
                fs::write(&unfinished, text)?;
                fs::rename(unfinished, path)?;
            }
            None if known.is_some() => fs::remove_file(path)?,
            None => {}
        }
    }
    Ok(())
}
