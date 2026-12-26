//! Compiles the library that goes into the programs that we watch. We carry it inside our own program, so that
//! there is only one file to install.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

const ROOM: &str = "the output directory is there to write in";

fn main() {
    println!("cargo::rerun-if-changed=library");
    let variable = |name: &str| env::var(name).unwrap_or_default();
    let library = Path::new(&variable("OUT_DIR")).join("witness");
    // What rustc hears, for a test.
    let told = library.with_extension("told");
    let target = variable("TARGET");
    if target != "aarch64-apple-darwin" {
        // We do not know how to do it there yet, and `Witness::new` says so.
        return [library, told].iter().for_each(|it| fs::write(it, "").expect(ROOM));
    }
    let mut rustc = Command::new(variable("RUSTC"));
    rustc.args(["--crate-name=witness", "--crate-type=cdylib", "--edition=2024", "library/lib.rs", "-Dwarnings"]);
    rustc.args(["-Copt-level=3", "-Cpanic=abort", "-Ccodegen-units=1", "-Cstrip=symbols", "--target", &target, "-o"]);
    rustc.arg(&library);
    // Otherwise its name would be the folder where it was built, and it would be another library in every folder.
    rustc.arg("-Clink-args=-install_name @rpath/witness.dylib");
    if let Ok(linker) = env::var("RUSTC_LINKER") {
        rustc.arg(format!("-Clinker={linker}"));
    }
    // Whoever builds us tells rustc how to go around its faults (.cargo/config.toml), and Cargo only tells what it
    // compiles itself. Nothing else is passed on. The rest is about the programs of whoever builds, and this one goes
    // into those of others: with the runtime of a sanitizer, for example, they would not start.
    rustc.args(variable("CARGO_ENCODED_RUSTFLAGS").split('\x1f').filter(|it| it.starts_with("-Cllvm-args=")));
    fs::write(told, format!("{rustc:?}")).expect(ROOM);
    let status = rustc.status().expect("the compiler that is compiling us is there");
    assert!(status.success(), "library/lib.rs does not compile");
}
