//! `rustdoc` when it tests the documentation of a library: it compiles, links and runs what is written there.
//!
//! What it does that with is the same for every library, so that is part of the name of the run, and nobody writes down
//! each time that the compiler looked at its own files.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use chispa_store::{Digest, Store};
use chispa_witness::Seen;

use crate::arguments::Reason;
use crate::digests::Digests;
use crate::inputs::Environment;
use crate::installed::Eyes;
use crate::key::Key;
use crate::roots::Roots;
use crate::{libraries, linker, toolchain};

/// What it works with.
pub(crate) struct Rustdoc {
    /// Where its toolchain is, by the name that somebody gave it and by its own.
    folders: [PathBuf; 2],
    toolchain: Digest,
    /// It only links if there is something to test.
    linker: Result<Digest, Reason>,
}

impl Rustdoc {
    pub fn of(
        program: &Path,
        args: &[OsString],
        roots: &Roots,
        environment: &Environment,
        store: &Store,
    ) -> Result<Self, Reason> {
        let folder = |program: &Path| program.ancestors().nth(2).map(Path::to_owned);
        let folders = || Some([folder(program)?, folder(&program.canonicalize().ok()?)?]);
        Ok(Self {
            folders: folders().ok_or_else(|| format!("{} is in no toolchain", program.display()))?,
            toolchain: toolchain::of(program, None, store)?.identity,
            linker: links_with(args, roots, environment, store),
        })
    }

    /// The first file of the library, as it is told.
    pub fn root(args: &[OsString]) -> Option<&OsString> {
        args.iter().skip_while(|it| *it != "--test").nth(1)
    }

    pub fn identity(&self) -> Digest {
        let mut key = Key::new("rustdoc");
        key.add("toolchain", &self.toolchain.to_string());
        key.add("linker", &self.linker.as_ref().map_or_else(|_| "unknown".into(), Digest::to_string));
        key.digest()
    }

    /// The rest of what it looked at. It is an error if it has linked with something that we cannot describe.
    pub fn without_itself(&self, mut seen: Seen) -> Result<Seen, Reason> {
        let has_linked = seen.known.iter().any(|it| linker::is_one(it));
        self.linker.as_ref().map(|_| ()).or_else(|why| if has_linked { Err(why.clone()) } else { Ok(()) })?;
        let Seen { files, folders, dated, present, links, absent, all_variables, programs, .. } = &mut seen;
        for paths in [files, folders, dated, present, links, absent, all_variables, programs] {
            paths.retain(|it| !self.folders.iter().any(|folder| it.starts_with(folder)));
        }
        Ok(seen)
    }
}

/// The linker, and the libraries that it finds by itself.
fn links_with(args: &[OsString], roots: &Roots, environment: &Environment, store: &Store) -> Result<Digest, Reason> {
    let mut key = Key::new("links with");
    key.add("linker", &linker::identity(environment, &Eyes::of_ones_own(store))?.identity.to_string());
    let digests = Digests::default();
    for folder in searched(args)? {
        key.add("searched", &libraries::digest(&folder, roots, &digests)?.to_string());
    }
    Ok(key.digest())
}

/// The folders where it looks for libraries that are not Cargo's. Those are seen when somebody opens them.
fn searched(args: &[OsString]) -> Result<Vec<PathBuf>, Reason> {
    let mut args = args.iter().map(|it| it.to_string_lossy());
    let mut folders = Vec::new();
    while let Some(arg) = args.next() {
        if arg.contains("link-arg") || arg.contains("linker") {
            return Err(format!("we do not know what the linker reads with {arg}"));
        }
        let folder = match arg.strip_prefix("-L") {
            Some("") => args.next().unwrap_or_default().into_owned(),
            Some(folder) => folder.into(),
            None => continue,
        };
        match folder.split_once('=') {
            Some(("dependency" | "crate", _)) => {}
            Some(("all" | "framework" | "native", folder)) => folders.push(folder.into()),
            _ => folders.push(folder.into()),
        }
    }
    Ok(folders)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn args(all: &str) -> Vec<OsString> {
        all.split(' ').map(OsString::from).collect()
    }

    #[test]
    fn the_linker_looks_into_some_folders_by_itself() {
        for (all, folders) in [
            ("--test -L dependency=/t/out --extern leaf=/t/libleaf.rlib", ""),
            ("--test -Ldependency=/t/out -L crate=/t/out", ""),
            ("--test -L native=/t/out -L framework=/f -L all=/a", "/t/out /f /a"),
            ("--test -L/t/out -L /x=y", "/t/out /x=y"),
        ] {
            let folders: Vec<_> = folders.split_whitespace().map(PathBuf::from).collect();
            assert_eq!(searched(&args(all)), Ok(folders), "{all}");
        }
        for all in ["--test -C link-args=-lz", "--test -Clinker=mold", "--test -C link-arg=/t/z.o"] {
            assert!(searched(&args(all)).unwrap_err().contains("link"), "{all}");
        }
    }

    #[test]
    fn the_libraries_that_the_linker_finds_count() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("target/debug/build/z-6e94a2ccab7367b4/out");
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("libz.a"), "!<arch>\ncode").unwrap();
        let roots = Roots::of_member(dir.path());
        let tools = dir.path().join("apple");
        linker::testing::tools(&tools);
        let variables = [("PATH", "/usr/bin"), ("DEVELOPER_DIR", tools.to_str().unwrap())];
        let environment = variables.map(|(name, value)| (name.to_owned(), value.to_owned())).into();
        let store = Store::open(&dir.path().join("store")).unwrap();
        let alone = links_with(&args("--test"), &roots, &environment, &store).unwrap();
        let all = args(&format!("--test -L native={}", out.display()));
        let with = || links_with(&all, &roots, &environment, &store).unwrap();
        let before = with();
        assert_ne!(before, alone);
        fs::write(out.join("6e94a2ccab7367b4-z.o"), "the library has it already").unwrap();
        assert_eq!(with(), before);
        fs::write(out.join("libz.a"), "!<arch>\nanother").unwrap();
        assert_ne!(with(), before);
    }

    #[test]
    fn who_does_not_link_needs_no_linker() {
        let rustdoc = |linker| Rustdoc {
            folders: ["/tools/stable".into(), "/tools/1.100.1".into()],
            toolchain: Digest::of(b"tools"),
            linker,
        };
        let seen = |known: &[&str]| Seen {
            files: ["/tools/stable/lib/libstd.rlib".into(), "/w/src/lib.rs".into()].into(),
            programs: ["/tools/1.100.1/bin/rustc".into(), "/usr/bin/true".into()].into(),
            known: known.iter().map(PathBuf::from).collect(),
            ..Seen::default()
        };
        let (known, unknown) = (rustdoc(Ok(Digest::of(b"cc"))), rustdoc(Err("mold".into())));
        assert_ne!(known.identity(), unknown.identity());
        let rest = known.without_itself(seen(&["/usr/bin/cc"])).unwrap();
        assert_eq!(rest.files, ["/w/src/lib.rs".into()].into());
        assert_eq!(rest.programs, ["/usr/bin/true".into()].into());
        assert!(unknown.without_itself(seen(&["/bin/cat"])).is_ok());
        assert_eq!(unknown.without_itself(seen(&["/usr/bin/cc"])).unwrap_err(), "mold");
    }
}
