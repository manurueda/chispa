//! Where somebody builds: a directory, and variables.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::Error;
use crate::error::there_or_far;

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
    pub fn find(self, program: impl AsRef<OsStr>) -> Result<Option<PathBuf>, Error> {
        let program = program.as_ref();
        let places: Vec<_> = match self.get("PATH") {
            _ if program.as_bytes().contains(&b'/') => vec![self.dir.join(program)],
            Some(path) => std::env::split_paths(path).map(|it| self.dir.join(it).join(program)).collect(),
            None => Vec::new(),
        };
        for place in places {
            // Whatever is wrong with a directory, whoever builds goes on with the next one too.
            let about = there_or_far(&place, fs::metadata(&place))?;
            if about.is_some_and(|it| it.is_file() && it.mode() & 0o111 != 0) {
                return Ok(Some(place));
            }
        }
        Ok(None)
    }
}
