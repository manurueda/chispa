//! The hash that rustc itself gives to what others see of a crate, where there is a rustc that has it.
//!
//! No version has it yet: <https://github.com/rust-lang/rust/pull/156940>. `CHISPA_EDGE_THEIRS` is the path of a rustc
//! with that change, and `theirs.sh` makes one.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use proc_macro2::{TokenStream, TokenTree};

use crate::sample::{Files, folder};

/// What Cargo asks for in a debug build, and no positions: for them others see those, and for us they do not.
const FLAGS: [&str; 6] = [
    "--edition=2024",
    "--cap-lints=allow",
    "--crate-type=lib",
    "--emit=metadata,link",
    "-Zpublic-api-hash",
    "-Zincremental-ignore-spans",
];

/// The text of the root of a crate is always in the hash, so ours is in another file.
const ROOT: &str = "include!(\"lib.rs\");";

pub struct Theirs {
    rustc: PathBuf,
    before: String,
}

impl Theirs {
    pub fn find(before: &Files) -> Option<Self> {
        let rustc = std::env::var_os("CHISPA_EDGE_THEIRS")?.into();
        let mut theirs = Self { rustc, before: String::new() };
        theirs.before = theirs.hash(before).unwrap();
        Some(theirs)
    }

    /// Whether another version has the same hash, if this rustc accepts it.
    pub fn is_same(&self, after: &Files) -> Option<bool> {
        Some(self.hash(after).ok()? == self.before)
    }

    fn hash(&self, files: &Files) -> Result<String, String> {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        self.compile(&[folder().join("dep.rs").to_str().unwrap()], home)?;
        for (name, text) in files {
            fs::create_dir_all(home.join(name).parent().unwrap()).unwrap();
            fs::write(home.join(name), without_comments(text.parse().unwrap()).to_string()).unwrap();
        }
        fs::write(home.join("root.rs"), ROOT).unwrap();
        self.compile(&["root.rs", "--crate-name=lib", "--extern=dep=libdep.rlib"], home)?;
        let said = self.run(&["-Zls=public_hash", "liblib.rlib"], home)?;
        Ok(said.lines().find_map(|it| it.strip_prefix("Public hash:")).unwrap().trim().to_owned())
    }

    fn compile(&self, arguments: &[&str], home: &Path) -> Result<String, String> {
        let same = format!("--remap-path-prefix={}=/here", home.canonicalize().unwrap().display());
        self.run(&[&FLAGS, arguments, &[&same]].concat(), home)
    }

    fn run(&self, arguments: &[&str], home: &Path) -> Result<String, String> {
        let output = Command::new(&self.rustc).args(arguments).current_dir(home).output().unwrap();
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        if output.status.success() { Ok(text(&output.stdout)) } else { Err(text(&output.stderr)) }
    }
}

/// The same code without its documentation. Their hash has the text of what others see, with the comments in it.
fn without_comments(code: TokenStream) -> TokenStream {
    let mut trees: Vec<TokenTree> = Vec::new();
    for tree in code {
        match tree {
            TokenTree::Group(it) if it.stream().into_iter().next().is_some_and(|it| it.to_string() == "doc") => {
                while matches!(trees.last(), Some(TokenTree::Punct(it)) if ['#', '!'].contains(&it.as_char())) {
                    trees.pop();
                }
            }
            TokenTree::Group(it) => {
                trees.push(proc_macro2::Group::new(it.delimiter(), without_comments(it.stream())).into())
            }
            _ => trees.push(tree),
        }
    }
    trees.into_iter().collect()
}

/// The lines that are only in one of two versions.
pub fn changed(before: &Files, after: &Files) -> String {
    let only = |these: &str, those: &str, sign: &str| -> Vec<String> {
        let new = these.lines().filter(|it| !those.lines().any(|line| line == *it));
        new.map(|it| format!("{sign} {}", it.trim())).collect()
    };
    let lines = after.iter().flat_map(|(name, text)| {
        let old = &before[name];
        [only(old, text, "-"), only(text, old, "+")].concat()
    });
    lines.collect::<Vec<_>>().join(" | ")
}
