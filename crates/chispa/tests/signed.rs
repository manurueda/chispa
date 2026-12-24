//! The program as it is in a release: signed in the way that Apple asks for. macOS treats it with more care then.
#![cfg(target_os = "macos")]

use std::fs;
use std::path::Path;
use std::process::Command;

/// Runs a tool, and returns what it says.
fn run(tool: &mut Command) -> String {
    let done = tool.output().unwrap();
    assert!(done.status.success(), "{tool:?}: {}", String::from_utf8_lossy(&done.stderr));
    String::from_utf8(done.stdout).unwrap()
}

/// Cargo puts the libraries of a toolchain and of the workspace in it, and starts us in the place of rustc and of each
/// test. A program signed without more than that does not get to see it, and neither does what it starts.
#[test]
fn what_we_start_knows_where_its_libraries_are() {
    const VARIABLE: &str = "DYLD_FALLBACK_LIBRARY_PATH";
    let dir = tempfile::tempdir().unwrap();
    let (source, compiler, signed) = (dir.path().join("a.rs"), dir.path().join("rustc"), dir.path().join("chispa"));
    fs::write(&source, format!("fn main() {{ print!(\"{{:?}}\", std::env::var(\"{VARIABLE}\")) }}")).unwrap();
    run(Command::new("rustc").arg(&source).arg("-o").arg(&compiler));

    fs::copy(env!("CARGO_BIN_EXE_chispa"), &signed).unwrap();
    let allowed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/release.entitlements");
    let mut sign = Command::new("codesign");
    run(sign.args(["--force", "--sign", "-", "--options", "runtime", "--entitlements"]).arg(allowed).arg(&signed));
    let says = run(Command::new(signed).arg(compiler).env("CHISPA_CACHE", "off").env(VARIABLE, "/some/where"));
    assert_eq!(says, "Ok(\"/some/where\")");
}
