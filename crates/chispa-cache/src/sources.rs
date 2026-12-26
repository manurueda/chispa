//! What rustc read of a crate, apart from all the rest that a compile looked at.
//!
//! The text of a source can change and leave everything as it was, and `chispa-edge` can tell. The rest only counts as
//! it is.

use std::collections::BTreeSet;
use std::io;
use std::iter;
use std::path::Path;

use chispa_edge::{Compile, Edge, File};
use serde::{Deserialize, Serialize};

use crate::arguments::Reason;
use crate::dep_info::DepInfo;
use crate::inputs::{Here, Inputs};
use crate::roots::Roots;
use crate::summaries;

/// Everything that a compile looked at, in two parts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Sources {
    /// The files that rustc read, by the names that they have in every worktree. The first one is the root of the
    /// crate.
    pub files: Vec<String>,
    /// All the rest. A source is here too if a macro read it by itself, because it saw the comments.
    pub rest: Inputs,
}

impl Sources {
    /// `root` is the first file of the crate, and `by_macros` are the names of those that macros read.
    pub fn new(root: &str, read: &DepInfo, by_macros: &BTreeSet<String>, inputs: &Inputs, roots: &Roots) -> Self {
        let mut only_rustc = BTreeSet::new();
        let files = iter::once(root).chain(read.files.iter().map(String::as_str)).map(|it| roots.name(it));
        let files = files.filter(|it| only_rustc.insert(it.clone())).collect();
        only_rustc.retain(|it| !by_macros.contains(it));
        Self { files, rest: inputs.without(&only_rustc) }
    }

    /// What the files say now, together. What is read in each of them is `kept` in a file for the next time.
    pub fn edge(&self, here: &Here, kept: &Path, compile: &Compile) -> Result<Edge, Reason> {
        let unreadable = |error: io::Error| format!("its sources cannot be read: {error}");
        let files = self.files.iter().map(|it| Ok((here.content(it)?, here.roots.path(it))));
        let files = files.collect::<io::Result<Vec<_>>>().map_err(unreadable)?;
        let summaries = summaries::of(&files, kept).map_err(unreadable)?;
        let files = self.files.iter().zip(&files);
        let files: Vec<_> = files.map(|(name, (digest, _))| File { name, summary: &summaries[digest] }).collect();
        chispa_edge::edge(&files, compile)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn what_a_macro_reads_is_in_both_parts() {
        let roots = Roots::of_member(Path::new("/w"));
        let list = "leaf/src/a.rs /w/leaf/src/b.rs leaf/src/lib.rs";
        let each: String = list.split(' ').map(|it| format!("{it}:\n")).collect();
        let read = DepInfo::read(&format!("a.d: {list}\n\n{each}\n# env-dep:A\n"), &Default::default()).unwrap();
        let inputs = |names: &[&str]| {
            let one = |it: &&str| format!(r#"{{"File":"{it}"}}"#);
            let files: Vec<_> = names.iter().map(one).chain([r#"{"Variable":"A"}"#.to_owned()]).collect();
            serde_json::from_str::<Inputs>(&format!("[{}]", files.join(","))).unwrap()
        };
        let by_macros = ["leaf/src/b.rs", "words.txt"].map(str::to_owned).into();
        let all = inputs(&["leaf/src/a.rs", "leaf/src/b.rs", "leaf/src/lib.rs", "words.txt"]);
        let sources = Sources::new("leaf/src/lib.rs", &read, &by_macros, &all, &roots);
        assert_eq!(sources.files, ["leaf/src/lib.rs", "leaf/src/a.rs", "leaf/src/b.rs"], "each one once");
        assert_eq!(sources.rest, inputs(&["leaf/src/b.rs", "words.txt"]));
    }
}
