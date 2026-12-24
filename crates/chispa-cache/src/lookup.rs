//! What is known before compiling: what the compiler is told to do, and the libraries that it gets.
//!
//! The first tells which files an earlier compile like this one looked at. Together with those files, the
//! second tells which result it had.

use std::path::Path;

use chispa_store::Digest;

use crate::arguments::{Compile, Reason};
use crate::inputs::Here;
use crate::key::Key;
use crate::libraries;

/// Variables that rustc reads, and does not say so.
pub(crate) const RUSTC_READS: &[&str] = &[
    "IPHONEOS_DEPLOYMENT_TARGET",
    "MACOSX_DEPLOYMENT_TARGET",
    "RUSTC_BOOTSTRAP",
    "RUSTC_FORCE_RUSTC_VERSION",
    "RUSTC_LOG",
    "RUST_TARGET_PATH",
    "TVOS_DEPLOYMENT_TARGET",
    "WATCHOS_DEPLOYMENT_TARGET",
    "XROS_DEPLOYMENT_TARGET",
];

/// Variables with which Cargo describes the package. Macros read them, and rustc does not hear about it.
const MACROS_READ: &[&str] = &[
    "CARGO_BIN_NAME",
    "CARGO_CRATE_NAME",
    "CARGO_MANIFEST_DIR",
    "CARGO_MANIFEST_LINKS",
    "CARGO_MANIFEST_PATH",
    "OUT_DIR",
];

/// What a compiler is told to do with a crate: everything but the libraries and the sources. If it is Clippy, its
/// `opinion` counts too.
pub(crate) fn key(compile: &Compile, compiler: &[Digest], opinion: Option<Digest>, here: &Here) -> Digest {
    let mut key = Key::new("compile");
    let mut add = |what: &str, value: &str| {
        key.add(what, value);
        here.notes.add(what, Digest::of(value.as_bytes()));
    };
    let compiler: Vec<_> = compiler.iter().map(Digest::to_string).collect();
    add("the compiler", &compiler.join(" "));
    if let Some(opinion) = opinion {
        add("the configuration of Clippy", &opinion.to_string());
    }
    // No argument can have a zero inside.
    add("the options", &compile.settings.join("\0"));
    add("the place of the source", &here.roots.neutral(&compile.source));
    // rustc writes where it runs. Cargo tells one place from another by the name, and that can be the one of a link.
    if let Some(place) = here.roots.package_outside() {
        add("the place of the package", place);
    }
    add("whether it is incremental", if compile.incremental.is_some() { "yes" } else { "no" });
    // rustc writes where the code is that a build script generated, and every profile has its own.
    if here.environment.contains_key("OUT_DIR") {
        add("the directory of the profile", &here.roots.written_profile);
    }
    for (name, value) in here.environment {
        let variable = name.as_str();
        if RUSTC_READS.contains(&variable) || MACROS_READ.contains(&variable) || variable.starts_with("CARGO_PKG_") {
            add(&format!("the variable {name}"), &here.roots.neutral(value));
        }
    }
    key.digest()
}

/// The libraries that it has for that, by what is in them.
pub(crate) fn libraries(compile: &Compile, here: &Here) -> Result<Digest, Reason> {
    let neutral = |path: &Path| here.roots.neutral(&path.to_string_lossy());
    let mut key = Key::new("libraries");
    for library in &compile.externs {
        key.add("extern", &library.name);
        if let Some(file) = &library.file {
            let digest =
                here.digests.of(file).map_err(|error| format!("{} cannot be read: {error}", file.display()))?;
            key.add(&neutral(file), &digest.to_string());
            here.notes.add(&format!("the library {}", library.name), digest);
        }
    }
    for folder in &compile.searched {
        let digest = libraries::digest(folder, here.roots, &here.digests)?;
        key.add("searched", &digest.to_string());
        here.notes.add(&format!("the libraries in {}", neutral(folder)), digest);
    }
    Ok(key.digest())
}

/// The same for whoever does not look at the code of the libraries, which are given to it by their metadata.
pub(crate) fn metadata(compile: &Compile, here: &Here) -> Result<Digest, Reason> {
    let neutral = |path: &Path| here.roots.neutral(&path.to_string_lossy());
    let mut key = Key::new("metadata");
    for library in &compile.externs {
        key.add("extern", &library.name);
        if let Some(file) = &library.file {
            let digest = here.digests.of(&libraries::metadata(file));
            let digest = digest.map_err(|error| format!("{} cannot be read: {error}", file.display()))?;
            key.add(&neutral(file), &digest.to_string());
        }
    }
    for folder in &compile.searched {
        key.add("searched", &libraries::digest(folder, here.roots, &here.digests)?.to_string());
    }
    compile.dependencies.iter().for_each(|it| key.add("dependencies", &neutral(it)));
    Ok(key.digest())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::arguments::{Request, parse};
    use crate::notes::Notes;
    use crate::roots::Roots;
    use crate::secret::Secret;
    use crate::shared::Shared;

    const LEAF: &str = "target/debug/build/leaf/2bc67de9803cd479/out/libleaf-2bc67de9803cd479.rmeta";
    const NATIVE: &str = "target/debug/build/z/1bc67de9803cd479/out/libz.a";

    struct Worktree {
        dir: TempDir,
        rest: &'static str,
        variables: Vec<(&'static str, String)>,
        compiler: Digest,
        opinion: Option<Digest>,
    }

    impl Worktree {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            for (file, text) in [(LEAF, "leaf"), (NATIVE, "native")] {
                let file = dir.path().join(file);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            let home = dir.path().join("mid").display().to_string();
            let variables = vec![("CARGO_PKG_VERSION", "1.0.0".into()), ("CARGO_MANIFEST_DIR", home)];
            Self { dir, rest: "", variables, compiler: Digest::of(b"1.100.1"), opinion: None }
        }

        /// What it is told to do, and the libraries that it has.
        fn known(&self) -> [Digest; 2] {
            let at = self.dir.path().display();
            let line = format!(
                "--crate-name mid mid/src/lib.rs --crate-type lib --emit=dep-info,metadata,link --error-format=json \
                 --json=artifacts --out-dir {at}/target/debug/build/mid/09aa0a0ff339e565/out \
                 --extern leaf={at}/{LEAF} -L native={at}/target/debug/build/z/1bc67de9803cd479/out {}",
                self.rest
            );
            let args: Vec<_> = line.split_whitespace().map(str::to_owned).collect();
            let Ok(Request::Compile(compile)) = parse(&args) else { panic!("{line}") };
            let roots = Roots::new(self.dir.path(), &compile, &Shared::default()).unwrap();
            let environment = self.variables.iter().map(|(name, value)| (name.to_string(), value.clone())).collect();
            let secret = Secret::new(self.dir.path().join("secret"));
            let here = Here::new(&roots, &environment, &secret, Notes::default());
            [key(&compile, &[self.compiler], self.opinion, &here), libraries(&compile, &here).unwrap()]
        }
    }

    #[test]
    fn two_worktrees_know_the_same() {
        let mut other = Worktree::new();
        assert_eq!(Worktree::new().known(), other.known());
        // None of this changes what comes out.
        other.rest = "--diagnostic-width=80 -L dependency=/elsewhere";
        other.variables.push(("CARGO_PRIMARY_PACKAGE", "1".into()));
        other.variables.push(("EDITOR", "vi".into()));
        assert_eq!(Worktree::new().known(), other.known());
    }

    #[test]
    fn everything_known_before_compiling_counts() {
        type Change = fn(&mut Worktree);
        let orders: [(&str, Change); 8] = [
            ("the opinion of Clippy", |it| it.opinion = Some(Digest::of(b"pedantic"))),
            ("an option", |it| it.rest = "-Copt-level=3"),
            ("whether it is incremental", |it| it.rest = "-Cincremental=/w/target/debug/incremental"),
            ("the compiler", |it| it.compiler = Digest::of(b"1.100.2")),
            ("the version of the package", |it| it.variables[0].1 = "1.0.1".into()),
            ("where the package is", |it| it.variables[1].1 += "dle"),
            ("the version of macOS", |it| it.variables.push(("MACOSX_DEPLOYMENT_TARGET", "11.0".into()))),
            ("nightly features", |it| it.variables.push(("RUSTC_BOOTSTRAP", "1".into()))),
        ];
        let libraries: [(&str, Change); 3] = [
            ("another library", |it| it.rest = "--extern alloc"),
            ("what is in a library", |it| fs::write(it.dir.path().join(LEAF), "LEAF").unwrap()),
            ("what is in a native library", |it| fs::write(it.dir.path().join(NATIVE), "NATIVE").unwrap()),
        ];
        let usual = Worktree::new().known();
        for (at, changes) in [&orders[..], &libraries[..]].into_iter().enumerate() {
            for (what, change) in changes {
                let mut worktree = Worktree::new();
                change(&mut worktree);
                let known = worktree.known();
                assert_ne!(known[at], usual[at], "{what}");
                assert_eq!(known[1 - at], usual[1 - at], "{what} has nothing to do with it");
            }
        }
    }
}
