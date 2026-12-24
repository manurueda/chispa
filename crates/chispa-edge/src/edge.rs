//! The digests of a crate.

use std::collections::{BTreeSet, HashSet};

use chispa_store::Digest;

use crate::outside;
use crate::summary::{Compiled, Rust};
use crate::tree::{self, Tree};
use crate::{Reason, Summary};

/// One of the files that rustc read.
#[derive(Debug, Clone, Copy)]
pub struct File<'a> {
    /// Its name for the digests, with `/`. The names of the others have to be from the same folder.
    pub name: &'a str,
    /// What it says.
    pub summary: &'a Summary,
}

/// What the files of a crate do not say about how it is compiled.
#[derive(Debug, Clone, Copy, Default)]
pub struct Compile<'a> {
    /// With `--cfg test`.
    pub is_test: bool,
    /// Whether others can see all its code: it has macros written in Rust (`--crate-type proc-macro`), or rustc
    /// optimises it, and then it copies small functions from one crate to another.
    pub shows_everything: bool,
    /// The names of the crates that it can use: what is before the `=` of each `--extern`.
    pub externs: &'a [&'a str],
}

/// What an edit can have changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    /// If it is the same, rustc would write the same and say the same, and the code in the documentation is the same.
    pub placed: Digest,
    /// If it is the same, rustc would write the same, except for the numbers of the lines.
    pub code: Digest,
    /// If it is the same, the crates that depend on this one would be the same.
    pub interface: Digest,
}

/// Joins what the files say. The first one has to be the root of the crate. The order of the others is not
/// important.
///
/// It needs all the files that rustc read. If one is missing, or is Rust that we do not understand, the reason
/// says so.
pub fn edge(files: &[File<'_>], compile: &Compile<'_>) -> Result<Edge, Reason> {
    let tree = tree::follow(files, compile.is_test)?;
    let source = Source::new(files, &tree, compile);
    let (placed, code) = (source.digest(|it| it.placed), source.digest(|it| it.code));
    let is_all = compile.is_test || compile.shows_everything || source.hides_nothing();
    Ok(Edge { placed, code, interface: if is_all { code } else { outside::digest(&source, compile.externs) } })
}

pub(crate) struct Source<'a> {
    pub files: &'a [File<'a>],
    pub tree: &'a Tree<'a>,
    /// Those that are Rust.
    pub rust: Vec<&'a Rust>,
    /// All the text counts.
    needs_all: bool,
    /// The files that count as they are, by their number.
    pub written: BTreeSet<usize>,
    is_test: bool,
}

impl<'a> Source<'a> {
    fn new(files: &'a [File<'a>], tree: &'a Tree<'a>, compile: &Compile<'_>) -> Self {
        let rust: Vec<_> = files.iter().filter_map(|it| it.summary.rust.as_ref().ok()).collect();
        let compiled = || rust.iter().map(|it| if compile.is_test { &it.tests } else { &it.normal });
        let needs_all = compiled().any(|it| it.needs_all);
        let is_embedded = |name: &str| compiled().flat_map(|it| &it.embeds).any(|end| name.ends_with(end.as_str()));
        let is_written = |it: &usize| !tree.files.contains(it) || is_embedded(files[*it].name);
        let written = (0..files.len()).filter(is_written).collect();
        Self { files, tree, rust, needs_all, written, is_test: compile.is_test }
    }

    /// Joins something of what rustc compiles of each file.
    fn digest(&self, part: fn(&Compiled) -> Digest) -> Digest {
        let contents = |(number, file): (usize, &File<'_>)| match &file.summary.rust {
            Ok(rust) if !self.needs_all && !self.written.contains(&number) => part(self.compiled(rust)),
            _ => file.summary.written,
        };
        let mut lines: Vec<_> =
            self.files.iter().enumerate().map(|it| format!("{} {}", contents(it), it.1.name)).collect();
        lines.sort_unstable();
        lines.push(self.files[0].name.to_owned());
        Digest::of(lines.join("\n").as_bytes())
    }

    fn compiled(&self, rust: &'a Rust) -> &'a Compiled {
        if self.is_test { &rust.tests } else { &rust.normal }
    }

    /// Whether we do not know how to tell what others need.
    fn hides_nothing(&self) -> bool {
        // If this one includes code that we could not read, that can mention anything and write anything.
        let mut others = self.files.iter().enumerate().filter(|it| !self.tree.files.contains(&it.0));
        if others.any(|(_, it)| it.summary.may_be_code(it.name)) {
            return true;
        }
        // A macro of this crate, called inside of something that is not for others, writes something for them.
        let mut called: HashSet<_> = self.rust.iter().flat_map(|it| &it.calls).collect();
        let macros: Vec<_> = self.rust.iter().flat_map(|it| &it.macros).collect();
        loop {
            let before = called.len();
            let now: Vec<_> = macros.iter().filter(|it| called.contains(&it.name)).collect();
            if now.iter().any(|it| it.is_loud) {
                return true;
            }
            called.extend(now.iter().flat_map(|it| &it.calls));
            if called.len() == before {
                return self.rust.iter().any(|it| it.hides_nothing);
            }
        }
    }
}
