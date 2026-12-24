//! Where somebody builds: a directory, and variables.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The directory and the variables of whoever builds. Tests bring their own.
#[derive(Clone, Copy)]
pub(crate) struct Shell<'a> {
    pub variables: &'a [(OsString, OsString)],
    pub dir: &'a Path,
}

impl<'a> Shell<'a> {
    /// The value of a variable, unless it is empty.
    pub fn get(self, name: &str) -> Option<&'a OsStr> {
        self.variables.iter().find(|it| it.0 == name).map(|it| it.1.as_os_str()).filter(|it| !it.is_empty())
    }

    /// The directory of a tool, by its variable or in the home of the person.
    pub fn home(self, variable: &str, name: &str) -> Option<PathBuf> {
        let usual = || Some(Path::new(self.get("HOME")?).join(name));
        self.get(variable).map(|it| self.dir.join(it)).or_else(usual)
    }

    /// The program that a path leads to, or the first one with this name in `PATH`.
    pub fn find(self, program: impl AsRef<OsStr>) -> Option<PathBuf> {
        let program = program.as_ref();
        let is_program = |it: &PathBuf| fs::metadata(it).is_ok_and(|it| it.is_file() && it.mode() & 0o111 != 0);
        if program.as_bytes().contains(&b'/') {
            return Some(self.dir.join(program)).filter(is_program);
        }
        std::env::split_paths(self.get("PATH")?).map(|it| self.dir.join(it).join(program)).find(is_program)
    }
}
