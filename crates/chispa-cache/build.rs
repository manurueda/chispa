//! Compiles what we carry inside our program, so that there is only one file to install: the library that sees what
//! build scripts do, and the program that lies in the place of one.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

const ROOM: &str = "the output directory is there to write in";

fn main() {
    // Otherwise its name would be the folder where it was built, and it would be another library in every folder.
    let its_name = "-Clink-args=-install_name @rpath/watcher.dylib";
    compile("watcher", "watcher/lib.rs", &["--crate-type=cdylib", its_name]);
    compile("stand-in", "stand-in/main.rs", &["--crate-type=bin"]);
}

/// Compiles one of our sources, for the machines that it knows. For any other there is an empty file, which says so.
fn compile(name: &str, source: &str, options: &[&str]) {
    println!("cargo::rerun-if-changed={}", Path::new(source).parent().expect("each one has its folder").display());
    let variable = |name: &str| env::var(name).unwrap_or_default();
    let output = Path::new(&variable("OUT_DIR")).join(name);
    // What rustc hears, for a test.
    let told = output.with_extension("told");
    let target = variable("TARGET");
    if target != "aarch64-apple-darwin" {
        return [output, told].iter().for_each(|it| fs::write(it, "").expect(ROOM));
    }
    let mut rustc = Command::new(variable("RUSTC"));
    rustc.arg(source).args(options).args(["--crate-name", &name.replace('-', "_"), "--target", &target]);
    rustc
        .args(["--edition=2024", "-Dwarnings", "-Copt-level=s", "-Cpanic=abort", "-Cstrip=symbols", "-o"])
        .arg(&output);
    if let Ok(linker) = env::var("RUSTC_LINKER") {
        rustc.arg(format!("-Clinker={linker}"));
    }
    // Whoever builds us tells rustc how to go around its faults (.cargo/config.toml), and Cargo only tells what it
    // compiles itself. Nothing else is passed on. The rest is about the programs of whoever builds, and this one goes
    // into those of others: with the runtime of a sanitizer, for example, they would not start.
    rustc.args(variable("CARGO_ENCODED_RUSTFLAGS").split('\x1f').filter(|it| it.starts_with("-Cllvm-args=")));
    fs::write(told, format!("{rustc:?}")).expect(ROOM);
    let status = rustc.status().expect("the compiler that is compiling us is there");
    assert!(status.success(), "{source} does not compile");
}
