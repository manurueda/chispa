//! Files that are not the same on disk and in a commit, because Git changes them on the way.
//!
//! It can change the ends of lines, the encoding, or run a filter. Which files, only Git can say.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::Error;
use crate::git::Git;
use crate::read::whole;
use crate::settings::Settings;

/// Which way a file goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    IntoCommit,
    OntoDisk,
}

/// The files that Git may change on the way.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Converted {
    Nothing,
    Everything,
    These(HashSet<Vec<u8>>),
}

impl Converted {
    pub fn has(&self, path: &[u8]) -> bool {
        match self {
            Self::Nothing => false,
            Self::Everything => true,
            Self::These(paths) => paths.contains(path),
        }
    }
}

/// Finds the files of an index that Git may change on the way. The attribute files are all those
/// that there are; `None` if one cannot be read here.
pub(crate) fn converted(
    way: Way,
    settings: &Settings,
    attributes: Option<&[PathBuf]>,
    git: &Git,
    root: &Path,
) -> Result<Converted, Error> {
    let (always, words): (_, &[_]) = match way {
        Way::IntoCommit => (settings.removes_returns, &["text", "crlf", "eol", "ident", "filter", "encoding"]),
        Way::OntoDisk => (settings.adds_returns, &["eol=crlf", "ident", "filter", "encoding"]),
    };
    if always {
        return Ok(Converted::Everything);
    }
    let says = |file: &PathBuf| whole(file).is_ok_and(|it| words.iter().any(|word| contains(&it, word.as_bytes())));
    if attributes.is_some_and(|files| !files.iter().any(says)) {
        return Ok(Converted::Nothing);
    }
    // All of them, except those where Git has nothing to do.
    let except: [&str; 2] = match way {
        Way::IntoCommit => ["!text !crlf !eol", "-text"],
        Way::OntoDisk => ["!eol", "eol=lf"],
    };
    let except = except.map(|it| format!(":(exclude,attr:{it} !ident !filter !working-tree-encoding)"));
    let listing = git.ask(root, ["ls-files", "-z", "--", ".", &except[0], &except[1]])?;
    let paths = listing.split(|it| *it == 0).filter(|it| !it.is_empty()).map(<[u8]>::to_vec);
    Ok(Converted::These(paths.collect()))
}

fn contains(text: &[u8], word: &[u8]) -> bool {
    text.windows(word.len()).any(|it| it == word)
}
