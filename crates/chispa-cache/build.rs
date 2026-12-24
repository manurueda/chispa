//! Compiles what we carry inside our program, so that there is only one file to install: the library that sees what build
//! scripts do, and the program that lies in the place of one.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

fn main() {
    compile("watcher", "watcher/lib.rs", &["--crate-type=cdylib"]);
    compile("stand-in", "stand-in/main.rs", &["--crate-type=bin"]);
}

/// Compiles one of our sources, for the machines that it knows. For any other there is an empty file, which says so.
fn compile(name: &str, source: &str, options: &[&str]) {
    println!("cargo::rerun-if-changed={}", Path::new(source).parent().expect("each one has its folder").display());
    let variable = |name: &str| env::var(name).unwrap_or_default();
    let output = Path::new(&variable("OUT_DIR")).join(name);
    let target = variable("TARGET");
    if target != "aarch64-apple-darwin" {
        return fs::write(output, "").expect("the output directory is there to write in");
    }
    let mut rustc = Command::new(variable("RUSTC"));
    rustc.arg(source).args(options).args(["--crate-name", &name.replace('-', "_"), "--target", &target]);
    rustc
        .args(["--edition=2024", "-Dwarnings", "-Copt-level=s", "-Cpanic=abort", "-Cstrip=symbols", "-o"])
        .arg(&output);
    if let Ok(linker) = env::var("RUSTC_LINKER") {
        rustc.arg(format!("-Clinker={linker}"));
    }
    let status = rustc.status().expect("the compiler that is compiling us is there");
    assert!(status.success(), "{source} does not compile");
}
