//! A small library, with a crate that uses it.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use chispa_edge::{Compile, Edge, File, Summary, edge};

/// What each file of a library says.
pub type Files = BTreeMap<String, String>;

/// What an edit leaves as it was.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Same {
    /// Everything that rustc writes and says, but the comments.
    Placed,
    Code,
    Interface,
    Nothing,
}

pub struct Sample {
    pub name: String,
    pub files: Files,
    pub user: String,
}

impl Sample {
    pub fn read(name: &str) -> Self {
        let mut files = Files::new();
        add(&folder().join(name), "", &mut files);
        let user = files.remove("user.rs").unwrap();
        Self { name: name.to_owned(), files, user }
    }

    /// The files that are not like ours.
    pub fn show(&self, after: &Files) -> String {
        let changed = after.iter().filter(|(name, text)| self.files.get(*name) != Some(text));
        changed.map(|(name, text)| format!("--- {}/{name}\n{text}\n", self.name)).collect()
    }
}

/// Where the samples are.
pub fn folder() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/judge/samples"))
}

fn add(folder: &Path, prefix: &str, files: &mut Files) {
    for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
        let name = format!("{prefix}{}", entry.file_name().display());
        if entry.path().is_dir() {
            add(&entry.path(), &format!("{name}/"), files);
        } else {
            files.insert(name, fs::read_to_string(entry.path()).unwrap());
        }
    }
}

/// Our answer about a library, if we understand it.
pub fn digests(files: &Files) -> Option<Edge> {
    let summaries: Vec<_> = files.iter().map(|(name, text)| (name, Summary::of(text.as_bytes()))).collect();
    let mut files: Vec<_> = summaries.iter().map(|(name, summary)| File { name, summary }).collect();
    files.sort_by_key(|it| it.name != "lib.rs");
    edge(&files, &Compile { externs: &["dep"], ..Compile::default() }).ok()
}

pub fn compare(before: Edge, after: Edge) -> Same {
    match (before.placed == after.placed, before.code == after.code, before.interface == after.interface) {
        (true, true, true) => Same::Placed,
        (false, true, true) => Same::Code,
        (false, false, true) => Same::Interface,
        (false, false, false) => Same::Nothing,
        _ => panic!("what says more is the same, and what says less is not"),
    }
}
