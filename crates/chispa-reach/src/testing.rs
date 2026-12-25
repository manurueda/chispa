//! Object files that a C compiler makes, for the tests of the modules.

use std::fs;
use std::process::Command;

/// What `cc` makes of some C.
pub(crate) fn object(code: &str) -> Vec<u8> {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("it.c"), code).unwrap();
    let args = ["-c", "-g", "-O1", "-fcommon", "-ffunction-sections", "-fdata-sections", "it.c"];
    assert!(Command::new("cc").current_dir(folder.path()).args(args).status().unwrap().success());
    fs::read(folder.path().join("it.o")).unwrap()
}
