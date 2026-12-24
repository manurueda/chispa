//! The files that a command for Cargo names.
//!
//! It can say where its manifest is, or bring a configuration of its own. Those files count like the rest, so they have
//! to be in the worktree. And whoever repeats the command in a copy wants those of the copy, so no path can be a whole
//! one.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use crate::needs::{Need, Needs, Says};
use crate::paths::inside;
use crate::read::whole;
use crate::{Error, Worktree};

const MANIFEST: &str = "--manifest-path";
/// It takes a file or, if there is none with that name, what one would say.
const CONFIGURATION: &str = "--config";

impl Worktree {
    /// The arguments of a command that somebody types in `dir`, so that they mean the same in a copy. It fails with
    /// [`Error::Outside`] if they name a file that is not in the worktree, or a configuration that does.
    pub fn arguments(&self, dir: &Path, args: &[OsString]) -> Result<Vec<OsString>, Error> {
        let (of_cargo, others) = args.split_at(args.iter().position(|it| it == "--").unwrap_or(args.len()));
        let (mut said, mut before) = (Vec::new(), "");
        for word in of_cargo {
            let text = word.to_str().unwrap_or_default();
            // `--config FILE`, or `--config=FILE`
            let start = if names_a_file(before) { 0 } else { text.find('=').map_or(0, |it| it + 1) };
            let option = if start == 0 { before } else { &text[..start - 1] };
            if names_a_file(option) {
                let mut word = OsString::from(&text[..start]);
                word.push(self.value(dir, option, &text[start..])?);
                said.push(word);
                before = "";
            } else {
                said.push(word.clone());
                before = text;
            }
        }
        said.extend_from_slice(others);
        Ok(said)
    }

    /// What to write in the place of the value of an option.
    fn value(&self, dir: &Path, option: &str, value: &str) -> Result<PathBuf, Error> {
        let file = dir.join(value);
        let is_text = option == CONFIGURATION && !file.exists();
        if option == CONFIGURATION {
            // Paths start two directories above a file, and those of a text where somebody types it.
            let from = if is_text { &dir.join(".cargo/config.toml") } else { &file };
            // What nobody can read, Cargo cannot either.
            let text = if is_text { value.into() } else { whole(&file).unwrap_or_default() };
            let needs = Needs::read(from, Says::Configuration, &text);
            if let Some(it) = needs.paths.iter().find(|it| !self.has(it)) {
                return Err(Error::Outside { from: option.into(), to: it.written.clone() });
            }
        }
        if is_text { Ok(value.into()) } else { self.path_from(dir, option, value) }
    }

    /// Whether what a configuration needs is here, or nowhere. In a copy, a whole path would lead back to the original.
    fn has(&self, need: &Need) -> bool {
        fs::canonicalize(&need.place).map_or(true, |it| !need.written.is_absolute() && it.starts_with(self.root()))
    }

    /// A file as somebody finds it from `dir`. If there is none, Cargo will say so.
    fn path_from(&self, dir: &Path, option: &str, written: &str) -> Result<PathBuf, Error> {
        let Ok(real) = fs::canonicalize(dir.join(written)) else { return Ok(written.into()) };
        let outside = |_| Error::Outside { from: option.into(), to: written.into() };
        let real = real.strip_prefix(self.root()).map_err(outside)?;
        let above = dir.strip_prefix(self.root()).unwrap_or(Path::new(""));
        if inside(&above.join(written)).is_some() {
            return Ok(written.into());
        }
        let top: PathBuf = above.iter().map(|_| "..").collect();
        Ok(top.join(real))
    }
}

fn names_a_file(option: &str) -> bool {
    [MANIFEST, CONFIGURATION].contains(&option)
}
