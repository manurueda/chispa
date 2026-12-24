//! Sees what a build script does while it runs, which is more than what macros do (`script`).
//!
//! A small library goes into it and writes down which files, folders and variables it asks for, where it writes and which
//! programs it starts (`watcher/lib.rs`). Today we only have it for Macs with Apple processors.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_store::Digest;

use crate::beside;
use crate::inputs::Environment;

/// The library, or nothing if we were compiled for another kind of machine.
const LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/watcher"));
/// The programs that can load it.
const HOST: &str = "aarch64-apple-darwin";

/// The variable that tells it where to write. It has the same name there.
const LOG_VARIABLE: &str = "CHISPA_WATCHER_LOG";
const INSERTED: &str = "DYLD_INSERT_LIBRARIES";

/// What it writes first.
pub(crate) const WATCHING: &[u8] = b"w1\0";

/// A way to look into one run of a script.
pub(crate) struct Watcher {
    pub library: PathBuf,
    log: PathBuf,
}

/// What macros or a script looked at, each thing once, and what else we saw.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Seen {
    pub files: BTreeSet<String>,
    pub folders: BTreeSet<String>,
    /// What they only asked whether it was there.
    pub present: BTreeSet<String>,
    /// What they asked how long it was, or who can use it. Most of them only want to know whether it is there.
    pub sizes: BTreeSet<String>,
    /// What they asked where it leads.
    pub links: BTreeSet<String>,
    pub absent: BTreeSet<String>,
    pub variables: BTreeSet<String>,
    /// The libraries that the compiler itself opened. Nothing if nobody was watching.
    pub opened: Option<BTreeSet<String>>,
}

/// Whether a library of ours can go into a program that runs on `host`. Somebody may have another one for it.
pub(crate) fn can_look_into(host: &str, environment: &Environment) -> bool {
    host == HOST && !environment.contains_key(INSERTED)
}

impl Watcher {
    /// Prepares to look into a program that runs on `host`. `folder` is where the library stays, and `log` is a file for
    /// this time alone. Nothing if it cannot be done here.
    pub fn new(folder: &Path, log: PathBuf, host: &str, environment: &Environment) -> Option<Self> {
        // A colon would separate two libraries.
        if LIBRARY.is_empty() || folder.to_str()?.contains(':') || !can_look_into(host, environment) {
            return None;
        }
        let library = folder.join(format!("watcher-{}.dylib", &Digest::of(LIBRARY).to_string()[..16]));
        // A script that finds a damaged library does not start, or it dies when it has already said something to Cargo.
        if !fs::read(&library).is_ok_and(|it| it == LIBRARY) {
            write_whole(&library).ok()?;
        }
        Some(Self { library, log })
    }

    /// Makes a program take the library in when it starts.
    pub fn enter(&self, program: &mut Command) -> io::Result<()> {
        beside::create(&self.log)?;
        program.env(INSERTED, &self.library).env(LOG_VARIABLE, &self.log);
        Ok(())
    }

    /// The whole log, once the program is over.
    pub fn take_log(&self) -> Vec<u8> {
        let log = fs::read(&self.log).unwrap_or_default();
        let _ = fs::remove_file(&self.log);
        if !log.starts_with(WATCHING) {
            // It may be damaged, and the next one writes it again.
            let _ = fs::remove_file(&self.library);
        }
        log
    }
}

/// Writes the library where nobody sees half of it.
fn write_whole(library: &Path) -> io::Result<()> {
    let unfinished = library.with_extension(std::process::id().to_string());
    let mut file = File::options().write(true).create(true).truncate(true).mode(0o600).open(&unfinished)?;
    file.write_all(LIBRARY)?;
    fs::rename(unfinished, library)
}

impl Seen {
    /// Adds what a line of a log says that somebody looked at. False if it says something else.
    pub fn add(&mut self, event: &str, what: &str) -> bool {
        let list = match event {
            "r" => &mut self.files,
            "l" => &mut self.folders,
            "e" => &mut self.present,
            "f" => &mut self.links,
            "a" => &mut self.absent,
            "v" => &mut self.variables,
            _ => return false,
        };
        // No path is empty, so nobody finds anything there.
        if !what.is_empty() {
            list.insert(what.into());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_does_not_go_where_it_cannot_work() {
        let dir = tempfile::tempdir().unwrap();
        let watcher = |folder: &Path, host: &str, variables: &[(&str, &str)]| {
            let environment = variables.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
            Watcher::new(folder, dir.path().join("log"), host, &environment)
        };
        assert!(watcher(dir.path(), HOST, &[(INSERTED, "/other.dylib")]).is_none());
        assert!(watcher(dir.path(), "x86_64-apple-darwin", &[]).is_none());
        assert!(watcher(&dir.path().join("a:b"), HOST, &[]).is_none());
        assert_eq!(watcher(dir.path(), HOST, &[]).is_some(), !LIBRARY.is_empty());
    }

    /// The system kills a script when it gets to the damage. If Cargo has heard something from it by then, the build fails.
    #[test]
    fn a_damaged_library_goes_into_nobody() {
        let (dir, environment) = (tempfile::tempdir().unwrap(), Environment::new());
        let library = || Watcher::new(dir.path(), dir.path().join("log"), HOST, &environment).map(|it| it.library);
        let Some(path) = library() else { return assert!(LIBRARY.is_empty()) };
        let mut damaged = LIBRARY.to_vec();
        damaged[LIBRARY.len() / 2] ^= 1;
        fs::write(&path, damaged).unwrap();
        assert!(library() == Some(path.clone()) && fs::read(path).unwrap() == LIBRARY);
    }

    /// Cargo tells only itself what is in that file, and this goes into the programs of others.
    #[test]
    fn rustc_goes_around_its_faults_here_too() {
        let file = include_str!("../../../.cargo/config.toml");
        let flags = file.split_once("rustflags = [").unwrap().1.split_once(']').unwrap().0;
        let mut flags = flags.split('"').skip(1).step_by(2);
        let told = [
            include_str!(concat!(env!("OUT_DIR"), "/watcher.told")),
            include_str!(concat!(env!("OUT_DIR"), "/stand-in.told")),
        ];
        assert!(LIBRARY.is_empty() || flags.all(|flag| told.iter().all(|it| it.contains(flag))), "{told:?}");
    }
}
