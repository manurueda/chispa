//! The digests of a crate.

use std::collections::{BTreeSet, HashSet};

use chispa_store::Digest;

use crate::macros::Macro;
use crate::names::Name;
use crate::outside;
use crate::received::CFG_IF;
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
    /// Whether it has macros written in Rust (`--crate-type proc-macro`). All its code counts for others, and in most
    /// of these crates nobody hears in which line something is.
    pub has_macros: bool,
    /// Whether others can see all its code because rustc optimises it, and then it copies small functions from one
    /// crate to another.
    pub shows_everything: bool,
    /// The names of the crates that it can use: what is before the `=` of each `--extern`.
    pub externs: &'a [&'a str],
    /// Whether the compiler does not take what is not finished of the language, so that a `#![feature(...)]` is only
    /// there for others. That is so in the stable ones, if nobody sets `RUSTC_BOOTSTRAP`.
    pub is_stable: bool,
}

/// What an edit can have changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    /// If it is the same, rustc would write the same and say the same, and the code in the documentation is the same.
    /// In a crate with macros something can be in another line, if nobody hears of it.
    pub placed: Digest,
    /// If it is the same, rustc would write the same, except for the numbers of the lines and columns.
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
    let code = source.digest(|it| it.code);
    let placed = if source.has_places(compile) { source.digest(|it| it.placed) } else { code };
    let is_all = compile.is_test || compile.has_macros || compile.shows_everything || source.hides_nothing(compile);
    Ok(Edge { placed, code, interface: if is_all { code } else { outside::digest(&source, compile.externs) } })
}

pub(crate) struct Source<'a> {
    pub files: &'a [File<'a>],
    pub tree: &'a Tree<'a>,
    /// Those that are Rust.
    pub rust: Vec<&'a Rust>,
    /// The macros that they define.
    pub macros: Vec<&'a Macro>,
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
        let macros = rust.iter().flat_map(|it| &it.macros).collect();
        Self { files, tree, rust, macros, needs_all, written, is_test: compile.is_test }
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

    /// Whether somebody can hear in which line something is. Only the compiler runs macros, and it does not say where
    /// one fails.
    fn has_places(&self, compile: &Compile<'_>) -> bool {
        !compile.has_macros || compile.is_test || self.rust.iter().any(|it| it.tells_lines)
    }

    /// Whether we do not know how to tell what others need.
    fn hides_nothing(&self, compile: &Compile<'_>) -> bool {
        // If this one includes code that we could not read, that can mention anything and write anything.
        let mut others = self.files.iter().enumerate().filter(|it| !self.tree.files.contains(&it.0));
        if others.any(|(_, it)| it.summary.may_be_code(it.name)) {
            return true;
        }
        let is_unfinished = !compile.is_stable && self.rust.iter().any(|it| it.has_features);
        let is_deep = self.rust.iter().any(|it| it.hides_nothing) || self.defines_what_it_receives();
        is_unfinished || is_deep || self.changes_macros(compile.externs)
    }

    /// Whether a macro could receive the word `macro_rules` alone and write `$word! name { ... }`.
    fn defines_what_it_receives(&self) -> bool {
        self.rust.iter().any(|it| it.passes_macro_rules) && self.macros.iter().any(|it| it.defines)
    }

    /// The files that call a macro of this crate inside of something that is not for others, and it writes something
    /// for them. Each one with all that it says, and also where that is if something in it asks.
    pub fn loud(&self) -> Vec<(&'a str, Digest)> {
        let loud = self.that_lead_to(self.macros.iter().filter(|it| it.is_loud).map(|it| it.name).collect());
        let rust = self.files.iter().filter_map(|it| Some((it, it.summary.rust.as_ref().ok()?)));
        let calls = rust.filter(|(_, it)| it.calls.iter().any(|it| loud.contains(it)));
        let all = |rust: &Rust, written| if rust.normal.needs_all { written } else { rust.normal.code };
        calls.map(|(file, it)| (file.name, all(it, file.summary.written))).collect()
    }

    /// Whether a macro that receives the definition of another one could write a different one, that we would not see.
    fn changes_macros(&self, externs: &[&str]) -> bool {
        let imported: HashSet<_> = self.rust.iter().flat_map(|it| &it.imported).copied().collect();
        let has_star = externs.iter().any(|it| imported.contains(&Name::all_in(it)));
        let passes = |name: &Name| {
            let mut ours = self.macros.iter().filter(|it| it.name == *name).peekable();
            let is_known = ours.peek().is_some() || *name == Name::call(CFG_IF);
            is_known && !has_star && !imported.contains(name) && ours.all(|it| !it.takes_apart)
        };
        let receivers = self.rust.iter().flat_map(|it| &it.receivers).copied().collect();
        !self.reached(receivers).iter().all(passes)
    }

    /// Some macros, those that they call, and so on.
    fn reached(&self, names: HashSet<Name>) -> HashSet<Name> {
        grow(names, |names| self.macros.iter().filter(|it| it.is_in(names)).flat_map(|it| it.calls.clone()).collect())
    }

    /// Some macros, those that call them, and so on.
    fn that_lead_to(&self, names: HashSet<Name>) -> HashSet<Name> {
        grow(names, |names| self.macros.iter().filter(|it| it.leads_to(names)).map(|it| it.name).collect())
    }
}

/// Some names, those that come from them, and so on until there is nothing new.
fn grow(mut names: HashSet<Name>, next: impl Fn(&HashSet<Name>) -> Vec<Name>) -> HashSet<Name> {
    loop {
        let before = names.len();
        names.extend(next(&names));
        if names.len() == before {
            return names;
        }
    }
}
