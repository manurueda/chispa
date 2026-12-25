//! What is wrong with the Rust that compiles us, asked of the compiler itself.
//!
//! What we hand out is optimised, and so are many of the programs whose tests we run. `chispa doctor` says which
//! versions have which fault, and `.cargo/config.toml` has what we do about it.

use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

/// What `faults/jump_threading.rs` says if nobody has broken it.
const RIGHT: &str = "x [4] y [4]\n";

/// Whoever compiles Chispa tells rustc this.
fn our_options() -> Vec<String> {
    let config = include_str!("../../../.cargo/config.toml");
    let options = config.lines().find_map(|it| it.strip_prefix("rustflags = "));
    // A list of texts is the same in JSON.
    serde_json::from_str(options.expect("the options have a line of their own")).unwrap()
}

/// What the program says when it is compiled as in a release, with some options more.
fn says_with(options: &[String]) -> String {
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("program");
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/faults/jump_threading.rs");
    let mut rustc = Command::new(Path::new(env!("CARGO")).with_file_name("rustc"));
    rustc.args(["--edition=2024", "-Copt-level=3", "-Ccodegen-units=1", source, "-o"]).arg(&program);
    let compiled = rustc.args(options).output().unwrap();
    assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
    String::from_utf8(Command::new(program).output().unwrap().stdout).unwrap()
}

#[test]
fn what_we_tell_rustc_keeps_llvm_from_breaking_correct_code() {
    assert_eq!(says_with(&our_options()), RIGHT);
}

/// It never fails, because it is not us who can mend it. But somebody has to notice when a new Rust has done so.
#[test]
fn whether_rust_still_needs_to_be_told() {
    let news = match says_with(&[]) == RIGHT {
        // GitHub shows such a line next to the result.
        true => "::notice title=One fault less::This Rust does not need what .cargo/config.toml tells it any more",
        false => "this Rust still needs what .cargo/config.toml tells it",
    };
    // What a test says with `println!` is only seen if it fails.
    writeln!(io::stdout(), "\n{news}").unwrap();
}
