//! Who can answer on this machine.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chispa_engine::{Cargo, Engine, External, Past, Quick, Rustc};

/// Name of the engine whose answers are final.
pub const STOCK: &str = "stock";
const PREFIX: &str = "chispa-engine-";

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
            Box::new(Quick::new(stock(), places.ourselves.into()).knowing(Arc::clone(&places.past)))
        });
        for engine in Cargo::installed(places.rustup, places.home) {
            all.add(engine.name(), || Box::new(engine));
        }
        let mut adapters: Vec<(String, PathBuf)> = Vec::new();
        for dir in std::env::split_paths(places.path).filter(|it| it.is_absolute()) {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str().and_then(|it| it.strip_prefix(PREFIX)) else { continue };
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

fn is_program(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|it| it.is_file() && it.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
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
        let path = dir.join(format!("{PREFIX}{name}"));
        fs::write(&path, format!("#!/bin/sh\necho '{who}'\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn ours_are_always_there_and_others_can_be_added() {
        let (one, two, rustup) =
            (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        adapter(one.path(), "blaze", "first", 0o755);
        adapter(one.path(), "notes", "not a program", 0o644);
        adapter(one.path(), "", "without a name", 0o755);
        adapter(two.path(), "blaze", "second", 0o755);
        adapter(two.path(), "ada", "1", 0o755);
        fs::create_dir_all(rustup.path().join("toolchains/ohm")).unwrap();
        fs::write(rustup.path().join("toolchains/ohm/.ohm-version"), "ohm-1\n").unwrap();

        let path = std::env::join_paths([one.path(), Path::new("/nowhere"), two.path()]).unwrap();
        let engines = find(&path, rustup.path());
        assert_eq!(engines.names().collect::<Vec<_>>(), ["stock", "quick", "ohm", "ada", "blaze"]);
        assert_eq!(engines.get("blaze").unwrap().describe(Path::new("/")).unwrap().version, "first");
        assert!(engines.get("notes").is_none());
        assert_eq!(find(OsStr::new(""), Path::new("/")).names().collect::<Vec<_>>(), ["stock", "quick"]);
    }

    #[test]
    fn nobody_can_pose_as_stock() {
        let dir = tempfile::tempdir().unwrap();
        adapter(dir.path(), "stock", "false", 0o755);
        let engines = find(dir.path().as_os_str(), Path::new("/"));
        assert_ne!(engines.get("stock").unwrap().describe(Path::new("/")).unwrap().version, "false");
    }
}
