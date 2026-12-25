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
    "RUSTC_OVERRIDE_VERSION_STRING",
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

/// The same for a compiler that starts a linker.
pub(crate) fn with_linker(key: Digest, linker: Digest, here: &Here) -> Digest {
    here.notes.add("the linker", linker);
    let mut linked = Key::new("compile and link");
    linked.add("compile", &key.to_string());
    linked.add("linker", &linker.to_string());
    linked.digest()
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
            // Whoever is linked can get both files of a crate, and then each has its own name.
            let is_second = library.is_metadata() && compile.gets_metadata_apart();
            let what = if is_second { "what is seen of the library" } else { "the library" };
            here.notes.add(&format!("{what} {}", library.name), digest);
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
    use crate::arguments::{Extern, Product, Request, parse};
    use crate::inputs::Environment;
    use crate::notes::Notes;
    use crate::roots::Roots;
    use crate::secret::Secret;
    use crate::shared::Shared;

    const LEAF: &str = "target/debug/build/leaf/2bc67de9803cd479/out/libleaf-2bc67de9803cd479.rmeta";
    const NATIVE: &str = "target/debug/build/z/1bc67de9803cd479/out/libz.a";

    struct Worktree {
        dir: TempDir,
        source: &'static str,
        rest: &'static str,
        variables: Vec<(&'static str, String)>,
        compiler: Digest,
        opinion: Option<Digest>,
    }

    impl Worktree {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            for (file, text) in [(LEAF, "leaf"), (NATIVE, "!<arch>\nnative")] {
                let file = dir.path().join(file);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            let home = dir.path().join("mid").display().to_string();
            let variables = vec![("CARGO_PKG_VERSION", "1.0.0".into()), ("CARGO_MANIFEST_DIR", home)];
            let (source, compiler) = ("mid/src/lib.rs", Digest::of(b"1.100.1"));
            Self { dir, source, rest: "", variables, compiler, opinion: None }
        }

        /// What it is told to do, and the libraries that it has.
        fn known(&self) -> [Digest; 2] {
            let at = self.dir.path().display();
            let line = format!(
                "--crate-name mid {} --crate-type lib --emit=dep-info,metadata,link --error-format=json \
                 --json=artifacts --out-dir {at}/target/debug/build/mid/09aa0a0ff339e565/out \
                 --extern leaf={at}/{LEAF} -L native={at}/target/debug/build/z/1bc67de9803cd479/out {}",
                self.source, self.rest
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
        let orders: [(&str, Change); 10] = [
            ("the opinion of Clippy", |it| it.opinion = Some(Digest::of(b"pedantic"))),
            ("an option", |it| it.rest = "-Copt-level=3"),
            // Whoever gives a crate another first file in its `Cargo.toml` changes nothing else here.
            ("where the source is", |it| it.source = "mid/src/other.rs"),
            ("whether it is incremental", |it| it.rest = "-Cincremental=/w/target/debug/incremental"),
            ("the compiler", |it| it.compiler = Digest::of(b"1.100.2")),
            ("the version of the package", |it| it.variables[0].1 = "1.0.1".into()),
            ("what a variable is called", |it| it.variables[0].0 = "CARGO_PKG_NAME"),
            ("where the package is", |it| it.variables[1].1 += "dle"),
            ("the version of macOS", |it| it.variables.push(("MACOSX_DEPLOYMENT_TARGET", "11.0".into()))),
            ("nightly features", |it| it.variables.push(("RUSTC_BOOTSTRAP", "1".into()))),
        ];
        let libraries: [(&str, Change); 3] = [
            ("another library", |it| it.rest = "--extern alloc"),
            ("what is in a library", |it| fs::write(it.dir.path().join(LEAF), "LEAF").unwrap()),
            ("what is in a native library", |it| fs::write(it.dir.path().join(NATIVE), "!<arch>\nNATIVE").unwrap()),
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

    /// A library that has only a stub of its metadata goes on saying the same when they change.
    #[test]
    fn a_program_that_gets_both_files_of_a_library_depends_on_each_of_them() {
        let dir = tempfile::tempdir().unwrap();
        let files = ["libleaf.rlib", "libleaf.rmeta"].map(|it| dir.path().join(it));
        files.iter().for_each(|it| fs::write(it, "before").unwrap());
        let externs = files.iter().map(|it| Extern { name: "leaf".into(), file: Some(it.clone()) }).collect();
        let out_dir = dir.path().join("target/debug/build/tool/09aa0a0ff339e565/out");
        let compile = Compile { makes: Product::Program, out_dir, externs, ..Compile::default() };
        let (roots, environment) = (Roots::of_member(dir.path()), Environment::default());
        let (secret, notes) = (Secret::new(dir.path().join("secret")), dir.path().join("notes"));
        // What it depends on, and what we would say that has changed since the last time.
        let look = || {
            let here = Here::new(&roots, &environment, &secret, Notes::new(notes.clone()));
            let digest = libraries(&compile, &here).unwrap();
            let changed = here.notes.difference();
            here.notes.save().unwrap();
            (digest, changed)
        };
        let mut before = look().0;
        for (file, what) in files.iter().zip(["the library leaf", "what is seen of the library leaf"]) {
            fs::write(file, "after").unwrap();
            let (now, changed) = look();
            assert_ne!(now, before, "{what}");
            assert_eq!(changed.as_deref(), Some(what));
            before = now;
        }
    }

    /// The code of the libraries is for the linker.
    #[test]
    fn what_a_crate_is_made_from_counts_its_libraries_by_their_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let [code, faces, native] = ["libdeep.rlib", "libdeep.rmeta", "native/libz.a"].map(|it| dir.path().join(it));
        fs::create_dir(dir.path().join("native")).unwrap();
        [&code, &faces, &native].into_iter().for_each(|it| fs::write(it, "!<arch>\nbefore").unwrap());
        let made_from = |name: &str, dependencies: &str| {
            let compile = Compile {
                out_dir: dir.path().join("target/debug/deps"),
                externs: vec![Extern { name: name.into(), file: Some(code.clone()) }],
                searched: vec![dir.path().join("native")],
                dependencies: vec![dir.path().join(dependencies)],
                ..Compile::default()
            };
            let (roots, environment) = (Roots::of_member(dir.path()), Environment::default());
            let secret = Secret::new(dir.path().join("secret"));
            metadata(&compile, &Here::new(&roots, &environment, &secret, Notes::default())).unwrap()
        };
        let usual = made_from("deep", "deps");
        assert_ne!(made_from("other", "deps"), usual, "what the crate calls it");
        assert_ne!(made_from("deep", "elsewhere"), usual, "where the compiler looks for what it uses");
        fs::write(&code, "after").unwrap();
        assert_eq!(made_from("deep", "deps"), usual, "nobody reads that");
        fs::write(&faces, "after").unwrap();
        let with_other_faces = made_from("deep", "deps");
        assert_ne!(with_other_faces, usual);
        fs::write(&native, "!<arch>\nafter").unwrap();
        assert_ne!(made_from("deep", "deps"), with_other_faces);
    }

    /// rustc writes these two places in what it makes. Everything else has the same name wherever they are.
    #[test]
    fn where_a_package_outside_and_generated_code_are_counts() {
        let key = |package: &str, profile: &str, variables: &[&str]| {
            let out = |of: &str| format!("/w/target/{profile}/build/{of}/out");
            let (source, out_dir) = (format!("{package}/src/lib.rs"), out("mid/09aa0a0ff339e565").into());
            let compile = Compile { source, out_dir, ..Compile::default() };
            let roots = Roots::new(Path::new(package), &compile, &Shared::default()).unwrap();
            let generated = out("mid/1bc67de9803cd479");
            let environment = variables.iter().map(|it| (it.to_string(), generated.clone())).collect();
            let secret = Secret::new("/none".into());
            super::key(&compile, &[], None, &Here::new(&roots, &environment, &secret, Notes::default()))
        };
        let usual = key("/libs/mid", "debug", &[]);
        assert_eq!(key("/libs/mid", "release", &[]), usual);
        assert_ne!(key("/old/mid", "debug", &[]), usual);
        assert_ne!(key("/libs/mid", "release", &["OUT_DIR"]), key("/libs/mid", "debug", &["OUT_DIR"]));
    }

    /// The linker goes on to the next one for what is not in the first.
    #[test]
    fn every_folder_where_somebody_looks_for_libraries_counts() {
        let dir = tempfile::tempdir().unwrap();
        let folders = ["one", "two"].map(|it| dir.path().join("target/debug").join(it));
        folders.iter().for_each(|it| fs::create_dir_all(it).unwrap());
        let compile = Compile { searched: folders.to_vec(), ..Compile::default() };
        let (roots, environment) = (Roots::of_member(dir.path()), Environment::default());
        let secret = Secret::new(dir.path().join("secret"));
        let look = || {
            let here = Here::new(&roots, &environment, &secret, Notes::default());
            [libraries(&compile, &here).unwrap(), metadata(&compile, &here).unwrap()]
        };
        for folder in &folders {
            let before = look();
            fs::write(folder.join("libz.a"), "!<arch>\n").unwrap();
            let now = look();
            assert!(now[0] != before[0] && now[1] != before[1], "{}", folder.display());
        }
    }
}
