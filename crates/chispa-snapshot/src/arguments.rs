//! The files that a command for Cargo names.
//!
//! It can say where its manifest is, or bring a configuration of its own. Those files count like the rest, so they have
//! to be in the worktree. And whoever repeats the command in a copy wants those of the copy, so no path can be a whole
//! one.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::{env, fs};

use chispa_toolchain::options::of_cargo;

use crate::configurations::{Configuration, configurations, with_included};
use crate::error::there;
use crate::needs::{Need, Needs, Says};
use crate::paths::inside;
use crate::read::whole;
use crate::shell::Shell;
use crate::{Error, Id, Key, Worktree};

const MANIFEST: &str = "--manifest-path";
/// It takes a file or, if there is none with that name, what one would say.
const CONFIGURATION: &str = "--config";

impl Worktree {
    /// The arguments of a command that somebody types in `dir`, so that they mean the same in a copy. It fails with
    /// [`Error::Outside`] if they name a file that is not in the worktree, or a configuration that does, and with
    /// [`Error::CannotName`] if there is a whole path to here where we cannot write another one.
    pub fn arguments(&self, dir: &Path, args: &[OsString]) -> Result<Vec<OsString>, Error> {
        let mut said = args.to_vec();
        for (option, file, at) in files(args) {
            let before = said[at].len() - file.len();
            said[at] = OsStr::from_bytes(&args[at].as_bytes()[..before]).into();
            said[at].push(self.value(dir, option, file)?);
        }
        // Other options can take a file too, and so can the programs that get what comes after `--`.
        let leads_back = |it: &&OsString| {
            let real = it.to_str().and_then(whole_path).and_then(|it| fs::canonicalize(it).ok());
            real.is_some_and(|it| it.starts_with(self.root()))
        };
        if let Some(it) = said.iter().find(leads_back) {
            let why = "a whole path leads back here from the copy where stock Rust confirms";
            return Err(Error::cannot_name(it.as_bytes(), why));
        }
        Ok(said)
    }

    /// What to write in the place of the value of an option.
    fn value(&self, dir: &Path, option: &str, value: &OsStr) -> Result<PathBuf, Error> {
        let file = dir.join(value);
        let is_text = option == CONFIGURATION && there(&file, fs::metadata(&file))?.is_none();
        if option == CONFIGURATION {
            // Paths start two directories above a file, and those of a text where somebody types it.
            let from = if is_text { &dir.join(".cargo/config.toml") } else { &file };
            // What nobody can read, Cargo cannot either.
            let text = if is_text { value.as_bytes().into() } else { there(&file, whole(&file))?.unwrap_or_default() };
            for it in Needs::read(from, Says::Configuration, &text).paths {
                if !self.has(&it)? {
                    return Err(Error::Outside { from: option.into(), to: it.written });
                }
            }
        }
        if is_text { Ok(value.into()) } else { self.path_from(dir, option, value) }
    }

    /// Whether what a configuration needs is here, or nowhere. In a copy, a whole path would lead back to the original.
    fn has(&self, need: &Need) -> Result<bool, Error> {
        let real = there(&need.place, fs::canonicalize(&need.place))?;
        Ok(real.is_none_or(|it| !need.written.is_absolute() && it.starts_with(self.root())))
    }

    /// A file as somebody finds it from `dir`. If there is none, Cargo will say so.
    fn path_from(&self, dir: &Path, option: &str, written: &OsStr) -> Result<PathBuf, Error> {
        let file = dir.join(written);
        let Some(real) = there(&file, fs::canonicalize(&file))? else { return Ok(written.into()) };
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

/// What somebody has chosen for a key of `build`, for whoever runs a command in `dir` with these `args`: the command
/// brings it, or a variable or a file says it. Nothing if nobody has.
pub fn chosen(dir: &Path, args: &[OsString], key: &str) -> Result<Option<String>, Error> {
    let ours: Vec<_> = env::vars_os().collect();
    chosen_in(Shell { variables: &ours, dir }, args, key)
}

/// Of the configurations that a command brings the last one is right, and they count more than any variable or file.
pub(crate) fn chosen_in(shell: Shell, args: &[OsString], key: &str) -> Result<Option<String>, Error> {
    if let Some(brought) = brought(shell.dir, args)?.iter().find_map(|it| it.build(key)) {
        return Ok(Some(brought));
    }
    if let Some(value) = shell.get(&format!("CARGO_BUILD_{}", key.to_uppercase())) {
        return Ok(Some(value.to_string_lossy().into_owned()));
    }
    Ok(configurations(shell)?.iter().find_map(|it| it.build(key)))
}

/// A name for the variables that Cargo gives to whatever such a command starts, because `[env]` says so in one of its
/// configurations. Nothing if there are none. Without the [`Key`] nobody can guess them from it.
pub fn given_variables(dir: &Path, args: &[OsString], key: &Key) -> Result<Option<Id>, Error> {
    let ours: Vec<_> = env::vars_os().collect();
    let files = configurations(Shell { variables: &ours, dir })?;
    let given: Vec<_> = brought(dir, args)?.iter().chain(&files).filter_map(Configuration::variables).collect();
    Ok((!given.is_empty()).then(|| key.hash(given.join("\n").as_bytes()).into()))
}

/// The configurations that a command in `dir` brings. If two of them say something else, the first one is right.
fn brought(dir: &Path, args: &[OsString]) -> Result<Vec<Configuration>, Error> {
    let mut all = Vec::new();
    for (_, value, _) in files(args).into_iter().rev().filter(|it| it.0 == CONFIGURATION) {
        let file = dir.join(value);
        let text = there(&file, whole(&file))?.unwrap_or_else(|| value.as_bytes().into());
        all.extend(with_included(file, text, true)?);
    }
    Ok(all)
}

/// The whole path in a word, if there is one: `/work`, `--file=/work` or `-f/work`. The one in the address of a package
/// is not for us: whoever confirms writes that of the copy.
fn whole_path(word: &str) -> Option<&str> {
    let (before, path) = word.split_at(word.find('/')?);
    let are_letters = |it: &str| it.bytes().all(|it| it.is_ascii_alphabetic());
    let is_whole = before.is_empty() || before.ends_with('=') || before.strip_prefix('-').is_some_and(are_letters);
    is_whole.then_some(path)
}

/// The files that a command names, in its order: for which option, what it is called, and which word ends with that.
fn files(args: &[OsString]) -> Vec<(&'static str, &OsStr, usize)> {
    let mut all = Vec::new();
    for word in of_cargo(args) {
        let option = [MANIFEST, CONFIGURATION].into_iter().find(|name| word.has(name));
        all.extend(option.zip(word.value).map(|(option, file)| (option, file, word.at)));
    }
    all
}
