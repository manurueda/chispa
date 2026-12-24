//! Which compiler it is, told by its files and not by the version that it says.
//!
//! A nightly can change under the same path, and two toolchains can say the same version. So we read all
//! of it: the compiler, the libraries it loads and the standard library of the target. That takes a
//! moment, once. Then we write down the stamp of every file, and only look whether they are the same.
//! Clippy and rustdoc load the same libraries, and nobody reads those again for them.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

use chispa_store::{Digest, Store};
use serde::{Deserialize, Serialize};

use crate::arguments::Reason;
use crate::key::Key;
use crate::stamp::Stamp;

/// The oldest version that the tests run with (`tests/older.rs`): 78 is 1.78. With one from before, it is as if we were
/// not here. Until 1.77 each macro has the directory of its source inside, so there would be little to share, and until
/// 1.75 rustc does not say what its messages are.
pub const OLDEST: u32 = 78;

/// The newest version of Rust for which somebody has looked at our lists: 100 is 1.100. With a newer one nothing is
/// shared, because an option may mean something else there, or the compiler may read one variable more, and nothing
/// would tell us.
pub const NEWEST: u32 = 100;

/// What a compiler is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Toolchain {
    /// The digest of everything in it.
    pub identity: Digest,
    /// The kind of machine that it runs on.
    pub host: String,
    /// Its version of Rust: 96 is 1.96.
    pub version: u32,
    /// It does not take what is not finished of the language.
    pub is_stable: bool,
}

/// What we wrote down about a toolchain.
#[derive(Serialize, Deserialize)]
struct Known {
    toolchain: Toolchain,
    /// Every file and folder that was read.
    stamps: Vec<(PathBuf, Stamp)>,
}

/// What we wrote down about one of its files.
#[derive(Serialize, Deserialize)]
struct Piece {
    stamp: Stamp,
    digest: Digest,
}

/// Where we write down what we know.
fn name(rustc: &Path, target: Option<&str>) -> Digest {
    let mut key = Key::new("toolchain");
    key.add("rustc", &rustc.to_string_lossy());
    key.add("target", target.unwrap_or_default());
    key.digest()
}

/// Finds out what a compiler is, for compiles for one target, or for the machine itself. It can also be another program
/// of the toolchain, such as `rustdoc`.
pub(crate) fn of(rustc: &Path, target: Option<&str>, store: &Store) -> Result<Toolchain, Reason> {
    let toolchain = known(rustc, target, store)?;
    match toolchain.version {
        OLDEST..=NEWEST => Ok(toolchain),
        version => Err(format!("this is Rust 1.{version}, and we know those from 1.{OLDEST} to 1.{NEWEST}")),
    }
}

/// What we wrote down about it, or what we write down now.
fn known(rustc: &Path, target: Option<&str>, store: &Store) -> Result<Toolchain, Reason> {
    let name = name(rustc, target);
    if let Some(known) = store.records::<Known>(&name).into_iter().find(Known::is_still_true) {
        return Ok(known.toolchain);
    }
    let known = read(rustc, target, store);
    let known = known.map_err(|error| format!("{} is no toolchain: {error}", rustc.display()))?;
    if !known.is_still_true() {
        return Err("the toolchain is being updated".into());
    }
    // Without this it would only be slower.
    let _ = store.record(&name, &known, &[]);
    Ok(known.toolchain)
}

impl Known {
    fn is_still_true(&self) -> bool {
        self.stamps.iter().all(|(path, stamp)| Stamp::of(path).is_ok_and(|found| found == *stamp))
    }
}

/// Reads a toolchain. The stamps are from before reading, so that a change in the meantime shows.
fn read(rustc: &Path, target: Option<&str>, store: &Store) -> io::Result<Known> {
    let rustc = fs::canonicalize(rustc)?;
    let root = rustc.ancestors().nth(2).ok_or(io::ErrorKind::NotFound)?;
    let (libraries, targets) = (root.join("lib"), root.join("lib/rustlib"));
    let (host, version, is_stable) = ask(&rustc)?;
    // If the sources of the standard library are here, rustc writes where they are.
    let sources = [targets.join("src"), targets.join("src/rust"), targets.join("src/rust/library")];
    let mut stamps = Vec::new();
    let mut key = Key::new("toolchain files");
    let mut stamp = |path: &Path| -> io::Result<Stamp> {
        let stamp = Stamp::of(path)?;
        stamps.push((path.into(), stamp));
        Ok(stamp)
    };
    stamp(&targets)?;
    for folder in sources.iter().take_while(|it| it.is_dir()) {
        stamp(folder)?;
        key.add("sources", &folder.to_string_lossy());
    }
    let mut files = vec![rustc.clone()];
    files.extend(Some(root.join("bin/rustc")).filter(|it| it.exists()));
    let of_target = targets.join(target.unwrap_or(&host)).join("lib");
    let of_host = targets.join(&host);
    for (folder, is_needed) in [
        (libraries, true),
        (of_target, true),
        (of_host.join("bin"), false),
        (of_host.join("bin/gcc-ld"), false),
        (of_host.join("codegen-backends"), false),
    ] {
        if !is_needed && !folder.exists() {
            continue;
        }
        stamp(&folder)?;
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_file() {
                files.push(path);
            }
        }
    }
    files.sort_unstable();
    files.dedup();
    for file in files {
        let digest = digest(&file, stamp(&file)?, store)?;
        let name = file.strip_prefix(root).unwrap_or(&file);
        key.add(&name.to_string_lossy(), &digest.to_string());
    }
    Ok(Known { toolchain: Toolchain { identity: key.digest(), host, version, is_stable }, stamps })
}

/// What is in a file that has this stamp. If somebody has read it since it changed, for another program or another
/// target, nobody reads it again.
fn digest(file: &Path, stamp: Stamp, store: &Store) -> io::Result<Digest> {
    let mut name = Key::new("file of a toolchain");
    name.add("file", &file.to_string_lossy());
    let name = name.digest();
    if let Some(known) = store.records::<Piece>(&name).into_iter().find(|it| it.stamp == stamp) {
        return Ok(known.digest);
    }
    let digest = Digest::of_file(file)?;
    // If it has changed in the meantime, nobody can say which one that was.
    if Stamp::of(file)? == stamp {
        let _ = store.replace(&name, &Piece { stamp, digest }, &[]);
    }
    Ok(digest)
}

/// The kind of machine that the compiler runs on, its version, and whether it is a stable one. It is the only thing that
/// we have to ask it.
fn ask(rustc: &Path) -> io::Result<(String, u32, bool)> {
    let said = Command::new(rustc).arg("-vV").output()?;
    let said = String::from_utf8_lossy(&said.stdout);
    let after = |start: &str| said.lines().find_map(|line| line.strip_prefix(start));
    let host = after("host: ").ok_or_else(|| io::Error::other("it does not say its host"))?;
    let release = after("release: 1.");
    let version = release.and_then(|it| it.split('.').next()?.parse().ok());
    // The others say what they are after a `-`: `1.101.0-nightly`.
    let is_stable = release.is_some_and(|it| !it.contains('-'));
    Ok((host.to_owned(), version.ok_or_else(|| io::Error::other("it does not say its version"))?, is_stable))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::thread::sleep;
    use std::time::Duration;

    use tempfile::TempDir;

    use super::*;

    /// A store and some toolchains made of small files.
    struct Desk {
        dir: TempDir,
        store: Store,
    }

    impl Desk {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(&dir.path().join("store")).unwrap();
            let desk = Self { dir, store };
            desk.install("nightly", "std 1");
            sleep(Duration::from_millis(20));
            desk
        }

        fn install(&self, name: &str, std: &str) {
            self.write(name, "bin/rustc", "#!/bin/sh\necho binary: rustc\necho host: mine\necho release: 1.100.1\n");
            self.write(name, "lib/librustc_driver-1.dylib", "driver");
            self.write(name, "lib/rustlib/mine/lib/libstd-1.rlib", std);
            self.write(name, "lib/rustlib/mine/bin/rust-lld", "linker");
            self.write(name, "lib/rustlib/other/lib/libstd-1.rlib", "std for another machine");
        }

        fn write(&self, name: &str, file: &str, text: &str) {
            let path = self.path(name, file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }

        fn path(&self, name: &str, file: &str) -> PathBuf {
            self.dir.path().join(name).join(file)
        }

        fn identity(&self, name: &str, target: Option<&str>) -> Digest {
            of(&self.path(name, "bin/rustc"), target, &self.store).unwrap().identity
        }
    }

    #[test]
    fn a_stable_one_only_says_its_numbers() {
        for (release, is_stable) in [("1.100.1", true), ("1.100.0-nightly", false), ("1.100.0-beta.2", false)] {
            let desk = Desk::new();
            desk.write("nightly", "bin/rustc", &format!("#!/bin/sh\necho host: mine\necho release: {release}\n"));
            let found = of(&desk.path("nightly", "bin/rustc"), None, &desk.store).unwrap();
            assert_eq!(found.is_stable, is_stable, "{release}");
        }
    }

    #[test]
    fn an_update_in_the_same_place_is_another_toolchain() {
        for (file, text) in [
            ("lib/rustlib/mine/lib/libstd-1.rlib", "std 2"),
            ("lib/librustc_driver-1.dylib", "DRIVER"),
            ("lib/rustlib/mine/lib/libnew-1.rlib", "one more"),
            ("lib/libLLVM.dylib", "one more"),
            ("lib/rustlib/mine/bin/rust-lld", "LINKER"),
        ] {
            let desk = Desk::new();
            let before = desk.identity("nightly", None);
            assert_eq!(desk.identity("nightly", None), before);
            desk.write("nightly", file, text);
            assert_ne!(desk.identity("nightly", None), before, "{file}");
        }
    }

    #[test]
    fn two_copies_are_one_toolchain() {
        let desk = Desk::new();
        desk.install("stable", "std 1");
        desk.install("beta", "std 2");
        assert_eq!(desk.identity("stable", None), desk.identity("nightly", None));
        assert_eq!(of(&desk.path("stable", "bin/rustc"), None, &desk.store).unwrap().host, "mine");
        assert_ne!(desk.identity("beta", None), desk.identity("nightly", None));
    }

    #[test]
    fn nothing_is_shared_with_one_that_we_do_not_know() {
        let desk = Desk::new();
        let of = |release: &str| {
            desk.write("nightly", "bin/rustc", &format!("#!/bin/sh\necho host: mine\necho {release}\n"));
            sleep(Duration::from_millis(20));
            // The second time it is written down.
            let [first, second] = [(); 2].map(|()| of(&desk.path("nightly", "bin/rustc"), None, &desk.store));
            assert_eq!(first, second);
            first.map(|it| it.version)
        };
        for (release, version) in [("1.78.0", 78), ("1.100.7", 100), ("1.100.0-nightly", 100)] {
            assert_eq!(of(&format!("release: {release}")), Ok(version));
        }
        for (release, version) in [("1.77.2", 77), ("1.101.0-beta.1", 101)] {
            let why = format!("this is Rust 1.{version}, and we know those from 1.78 to 1.100");
            assert_eq!(of(&format!("release: {release}")), Err(why));
        }
        for unknown in ["release: 2.0.0", "release: later", ""] {
            let error = of(unknown).unwrap_err();
            assert!(error.contains("does not say its version"), "{error}");
        }
    }

    #[test]
    fn each_target_has_its_own_library() {
        let desk = Desk::new();
        let (mine, other) = (desk.identity("nightly", None), desk.identity("nightly", Some("other")));
        assert_ne!(mine, other);
        desk.write("nightly", "lib/rustlib/other/lib/libstd-1.rlib", "changed");
        assert_eq!(desk.identity("nightly", None), mine);
        assert_ne!(desk.identity("nightly", Some("other")), other);
        assert!(of(&desk.path("nightly", "bin/rustc"), Some("missing"), &desk.store).is_err());
    }

    #[test]
    fn having_the_sources_of_the_library_changes_what_rustc_writes() {
        let desk = Desk::new();
        let before = desk.identity("nightly", None);
        fs::create_dir_all(desk.path("nightly", "lib/rustlib/src/rust/library")).unwrap();
        assert_ne!(desk.identity("nightly", None), before);
        // Those of a copy are somewhere else, and one of the two may be updated.
        desk.install("stable", "std 1");
        fs::create_dir_all(desk.path("stable", "lib/rustlib/src/rust/library")).unwrap();
        assert_ne!(desk.identity("stable", None), desk.identity("nightly", None));
    }

    #[test]
    fn it_is_read_only_once() {
        let desk = Desk::new();
        desk.identity("nightly", None);
        let rustc = desk.path("nightly", "bin/rustc");
        let mut known: Known = desk.store.records(&name(&rustc, None)).remove(0);
        // Nobody would say this after reading the files.
        known.toolchain.identity = Digest::of(b"something else");
        desk.store.record(&name(&rustc, None), &known, &[]).unwrap();
        assert_eq!(desk.identity("nightly", None), Digest::of(b"something else"));
    }

    #[test]
    fn what_its_programs_share_is_read_only_once() {
        let desk = Desk::new();
        desk.write("nightly", "bin/rustdoc", "#!/bin/sh\necho host: mine\necho release: 1.100.1\n");
        let driver = desk.path("nightly", "lib/librustc_driver-1.dylib");
        let rustc = desk.identity("nightly", None);
        let rustdoc = || of(&desk.path("nightly", "bin/rustdoc"), None, &desk.store).unwrap().identity;
        // Nobody would say this after reading it.
        let mut name = Key::new("file of a toolchain");
        name.add("file", &driver.canonicalize().unwrap().to_string_lossy());
        let known = Piece { stamp: Stamp::of(&driver).unwrap(), digest: Digest::of(b"something else") };
        desk.store.replace(&name.digest(), &known, &[]).unwrap();
        let believed = rustdoc();
        assert_ne!(believed, rustc);
        fs::write(&driver, "DRIVER").unwrap();
        let read = rustdoc();
        fs::write(&driver, "driver").unwrap();
        assert!(read != believed && rustdoc() != believed && rustdoc() != read, "the stamp is another one");
    }

    #[test]
    fn what_is_not_a_toolchain_has_no_identity() {
        let desk = Desk::new();
        desk.write("rustup", "bin/rustc", "#!/bin/sh\necho host: mine\n");
        for wrong in [desk.path("rustup", "bin/rustc"), desk.path("nothing", "bin/rustc")] {
            assert!(of(&wrong, None, &desk.store).is_err());
        }
    }
}
