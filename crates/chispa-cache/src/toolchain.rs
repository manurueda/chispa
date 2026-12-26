//! Which compiler it is, told by its files and not by the version that it says.
//!
//! A nightly can change under the same path, and two toolchains can say the same version. So we read all
//! of it: the compiler, the libraries it loads and the standard library of the target. That takes a
//! moment, once. Then we write down the stamp of every file, and only look whether they are the same.
//! Clippy and rustdoc load the same libraries, and nobody reads those again for them.

use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

use chispa_store::{Digest, Store};
use chispa_toolchain::loaded;
use serde::{Deserialize, Serialize};

use crate::arguments::Reason;
use crate::inputs::Environment;
use crate::key::Key;
use crate::stamp::Stamp;

/// The oldest version that the tests run with (`tests/older.rs`): 78 is 1.78. With one from before, it is as if we were
/// not here. Until 1.77 each macro has the directory of its source inside, so there would be little to share, and until
/// 1.75 rustc does not say what its messages are.
pub const OLDEST: u32 = 78;

/// The newest version of Rust for which somebody has looked at our lists: 101 is 1.101. With a newer one nothing is
/// shared, because an option may mean something else there, or the compiler may read one variable more, and nothing
/// would tell us. `docs/new-rust.md` says how to look.
pub const NEWEST: u32 = 101;

/// What we say of a compiler that is not where a toolchain has it.
const NONE: &str = "is no toolchain";

/// The variable with the folders where rustc looks for a target that it does not know by itself.
const TARGETS: &str = "RUST_TARGET_PATH";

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

/// Where we write down what we know. With another text, whoever has a list with fewer files reads the toolchain again.
fn name(rustc: &Path, target: Option<&str>) -> Digest {
    let mut key = Key::new("toolchain, what it loads, what it says of its target and where that is");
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

/// Makes sure that everything about a target is in the toolchain. With that variable, what `mine` is can be in a file
/// `mine.json` of the person. rustc does not say that it has read one, and only it knows which targets need none.
pub(crate) fn has(target: Option<&str>, environment: &Environment) -> Result<(), Reason> {
    match target.filter(|_| environment.contains_key(TARGETS)) {
        Some(target) => Err(format!("{TARGETS} may have a file that says what {target} is")),
        None => Ok(()),
    }
}

impl Toolchain {
    /// Makes sure that it can write in this folder, and link there if somebody wants that.
    ///
    /// LLVM writes a file with another name first. It makes that one up out of the whole path, with another letter for
    /// each `%` in it. So does LLD, which rustc uses on some Linux, and until 1.81 so did rustc with each library. In a
    /// folder with a `%` Cargo fails then, and nobody may hear that all is well because somebody has made the same in
    /// another one.
    pub fn writes_in(&self, folder: &Path, links: bool) -> Result<(), Reason> {
        let is_llvm = self.version <= 81 || links && self.host.contains("-linux-");
        if is_llvm && folder.as_os_str().as_bytes().contains(&b'%') {
            return Err(format!("LLVM may not find {}, because it has a %", folder.display()));
        }
        Ok(())
    }
}

/// Where a toolchain has the libraries that it links with. All that is there is part of its identity.
pub(crate) fn folders(rustc: &Path, target: Option<&str>, host: &str) -> Vec<PathBuf> {
    let rustc = fs::canonicalize(rustc).unwrap_or_default();
    let libraries = rustc.ancestors().nth(2).map(|it| it.join("lib"));
    libraries.into_iter().flat_map(|it| [it.join("rustlib").join(target.unwrap_or(host)).join("lib"), it]).collect()
}

/// What we wrote down about it, or what we write down now.
fn known(rustc: &Path, target: Option<&str>, store: &Store) -> Result<Toolchain, Reason> {
    let name = name(rustc, target);
    if let Some(known) = store.records::<Known>(&name).into_iter().find(Known::is_still_true) {
        return Ok(known.toolchain);
    }
    let known = read(rustc, target, store);
    let known = known.map_err(|error| format!("{} {NONE}: {error}", rustc.display()))?;
    if !known.is_still_true() {
        return Err("the toolchain is being updated".into());
    }
    // Without this it would only be slower.
    let _ = store.record(&name, &known, &[]);
    Ok(known.toolchain)
}

/// Whether that is why something is for nobody else. Then it is so with everything that this compiler makes.
pub fn is_no_toolchain(unshared: &str) -> bool {
    unshared.contains(NONE)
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
    if !targets.is_dir() {
        // Nobody writes this down, so it is found out for every crate, and to ask would take longer.
        return Err(io::Error::other(format!("there is no {}", targets.display())));
    }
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
    // It says nothing of this compiler. But after a change there, somebody has to look again what it loads.
    let list = Path::new(loaded::LIST);
    if list.exists() {
        stamp(list)?;
    }
    for folder in sources.iter().take_while(|it| it.is_dir()) {
        stamp(folder)?;
        key.add("sources", &folder.to_string_lossy());
    }
    let mut files = vec![rustc.clone()];
    files.extend(Some(root.join("bin/rustc")).filter(|it| it.exists()));
    files.extend(loaded::by(&rustc, &libraries)?);
    let of_target = targets.join(target.unwrap_or(&host));
    let of_host = targets.join(&host);
    for (folder, is_needed) in [
        (libraries, true),
        (of_target.join("lib"), true),
        // If rustc does not know the target by itself, there is a file here that says what it is.
        (of_target, true),
        // Somebody may add the ones that are missing.
        (of_host.clone(), false),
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

/// The kind of machine that the compiler runs on, its version, and whether it is a stable one. It is the only thing
/// that we have to ask it. What we write down is for everybody, so nobody can have it say another version.
fn ask(rustc: &Path) -> io::Result<(String, u32, bool)> {
    let said = Command::new(rustc).arg("-vV").env_remove("RUSTC_OVERRIDE_VERSION_STRING").output()?;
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
pub(crate) mod testing {
    use chispa_process::write_script;

    use super::*;

    /// Leaves in a folder a compiler that only says who it is. `more` is what else it does each time.
    pub fn compiler(folder: &Path, more: &str) -> PathBuf {
        let says = format!("#!/bin/sh\n{more}\necho host: mine\necho release: 1.100.1\n");
        for (file, text) in [("bin/rustc", &*says), ("lib/rustlib/mine/lib/libstd.rlib", "a library")] {
            let file = folder.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            write_script(&file, text).unwrap();
        }
        folder.join("bin/rustc")
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::thread::sleep;
    use std::time::Duration;

    use chispa_process::write_script;
    use tempfile::TempDir;

    use super::*;

    /// A compiler that says who it is, and starts something that comes from another file.
    const SAYS: &str = "#include <stdio.h>\nint more(void);\n\
         int main(void) { puts(\"host: mine\\nrelease: 1.100.1\"); return more(); }\n";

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
            write_script(&path, text).unwrap();
        }

        /// Makes a program or a library.
        fn link(&self, file: &str, code: &str, more: &[&str]) {
            let source = self.dir.path().join("source.c");
            fs::write(&source, code).unwrap();
            let mut cc = Command::new("cc");
            cc.arg(source).args(more).arg("-o").arg(self.dir.path().join(file));
            assert!(cc.status().unwrap().success(), "{file}");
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
    fn llvm_finds_no_folder_with_a_percent_sign() {
        let writes = |version, host: &str, links, folder: &str| {
            let toolchain = Toolchain { identity: Digest::of(b""), host: host.into(), version, is_stable: true };
            toolchain.writes_in(Path::new(folder), links).is_ok()
        };
        let [mac, linux] = ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"];
        for (version, host, links, expected) in
            [(81, mac, false, false), (82, mac, true, true), (82, linux, false, true), (82, linux, true, false)]
        {
            assert_eq!(writes(version, host, links, "/w/a%20b/target"), expected, "1.{version}, {host}, {links}");
            assert!(writes(version, host, links, "/w/a, b/target"), "1.{version}, {host}, {links}");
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
            ("lib/rustlib/mine/bin/gcc-ld/ld64.lld", "one more"),
            ("lib/rustlib/mine/codegen-backends/librustc_codegen_gcc.dylib", "one more"),
        ] {
            let desk = Desk::new();
            let before = desk.identity("nightly", None);
            assert_eq!(desk.identity("nightly", None), before);
            desk.write("nightly", file, text);
            assert_ne!(desk.identity("nightly", None), before, "{file}");
        }
    }

    /// Homebrew and the distributions of Linux have one LLVM for all who want it, and update it without the compiler.
    #[test]
    fn a_library_from_elsewhere_is_a_part_of_the_toolchain() {
        const LLVM: &str = "opt/llvm/libLLVM.dylib";
        let desk = Desk::new();
        let path = |name: &str| desk.dir.path().join(name);
        let make = |code: u8| desk.link(LLVM, &format!("int more(void) {{ return {code}; }}\n"), &["-shared", "-fPIC"]);
        // Everybody looks for it where a link leads to the newest one.
        let choose = |version: &str| {
            let _ = fs::remove_file(path("opt/llvm"));
            symlink(path(version), path("opt/llvm")).unwrap();
        };
        ["opt", "one", "two"].iter().for_each(|it| fs::create_dir(path(it)).unwrap());
        for (version, code) in [("two", 2), ("one", 1)] {
            choose(version);
            make(code);
        }
        desk.link("nightly/bin/rustc", SAYS, &[path(LLVM).to_str().unwrap()]);

        let one = desk.identity("nightly", None);
        assert_eq!(desk.identity("nightly", None), one);
        choose("two");
        let two = desk.identity("nightly", None);
        assert_ne!(two, one, "the link leads to a newer one");
        choose("one");
        assert_eq!(desk.identity("nightly", None), one);
        make(3);
        let three = desk.identity("nightly", None);
        assert!(three != one && three != two, "another one is in its place");
        fs::remove_file(path(LLVM)).unwrap();
        assert!(of(&desk.path("nightly", "bin/rustc"), None, &desk.store).is_err());
    }

    /// No test can change that file, so this only says that somebody looks at it.
    #[test]
    fn if_linux_may_find_another_library_by_the_same_name_somebody_looks_again() {
        let desk = Desk::new();
        let known = read(&desk.path("nightly", "bin/rustc"), None, &desk.store).unwrap();
        let list = Path::new(loaded::LIST);
        assert_eq!(known.stamps.iter().any(|it| it.0 == list), list.exists());
    }

    #[test]
    fn nothing_is_shared_if_nobody_can_tell_what_it_loads() {
        let desk = Desk::new();
        let more = "int more(void) { return 0; }\n";
        if cfg!(target_os = "macos") {
            // The system looks for it from where the program is.
            let name = ["-dynamiclib", "-install_name", "@executable_path/libmore.dylib"];
            desk.link("nightly/bin/libmore.dylib", more, &name);
            desk.link("nightly/bin/rustc", SAYS, &[desk.path("nightly", "bin/libmore.dylib").to_str().unwrap()]);
        } else {
            desk.link("nightly/bin/rustc", &format!("{SAYS}{more}"), &["-static"]);
        }
        let why = of(&desk.path("nightly", "bin/rustc"), None, &desk.store).unwrap_err();
        assert!(why.contains("we cannot tell what it loads: "), "{why}");
    }

    /// `rustdoc` starts the compiler to test the documentation.
    #[test]
    fn another_program_of_a_toolchain_counts_together_with_its_compiler() {
        let desk = Desk::new();
        let says = "#!/bin/sh\necho host: mine\necho release: 1.100.1\n";
        desk.write("nightly", "bin/rustdoc", says);
        let identity = || of(&desk.path("nightly", "bin/rustdoc"), None, &desk.store).unwrap().identity;
        for file in ["bin/rustdoc", "bin/rustc"] {
            let before = identity();
            desk.write("nightly", file, &format!("{says}# A newer one.\n"));
            assert_ne!(identity(), before, "{file}");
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
        for (version, patch) in [(OLDEST, "0"), (100, "7"), (NEWEST, "0-nightly")] {
            assert_eq!(of(&format!("release: 1.{version}.{patch}")), Ok(version));
        }
        for (version, patch) in [(OLDEST - 1, "2"), (NEWEST + 1, "0-beta.1")] {
            let why = format!("this is Rust 1.{version}, and we know those from 1.{OLDEST} to 1.{NEWEST}");
            assert_eq!(of(&format!("release: 1.{version}.{patch}")), Err(why));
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
    fn what_a_toolchain_says_of_a_target_counts() {
        let desk = Desk::new();
        let mut seen = vec![desk.identity("nightly", Some("other"))];
        for says in ["{}", "{\"cpu\": \"generic\"}"] {
            desk.write("nightly", "lib/rustlib/other/target.json", says);
            let found = desk.identity("nightly", Some("other"));
            assert!(!seen.contains(&found), "{says}");
            seen.push(found);
            sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_target_can_be_a_file_of_the_person() {
        let has = |target, variable: &str| {
            has(target, &Environment::from([(variable.to_owned(), "/w/targets".to_owned())])).is_ok()
        };
        assert!(has(None, TARGETS) && has(Some("mine"), "HOME"));
        assert!(!has(Some("mine"), TARGETS));
    }

    #[test]
    fn having_the_sources_of_the_library_changes_what_rustc_writes() {
        let desk = Desk::new();
        let mut seen = vec![desk.identity("nightly", None)];
        // Half of them may be there already.
        for folder in ["src", "src/rust", "src/rust/library"] {
            fs::create_dir(desk.path("nightly", "lib/rustlib").join(folder)).unwrap();
            let found = desk.identity("nightly", None);
            assert!(!seen.contains(&found), "{folder}");
            seen.push(found);
            sleep(Duration::from_millis(20));
        }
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
    fn what_is_not_a_toolchain_has_no_identity_and_nobody_asks_it() {
        let desk = Desk::new();
        let asked = desk.path("rustup", "asked");
        desk.write("rustup", "bin/rustc", &format!("#!/bin/sh\necho > '{}'\necho host: mine\n", asked.display()));
        let why = |name: &str| of(&desk.path(name, "bin/rustc"), None, &desk.store).unwrap_err();
        assert!(why("rustup").contains("rustup/bin/rustc is no toolchain: there is no "), "{}", why("rustup"));
        assert!(!asked.exists());
        assert!(why("nothing").contains("nothing/bin/rustc is no toolchain: "), "{}", why("nothing"));
        assert!(is_no_toolchain(&why("rustup")) && !is_no_toolchain("it reads the time"));
    }
}
