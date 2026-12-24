//! Compiles the library that goes into the programs that we watch. We carry it inside our own program, so that
//! there is only one file to install.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

fn main() {
    println!("cargo::rerun-if-changed=library");
    let variable = |name: &str| env::var(name).unwrap_or_default();
    let library = Path::new(&variable("OUT_DIR")).join("witness");
    let target = variable("TARGET");
    if target != "aarch64-apple-darwin" {
        // We do not know how to do it there yet, and `Witness::new` says so.
        return fs::write(library, "").expect("the output directory is there to write in");
    }
    let mut rustc = Command::new(variable("RUSTC"));
    rustc.args(["--crate-name=witness", "--crate-type=cdylib", "--edition=2024", "library/lib.rs", "-Dwarnings"]);
    rustc.args(["-Copt-level=3", "-Cpanic=abort", "-Ccodegen-units=1", "-Cstrip=symbols", "--target", &target, "-o"]);
    rustc.arg(&library);
    if let Ok(linker) = env::var("RUSTC_LINKER") {
        rustc.arg(format!("-Clinker={linker}"));
    }
    let status = rustc.status().expect("the compiler that is compiling us is there");
    assert!(status.success(), "library/lib.rs does not compile");
}
