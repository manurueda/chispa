//! The files that configure Cargo, wherever they are.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::Error;
use crate::paths::plain;
use crate::read::whole;
use crate::shell::Shell;

/// Files that one may include, by all their names. With links in the way, a few files can have millions.
const MOST_INCLUDED: usize = 1000;

/// One file that configures Cargo.
pub(crate) struct Configuration {
    /// Where the paths in it start: two directories above it, whoever includes it.
    pub base: PathBuf,
    /// Whether it is part of the source. Then the name of the source has it already.
    pub is_source: bool,
    pub text: Vec<u8>,
}

/// All that Cargo reads when it starts in this directory. If two of them say something else, the first one is right:
/// the nearest directory comes first, and a file before those that it includes, of which the last one comes first.
pub(crate) fn configurations(shell: Shell) -> Result<Vec<Configuration>, Error> {
    let dir = fs::canonicalize(shell.dir).map_err(Error::io(shell.dir))?;
    let is_top = |it: &Path| it.join(".git").exists();
    let mut is_source = dir.ancestors().any(is_top);
    let mut places = Vec::new();
    for above in dir.ancestors() {
        places.push((above.join(".cargo"), is_source));
        is_source &= !is_top(above);
    }
    let home = shell.home("CARGO_HOME", ".cargo").map(|it| fs::canonicalize(&it).unwrap_or(it));
    places.extend(home.filter(|it| places.iter().all(|(place, _)| place != it)).map(|it| (it, false)));

    let mut all = Vec::new();
    for (place, is_source) in places {
        let start = first(&place, ["config", "config.toml"])?.map(|(name, text)| (place.join(name), text));
        let mut seen: Vec<_> = start.iter().map(|it| it.0.clone()).collect();
        let mut next: Vec<_> = start.into_iter().collect();
        while let Some((path, text)) = next.pop() {
            let dir = path.parent().unwrap_or(&place);
            for path in included(&table(&text)).iter().map(|it| plain(&dir.join(it))) {
                // They may include each other. Cargo will say so.
                if !seen.contains(&path)
                    && let Some(text) = read(&path)?
                {
                    if seen.len() > MOST_INCLUDED {
                        return Err(Error::cannot_name(place.as_os_str().as_bytes(), "it includes too many files"));
                    }
                    seen.push(path.clone());
                    next.push((path, text));
                }
            }
            all.push(Configuration { base: plain(&dir.join("..")), is_source, text });
        }
    }
    Ok(all)
}

fn included(table: &Table) -> Vec<String> {
    let path = |it: &Value| it.as_str().or_else(|| it.get("path")?.as_str()).map(str::to_owned);
    match table.get("include") {
        Some(Value::Array(all)) => all.iter().filter_map(path).collect(),
        Some(one) => path(one).into_iter().collect(),
        None => Vec::new(),
    }
}

/// What a file says. If it is not valid, Cargo will say so, and it names no program.
fn table(text: &[u8]) -> Table {
    str::from_utf8(text).ok().and_then(|it| it.parse().ok()).unwrap_or_default()
}

impl Configuration {
    /// What it says about a key of `build`.
    pub fn build(&self, key: &str) -> Option<String> {
        Some(table(&self.text).get("build")?.get(key)?.as_str()?.to_owned())
    }

    /// The texts in it that are not in a table, or the first of a list, each with its key.
    pub fn texts(&self) -> Vec<(String, String)> {
        let mut found = Vec::new();
        texts(&table(&self.text), &mut found);
        found
    }
}

fn texts(table: &Table, found: &mut Vec<(String, String)>) {
    for (key, value) in table {
        match value {
            Value::Table(below) => texts(below, found),
            Value::Array(all) => found.extend(all.first().and_then(|it| Some((key.clone(), it.as_str()?.to_owned())))),
            value => found.extend(value.as_str().map(|it| (key.clone(), it.to_owned()))),
        }
    }
}

/// The first of two files that is in a directory, with its name.
pub(crate) fn first(dir: &Path, names: [&'static str; 2]) -> Result<Option<(&'static str, Vec<u8>)>, Error> {
    for name in names {
        if let Some(text) = read(&dir.join(name))? {
            return Ok(Some((name, text)));
        }
    }
    Ok(None)
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    match whole(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(None),
        Err(error) => Err(Error::io(path)(error)),
    }
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    #[test]
    fn a_damaged_configuration_breaks_nothing() {
        let text = "include = ['a.toml', { path = 'b.toml' }]\nbuild.rustc = 'x'\n[a.b.c]\nrunner = ['y', 'z']\n";
        read_damaged(&[text], |bytes| {
            let _ = included(&table(bytes));
            let one = Configuration { base: PathBuf::new(), is_source: false, text: bytes.into() };
            let _ = (one.build("rustc"), one.texts());
        });
    }
}
