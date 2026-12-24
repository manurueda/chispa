//! The largest programs that we try: rustdoc, rustc and Cargo. Of all that they start, only the linker is protected.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_witness::{Closed, Known, Witness, read};

const DEPENDENCY: &str = "pub fn one() -> u32 { 1 }";

const SAMPLE: &str = r#"
/// Reads a file while it runs.
///
/// ```
/// assert_eq!(std::fs::read_to_string("data.txt").unwrap(), "data");
/// ```
pub fn two() -> u32 { dependency::one() + 1 }

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct Readme;
"#;

const README: &str = "# Sample\n\n```\nassert_eq!(sample::two(), 2);\n```\n";

/// Runs something and gives what it said.
fn run(program: &mut Command) -> String {
    let output = program.output().unwrap();
    assert!(output.status.success(), "{program:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

/// Makes a package with a library, one dependency and two tests in its documentation.
fn make_package(folder: &Path) {
    for (file, content) in
        [("src/dependency.rs", DEPENDENCY), ("src/lib.rs", SAMPLE), ("README.md", README), ("data.txt", "data")]
    {
        fs::create_dir_all(folder.join(file).parent().unwrap()).unwrap();
        fs::write(folder.join(file), content).unwrap();
    }
    for (name, source) in [("dependency", "src/dependency.rs"), ("sample", "src/lib.rs")] {
        let mut rustc = Command::new("rustc");
        rustc.current_dir(folder).args(["--edition=2024", "--crate-type=rlib", "--out-dir=out", "-Lout"]);
        run(rustc.args(["--extern", "dependency", "--crate-name", name, source]));
    }
}

/// What rustc needs to link, and nobody can look into.
fn linker(program: &Closed) -> Option<Known> {
    ["/usr/bin/cc", "/usr/bin/xcrun"].iter().any(|it| program.program == *it).then(Known::default)
}

fn watch(program: &mut Command, log: &Path) -> String {
    Witness::new(Path::new(env!("CARGO_TARGET_TMPDIR"))).unwrap().enter(program, log).unwrap();
    run(program)
}

/// Cargo starts rustc, the tests and rustdoc.
#[test]
fn the_tests_of_a_package() {
    let place = tempfile::tempdir().unwrap();
    let place = place.path().canonicalize().unwrap();
    let (package, own, log) = (place.join("package"), place.join("own"), place.join("log"));
    make_package(&package);
    fs::write(package.join("Cargo.toml"), "[package]\nname = \"sample\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(package.join("src/lib.rs"), "/// ```\n/// ```\n#[test]\nfn one() {}").unwrap();
    fs::create_dir(&own).unwrap();

    // The other programs of its toolchain are next to it. In the `PATH` there may be scripts that choose one, as with the
    // rustup of Homebrew, and `/bin/bash` is protected.
    let cargo = Path::new(env!("CARGO"));
    let path = format!("{}:{}", cargo.parent().unwrap().display(), std::env::var("PATH").unwrap());
    let mut cargo = Command::new(cargo);
    cargo.current_dir(&package).args(["test", "--offline"]).env("TMPDIR", &own).env("CARGO_HOME", own.join("cargo"));
    cargo.env("PATH", path);
    cargo.env_remove("CARGO_BUILD_TARGET").env("CARGO_TARGET_DIR", package.join("target"));
    assert!(watch(&mut cargo, &log).contains("1 passed"));

    let seen = read(&log, &[own], &linker).unwrap();
    for file in ["Cargo.toml", "src/lib.rs"] {
        assert!(seen.files.contains(&package.join(file)), "{file}: {seen:?}");
    }
    assert!(seen.programs.iter().any(|it| it.ends_with("bin/rustdoc")), "{seen:?}");
    assert_eq!(seen.written, ["Cargo.lock", "target"].map(|it| package.join(it)).into());
}

#[test]
fn the_tests_in_the_documentation() {
    let place = tempfile::tempdir().unwrap();
    let place = place.path().canonicalize().unwrap();
    let (package, own, log) = (place.join("package"), place.join("own"), place.join("log"));
    make_package(&package);
    fs::create_dir(&own).unwrap();
    let toolchain = PathBuf::from(run(Command::new("rustc").args(["--print", "sysroot"])).trim());
    let toolchain = toolchain.canonicalize().unwrap();

    let mut rustdoc = Command::new(toolchain.join("bin/rustdoc"));
    rustdoc.current_dir(&package).env("TMPDIR", &own).args(["--test", "--edition=2024", "--crate-name=sample"]);
    rustdoc.args(["-Lout", "--extern=sample=out/libsample.rlib", "--extern=dependency=out/libdependency.rlib"]);
    rustdoc.arg("src/lib.rs").arg("--test-run-directory").arg(&package);
    assert!(watch(&mut rustdoc, &log).contains("2 passed"));

    let seen = read(&log, &[own], &linker).unwrap();
    for file in ["src/lib.rs", "README.md", "data.txt", "out/libsample.rlib", "out/libdependency.rlib"] {
        assert!(seen.files.contains(&package.join(file)), "{file}: {seen:?}");
    }
    assert!(seen.programs.contains(&toolchain.join("bin/rustc")), "{seen:?}");
    assert!(seen.known.contains(Path::new("/usr/bin/cc")), "{seen:?}");
    assert!(seen.written.is_empty(), "{seen:?}");
    // Both compilers give their variables to what they start, and that is not to look at them.
    assert!(seen.all_variables.is_empty(), "{seen:?}");
}
