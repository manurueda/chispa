//! Runs rustc like Cargo does for a debug build.

use std::path::Path;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// An edit at random can make a program that never ends.
const PATIENCE: Duration = Duration::from_secs(3);

/// Options that are not finished, to compare what rustc writes: without the numbers of the lines, in one piece, and
/// with the names that it gives without `RUSTC_BOOTSTRAP`.
const COMPARABLE: [&str; 4] =
    ["-Zlocation-detail=none", "-Ccodegen-units=1", "-Zunstable-options", "-Csymbol-mangling-version=legacy"];

/// Compiles something in a directory. The answer is what rustc says, also if it fails.
pub fn rustc(arguments: &[&str], directory: &Path) -> Result<String, String> {
    run(Command::new("rustc").args(["--edition=2024", "-Awarnings"]).args(arguments), directory)
}

/// The same, so that it can be compared.
pub fn comparable(arguments: &[&str], directory: &Path) -> Result<String, String> {
    let mut command = Command::new("rustc");
    command.args(["--edition=2024", "-Awarnings"]).args(COMPARABLE).args(arguments).env("RUSTC_BOOTSTRAP", "1");
    run(&mut command, directory)
}

/// The same, with the place of everything: in what rustc says, and for debuggers in what it writes.
pub fn placed(arguments: &[&str], directory: &Path) -> Result<String, String> {
    let home = format!("--remap-path-prefix={}=/here", directory.canonicalize().unwrap().display());
    let flags = ["--edition=2024", "--error-format=short", "-Wmissing-docs", "-Cdebuginfo=2", "-Ccodegen-units=1"];
    run(Command::new("rustc").args(flags).arg(home).args(arguments), directory)
}

/// Changes the files of a library.
pub fn ar(arguments: &[&str], directory: &Path) {
    run(Command::new("ar").args(arguments), directory).unwrap();
}

fn run(command: &mut Command, directory: &Path) -> Result<String, String> {
    let output = command.current_dir(directory).output().unwrap();
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    if output.status.success() { Ok(said) } else { Err(said) }
}

/// What a program prints and how it ends, if it does.
pub fn output(program: &Path) -> Option<String> {
    let mut child = Command::new(program).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > PATIENCE {
            child.kill().unwrap();
            child.wait().unwrap();
            return None;
        }
        sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().unwrap();
    Some(format!("{}{}", String::from_utf8_lossy(&output.stdout), output.status))
}
