//! What rustc says it wrote and read: the `.d` file it leaves for Cargo.
//!
//! ```text
//! /w/target/…/libleaf.rmeta: leaf/src/lib.rs leaf/src/parser.rs
//!
//! leaf/src/lib.rs:
//! leaf/src/parser.rs:
//!
//! # env-dep:CARGO_PKG_VERSION=1.0.0
//! # env-dep:NOT_SET
//! ```

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::arguments::Reason;
use crate::beside;
use crate::inputs::Environment;

const VARIABLE: &str = "# env-dep:";

/// What the file says, without the values of the variables, which may be secrets.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct DepInfo {
    outputs: Vec<String>,
    pub files: Vec<String>,
    /// The names of the variables that the code asked for, set or not.
    pub variables: Vec<String>,
}

impl DepInfo {
    /// Reads the file. It is an error if we would not write the same one: then rustc says something that we
    /// do not understand, which may be an input, or it saw other variables.
    pub fn read(text: &str, environment: &Environment) -> Result<Self, Reason> {
        let unexpected = |line: &str| format!("we did not expect {:?}", line.split('=').next().unwrap_or(line));
        let (mut read, mut list) = (Self::default(), None);
        for line in text.lines() {
            if let Some(variable) = line.strip_prefix(VARIABLE) {
                read.variables.push(variable.split('=').next().unwrap_or(variable).into());
            } else if let Some((output, files)) = line.split_once(": ") {
                // Every output has the same files. If not, what we would write could be far longer than this.
                if files != *list.get_or_insert(files) {
                    return Err(unexpected(line));
                }
                read.outputs.push(output.into());
            }
        }
        let list = list.ok_or("rustc says that it read nothing")?;
        // Only spaces are escaped.
        read.files = list.replace("\\ ", "\0").split(' ').map(|it| it.replace('\0', " ")).collect();
        let ours = read.write(environment);
        let mut lines = text.split('\n').zip(ours.split('\n').chain(std::iter::repeat("")));
        match lines.find(|(theirs, ours)| theirs != ours) {
            _ if text == ours => Ok(read),
            // The value stays out of it.
            Some((line, _)) => Err(unexpected(line)),
            None => Err("we expected more in the list of inputs".into()),
        }
    }

    /// The file, with the values that the variables have here.
    pub fn write(&self, environment: &Environment) -> String {
        let files: Vec<_> = self.files.iter().map(|it| it.replace(' ', "\\ ")).collect();
        let list = files.join(" ");
        let mut text = String::new();
        for output in &self.outputs {
            text += &format!("{output}: {list}\n\n");
        }
        for file in &files {
            text += &format!("{file}:\n");
        }
        if !self.variables.is_empty() {
            text.push('\n');
        }
        for name in &self.variables {
            text += &match environment.get(name) {
                Some(value) => format!("{VARIABLE}{name}={}\n", escape(value)),
                None => format!("{VARIABLE}{name}\n"),
            };
        }
        text
    }

    /// The same with other paths.
    pub fn with_paths(&self, change: impl Fn(&str) -> String) -> Self {
        let all = |paths: &[String]| paths.iter().map(|it| change(it)).collect();
        Self { outputs: all(&self.outputs), files: all(&self.files), variables: self.variables.clone() }
    }
}

/// Gives the outputs in a file the names that Cargo asked for, if rustc heard of another directory.
pub(crate) fn name_outputs(file: &Path, heard: &Path, asked: &Path) -> io::Result<()> {
    if heard == asked {
        return Ok(());
    }
    // They are at the beginning of a line, and no source is in that directory.
    let [heard, asked] = [heard, asked].map(|it| format!("\n{}/", it.display()));
    let text = format!("\n{}", fs::read_to_string(file)?).replace(&heard, &asked);
    beside::write(file, &text[1..])
}

/// Whether a crate comes from outside the workspace, given the file. Cargo writes the whole path of its sources, and those
/// of the workspace from its directory.
pub(crate) fn is_from_elsewhere(file: &Path) -> io::Result<bool> {
    // It can be long, and the first source comes right after the first output.
    let mut start = Vec::new();
    File::open(file)?.take(4096).read_to_end(&mut start)?;
    Ok(start.windows(3).find(|it| it.starts_with(b": ")).is_some_and(|it| it[2] == b'/'))
}

fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r")
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    const TEXT: &str = "/w/o/a-1.d: a/src/lib.rs /w/o/my\\ table.rs\n\n\
        /w/o/liba-1.rmeta: a/src/lib.rs /w/o/my\\ table.rs\n\n\
        a/src/lib.rs:\n/w/o/my\\ table.rs:\n\n\
        # env-dep:EMPTY=\n# env-dep:NOTES=two\\nlines \\\\ and=more\n# env-dep:UNSET\n";

    fn environment() -> Environment {
        let variables = [("NOTES", "two\nlines \\ and=more"), ("EMPTY", ""), ("OTHER", "x")];
        variables.map(|(name, value)| (name.into(), value.into())).into()
    }

    #[test]
    fn it_is_understood_and_written_again() {
        let read = DepInfo::read(TEXT, &environment()).unwrap();
        assert_eq!(read.outputs, ["/w/o/a-1.d", "/w/o/liba-1.rmeta"]);
        assert_eq!(read.files, ["a/src/lib.rs", "/w/o/my table.rs"]);
        assert_eq!(read.variables, ["EMPTY", "NOTES", "UNSET"]);
        assert_eq!(read.write(&environment()), TEXT);
        assert!(!serde_json::to_string(&read).unwrap().contains("lines"));
    }

    #[test]
    fn a_crate_may_ask_for_no_variables() {
        let text = "/w/o/app: app/src/main.rs\n\napp/src/main.rs:\n";
        let read = DepInfo::read(text, &environment()).unwrap();
        assert_eq!((read.files.len(), read.variables.len()), (1, 0));
        assert_eq!(read.write(&environment()), text);
    }

    #[test]
    fn what_we_do_not_understand_is_an_error() {
        for (text, what) in [
            (format!("{TEXT}# checksum:blake3=00 file_len:1 a.rs\n"), "checksum"),
            (TEXT.replace("# env-dep:UNSET", "# env-dep:UNSET=now"), "UNSET"),
            (TEXT.replace("# env-dep:EMPTY=\n", "# env-dep:EMPTY\n"), "EMPTY"),
            (String::new(), "nothing"),
        ] {
            let said = DepInfo::read(&text, &environment()).unwrap_err();
            assert!(said.contains(what), "{said}");
        }
    }

    #[test]
    fn a_damaged_one_is_what_we_would_write_or_nothing() {
        // For every output, we would write all of the first list.
        let long = format!("o: {}\n{}", "a".repeat(20_000), "o: a\n".repeat(2000));
        read_damaged(&[TEXT, &long], |bytes| {
            let Ok(text) = str::from_utf8(bytes) else { return };
            if let Ok(read) = DepInfo::read(text, &environment()) {
                assert_eq!(read.write(&environment()), text);
            }
        });
    }

    #[test]
    fn the_outputs_have_the_names_that_cargo_asked_for() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(&file, TEXT.replace("/w/o/a-1", "o/a-1").replace("/w/o/liba", "o/liba")).unwrap();
        name_outputs(file.path(), Path::new("o"), Path::new("/w/o")).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), TEXT);
        name_outputs(file.path(), Path::new("/w/o"), Path::new("/w/o")).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), TEXT);
    }

    #[test]
    fn a_crate_of_the_workspace_is_told_from_the_others() {
        let file = tempfile::NamedTempFile::new().unwrap();
        for (text, expected) in
            [(TEXT, false), ("/w/o/a.d: /home/.cargo/a.rs b.rs\n", true), ("", false), ("/w/a: ", false)]
        {
            fs::write(&file, text).unwrap();
            assert_eq!(is_from_elsewhere(file.path()).unwrap(), expected, "{text}");
        }
        assert!(is_from_elsewhere(Path::new("/nowhere")).is_err());
    }

    #[test]
    fn a_directory_with_a_space_moves_too() {
        let text = "/my w/o/a.d: /my\\ w/a.rs\n\n/my\\ w/a.rs:\n";
        let read = DepInfo::read(text, &environment()).unwrap();
        let moved = read.with_paths(|it| it.replace("/my w", "/your own w")).write(&environment());
        assert_eq!(moved, "/your own w/o/a.d: /your\\ own\\ w/a.rs\n\n/your\\ own\\ w/a.rs:\n");
    }
}
