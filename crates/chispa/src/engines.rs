//! Who can answer on this machine.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chispa_engine::{Cargo, Engine, External, Past, Quick, Rustc};

use crate::links::Ourselves;

/// Name of the engine whose answers are final.
pub const STOCK: &str = "stock";

/// Where to look for engines.
pub struct Places<'a> {
    /// A list of directories, like the variable `PATH`.
    pub path: &'a OsStr,
    /// Where rustup keeps its toolchains.
    pub rustup: &'a Path,
    /// The home of the person.
    pub home: &'a Path,
    /// This same program, which helps [`Quick`].
    pub ourselves: &'a Path,
    /// Somebody who knows what stock rustc says of itself, if there is anybody.
    pub rustc: Option<Arc<Rustc>>,
    /// Who remembers for [`Quick`] what test programs said.
    pub past: Arc<dyn Past>,
}

/// The engines that can be asked by name. `stock` and `quick` are always there. A program called
/// `chispa-engine-NAME` in the `PATH` adds another one, so anybody can add an engine without changing Chispa.
pub struct Engines(Vec<(String, Box<dyn Engine>)>);

impl Engines {
    /// Looks for them. The first one of each name wins, as in a shell, and nobody replaces ours.
    pub fn find(places: &Places) -> Self {
        let mut all = Self(Vec::new());
        let stock = || places.rustc.iter().cloned().fold(Cargo::stock(), Cargo::knowing);
        all.add(STOCK, || Box::new(stock()));
        all.add(Quick::NAME, || {
            let quick = Quick::new(stock(), places.ourselves.into()).knowing(Arc::clone(&places.past));
            Box::new(quick.linking(Arc::new(Ourselves::new(places.ourselves.into()))))
        });
        for engine in Cargo::installed(places.rustup, places.home) {
            all.add(engine.name(), || Box::new(engine));
        }
        let mut adapters: Vec<(String, PathBuf)> = Vec::new();
        for dir in directories(places.path) {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str().and_then(|it| it.strip_prefix(External::PREFIX)) else { continue };
                if !name.is_empty() && is_program(&entry.path()) {
                    adapters.push((name.into(), entry.path()));
                }
            }
        }
        // It keeps the order of those with the same name.
        adapters.sort_by(|one, other| one.0.cmp(&other.0));
        for (name, adapter) in adapters {
            all.add(&name, || Box::new(External::new(adapter)));
        }
        all
    }

    /// Those of a machine where nobody has installed any, for tests.
    #[cfg(test)]
    pub fn of_nobody() -> Self {
        let nowhere = Path::new("/nowhere");
        let (path, past) = (OsStr::new(""), Arc::new(()));
        Self::find(&Places { path, rustup: nowhere, home: nowhere, ourselves: nowhere, rustc: None, past })
    }

    fn add(&mut self, name: &str, engine: impl FnOnce() -> Box<dyn Engine>) {
        if self.get(name).is_none() {
            self.0.push((name.into(), engine()));
        }
    }

    /// Every name, `stock` first.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|it| it.0.as_str())
    }

    /// The engine with that name, or which ones there are.
    pub fn named(&self, name: &str) -> Result<&dyn Engine, String> {
        self.get(name).ok_or_else(|| {
            let known: Vec<_> = self.names().collect();
            format!("there is no engine called `{name}` here, only {}", known.join(", "))
        })
    }

    /// The engine with that name.
    pub fn get(&self, name: &str) -> Option<&dyn Engine> {
        self.0.iter().find(|it| it.0 == name).map(|it| it.1.as_ref())
    }
}

/// The directories of a list, each of them once. A shell that starts another one often adds the same ones again, and on
/// many systems `/bin` is only another name of `/usr/bin`, where there are thousands of programs.
fn directories(path: &OsStr) -> impl Iterator<Item = PathBuf> {
    let mut seen = HashSet::new();
    let is_new = move |it: &PathBuf| fs::metadata(it).is_ok_and(|it| seen.insert((it.dev(), it.ino())));
    std::env::split_paths(path).filter(|it| it.is_absolute()).filter(is_new)
}

fn is_program(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|it| it.is_file() && it.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use chispa_process::write_script;

    use super::*;

    fn find(path: &OsStr, rustup: &Path) -> Engines {
        let (ourselves, past) = (Path::new("/bin/chispa"), Arc::new(()));
        Engines::find(&Places { path, rustup, home: rustup, ourselves, rustc: None, past })
    }

    /// An adapter that says who it is.
    fn adapter(dir: &Path, name: &str, version: &str, mode: u32) {
        let who = format!(
            r#"{{"describe":{{"engine":"{name}","version":"{version}","checks_borrows":true,"runs_tests":true,"targets":[]}}}}"#
        );
        let path = dir.join(format!("{}{name}", External::PREFIX));
        write_script(&path, &format!("#!/bin/sh\necho '{who}'\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn ours_are_always_there_and_others_can_be_added() {
        let (one, two, rustup) =
            (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        adapter(one.path(), "grace", "first", 0o755);
        adapter(one.path(), "notes", "not a program", 0o644);
        adapter(one.path(), "", "without a name", 0o755);
        adapter(two.path(), "grace", "second", 0o755);
        adapter(two.path(), "ada", "1", 0o755);
        fs::create_dir_all(rustup.path().join("toolchains/ohm")).unwrap();
        fs::write(rustup.path().join("toolchains/ohm/.ohm-version"), "ohm-1\n").unwrap();

        let path = std::env::join_paths([one.path(), Path::new("/nowhere"), two.path()]).unwrap();
        let engines = find(&path, rustup.path());
        assert_eq!(engines.names().collect::<Vec<_>>(), ["stock", "quick", "ohm", "ada", "grace"]);
        assert_eq!(engines.get("grace").unwrap().describe(Path::new("/")).unwrap().version, "first");
        assert!(engines.get("notes").is_none());
        assert_eq!(find(OsStr::new(""), Path::new("/")).names().collect::<Vec<_>>(), ["stock", "quick"]);
    }

    #[test]
    fn nobody_looks_twice_into_the_same_directory() {
        let dir = tempfile::tempdir().unwrap();
        let [one, other, same] = ["one", "other", "same"].map(|it| dir.path().join(it));
        [&one, &other].iter().for_each(|it| fs::create_dir(it).unwrap());
        std::os::unix::fs::symlink("one", &same).unwrap();
        let nowhere = dir.path().join("nowhere");
        let all: [&Path; 6] = [&one, Path::new("here"), &nowhere, &other, &same, &one];
        let path = std::env::join_paths(all).unwrap();
        assert_eq!(directories(&path).collect::<Vec<_>>(), [one, other]);
    }

    #[test]
    fn nobody_can_pose_as_stock() {
        let dir = tempfile::tempdir().unwrap();
        adapter(dir.path(), "stock", "false", 0o755);
        let engines = find(dir.path().as_os_str(), Path::new("/"));
        assert_ne!(engines.get("stock").unwrap().describe(Path::new("/")).unwrap().version, "false");
    }
}
