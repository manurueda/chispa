//! Programs of the system that nobody can look into, and of which we know what they look at.
//!
//! macOS lets nobody into its own programs, and tests start a few of them all the time, to have something that runs or
//! to look at a result in another way. The words of these say all that they read, and they change nothing. With other
//! words, nobody knows what they do. Something that can start any other program, as a shell does, can never be here.

use std::path::PathBuf;

use chispa_witness::{Closed, Known};

/// The variables that say in which language somebody writes.
const LANGUAGE: &[&str] = &["LANG", "LC_ALL", "LC_CTYPE"];

/// What a program looks at, if we know.
pub(crate) fn looks_at(it: &Closed) -> Option<Known> {
    let args: Vec<_> = it.args.iter().map(|it| it.to_str()).collect::<Option<_>>()?;
    let (files, variables) = match it.program.to_str()? {
        "/bin/echo" | "/bin/sleep" | "/usr/bin/false" | "/usr/bin/true" => (Vec::new(), [].as_slice()),
        "/bin/cat" => (Words::of(&args, "belnstuv")?.files, LANGUAGE),
        "/usr/bin/bzip2" => (unpacked(&args, None)?, ["BZIP", "BZIP2"].as_slice()),
        "/usr/bin/gzip" => (unpacked(&args, Some(".gz"))?, ["GZIP"].as_slice()),
        "/usr/bin/uncompress" => (unpacked(&args, Some(".Z"))?, [].as_slice()),
        _ => return None,
    };
    let files = files.into_iter().map(PathBuf::from).collect();
    Some(Known { files, variables: variables.iter().map(|it| it.to_string()).collect() })
}

/// The files that somebody packs or unpacks, if that changes none of them. If one is not there, some programs look for
/// another one with this `ending`.
///
/// The tests of ripgrep start all three, and ask each one for `--help` first. They are all in one program, so without
/// this nothing that they say would be remembered.
fn unpacked(args: &[&str], ending: Option<&str>) -> Option<Vec<String>> {
    if args == ["--help"] {
        return Some(Vec::new());
    }
    let Words { options, mut files } = Words::of(args, "cdfknqtv123456789")?;
    let changes_nothing = files.is_empty() || options.contains(['c', 't']);
    let others: Vec<_> = ending.iter().flat_map(|ending| files.iter().map(move |it| format!("{it}{ending}"))).collect();
    files.extend(others);
    changes_nothing.then_some(files)
}

/// What somebody says to a program, as nearly all of them understand it.
struct Words {
    options: String,
    files: Vec<String>,
}

impl Words {
    /// Nothing if there is an option that is none of these letters.
    fn of(args: &[&str], known: &str) -> Option<Self> {
        let (options, files) = match args.iter().position(|it| *it == "--") {
            Some(at) => (&args[..at], &args[at + 1..]),
            None => (args, [].as_slice()),
        };
        // One alone is the standard input, and has no letters.
        let (options, more): (Vec<&str>, Vec<_>) = options.iter().copied().partition(|it| it.starts_with('-'));
        let options: String = options.iter().map(|it| &it[1..]).collect();
        let files = more.into_iter().chain(files.iter().copied()).map(str::to_owned).collect();
        options.chars().all(|it| known.contains(it)).then_some(Self { options, files })
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::Path;

    use super::*;

    /// The files and the variables, if we know them.
    fn looked(line: &str) -> Option<(String, String)> {
        let mut words = line.split(' ');
        let program = Path::new(words.next().unwrap());
        let args: Vec<_> = words.map(OsString::from).collect();
        let known = looks_at(&Closed { program, args: &args, folder: Path::new("/w") })?;
        let files: Vec<_> = known.files.iter().map(|it| it.display().to_string()).collect();
        Some((files.join(" "), known.variables.join(" ")))
    }

    #[test]
    fn their_words_say_what_they_read() {
        for (line, files, variables) in [
            ("/usr/bin/true", "", ""),
            ("/bin/echo -n hello", "", ""),
            ("/bin/sleep 0.1", "", ""),
            ("/bin/cat", "", "LANG LC_ALL LC_CTYPE"),
            ("/bin/cat -n a.txt - ../b.txt -- -c", "a.txt ../b.txt -c", "LANG LC_ALL LC_CTYPE"),
            ("/usr/bin/bzip2 -d -c -- /w/a.bz2", "/w/a.bz2", "BZIP BZIP2"),
            ("/usr/bin/gzip -dc a b.gz", "a b.gz a.gz b.gz.gz", "GZIP"),
            ("/usr/bin/gzip -9", "", "GZIP"),
            ("/usr/bin/gzip --help", "", "GZIP"),
            ("/usr/bin/uncompress -c -- a", "a a.Z", ""),
        ] {
            assert_eq!(looked(line), Some((files.into(), variables.into())), "{line}");
        }
    }

    #[test]
    fn nobody_knows_the_rest() {
        for line in [
            "/bin/sh -c true",
            "/usr/bin/git status",
            // It changes the file.
            "/usr/bin/gzip a",
            "/usr/bin/bzip2 -d a.bz2",
            "/usr/bin/uncompress a.Z",
            // It goes through folders.
            "/usr/bin/gzip -rc a",
            "/usr/bin/gzip --stdout a",
            "/usr/bin/gzip a --help",
            "/opt/homebrew/bin/cat a",
        ] {
            assert_eq!(looked(line), None, "{line}");
        }
    }
}
