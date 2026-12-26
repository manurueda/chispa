//! Versions of a crate that are the same for rustc, or for those who use it.
//!
//! Many edits only change the text: a comment, or a unit test for whoever compiles the crate without them.
//! `chispa-edge` says what is left of it for rustc, and for the crates above. Together with all the rest that a compile
//! depends on, that gives a version its names.

use std::io;

use chispa_edge::{Compile, RULES};
use chispa_store::{Digest, Store};
use serde::{Deserialize, Serialize};

use super::Unit;
use crate::arguments::Reason;
use crate::key::Key;
use crate::quotes::Quotes;
use crate::record::{Record, Said};
use crate::sources::Sources;

/// What a version of a crate is called by those who do not have to know all of it.
#[derive(Clone, Copy)]
pub(super) struct Names {
    /// Two versions with the same one are the same for rustc: it would make the same of both, except for the digests of
    /// the sources that debuggers read, and say the same. In a crate with macros the lines can be others too.
    pub placed: Digest,
    /// Two versions with the same one are the same for whoever uses them.
    pub shows: Digest,
}

/// What rustc made of a version, for all the others with its name.
#[derive(Serialize, Deserialize)]
struct Same {
    /// The name of the result.
    result: Digest,
    /// What its messages show has to be the same too, with the comments.
    quotes: Quotes,
}

impl Unit<'_> {
    /// Whether to work out what a version is called that has just been compiled. That takes as long as reading its
    /// sources, and Cargo waits for it. Only quick answers need it: now, or after this one if it is what new worktrees
    /// start with. Nobody runs what is only checked.
    pub(super) fn wants_names(&self) -> bool {
        self.faces.is_some() || (self.is_for_others_to_use() && !self.is_edit())
    }

    /// Whether somebody may want them later, who then [works them out](Self::named).
    pub(super) fn may_want_names_later(&self) -> bool {
        !self.wants_names() && self.is_for_others_to_use() && self.may_have_names()
    }

    /// Whether what it makes has the code too, for whoever is linked with it.
    pub(super) fn is_for_others_to_use(&self) -> bool {
        self.compile.emits().any(|it| it == "link")
    }

    /// The same result with its names, for whoever wants a quick answer, if nobody needed them until now. `is_still`
    /// says whether the sources are the ones that it was made from, once they have been read.
    pub(super) fn named(&self, mut record: Record, is_still: impl Fn() -> bool) -> Record {
        let sources = record.unnamed.take().filter(|_| self.faces.is_some());
        let names = sources.and_then(|it| self.names(&it).ok()).filter(|_| is_still());
        if let Some(names) = names {
            (record.placed, record.shows) = (Some(names.placed), Some(names.shows));
        }
        record
    }

    /// Whether a version of the crate can have a name. If not, it is not kept after an edit, nobody edits it, or its
    /// comments count.
    fn may_have_names(&self) -> bool {
        let is_large = self.compile.makes.name_if_large().is_some();
        !is_large && !self.here.roots.is_download && !self.compiler.is_clippy()
    }

    /// What this version of the crate is called, given what it was made from.
    pub(super) fn names(&self, sources: &Sources) -> Result<Names, Reason> {
        let compile = self.compile;
        if !self.may_have_names() {
            return Err("nobody asks for another version of it".into());
        }
        let is_set = |setting: &str| compile.settings.iter().any(|it| it == setting);
        let is_optimised = compile.settings.iter().any(|it| it.starts_with("-Copt-level=") && it != "-Copt-level=0");
        let externs: Vec<_> = compile.externs.iter().filter_map(|it| it.name.rsplit(':').next()).collect();
        let edge = sources.edge(
            &self.here,
            &self.ours("summaries"),
            &Compile {
                is_test: is_set("--cfg=test"),
                has_macros: is_set("--crate-type=proc-macro"),
                shows_everything: is_optimised,
                externs: &externs,
                is_stable: self.toolchain.is_stable && !self.here.environment.contains_key("RUSTC_BOOTSTRAP"),
            },
        )?;
        let rest = sources.rest.state(&self.here);
        let name = |purpose: &str, version: Digest| {
            let mut name = Key::new(purpose);
            name.add("rules", RULES);
            for (what, digest) in [
                ("compile", self.key),
                ("libraries", self.libraries),
                ("everything but the sources", rest),
                ("version", version),
            ] {
                name.add(what, &digest.to_string());
            }
            name.digest()
        };
        Ok(Names { placed: name("placed", edge.placed), shows: name("face", edge.interface) })
    }

    /// Uses what rustc made of another version of the crate, if it would make the same of this one. That one has the
    /// digests of other sources inside, so it is only for whoever has the answer confirmed later.
    pub fn reuse_same(&self) -> Option<Record> {
        self.faces.as_ref()?;
        // The newest list is the most like this one. If a source is missing from a list, it gives no name.
        let lists = self.cache.store.records::<Sources>(&self.name_of_sources());
        let names = lists.iter().find_map(|it| self.names(it).ok())?;
        self.reuse_first(&names.placed).inspect(|_| self.save_notes())
    }

    /// Uses the first result of all the versions with a name. If everybody used the one of their own version,
    /// everything above would be linked and run again to do the same as before.
    pub(super) fn reuse_first(&self, placed: &Digest) -> Option<Record> {
        self.same(placed).find(|(store, record)| self.take(store, record).is_ok()).map(|(_, record)| record)
    }

    /// Writes down what rustc made of this version, for the others with its name. The first one counts, if it is good
    /// here.
    pub(super) fn keep_same(&self, names: Names, sources: &Sources, result: Digest, said: &Said) -> io::Result<()> {
        let (store, list) = (&self.cache.store, self.name_of_sources());
        if store.records::<Sources>(&list).first() != Some(sources) {
            store.record(&list, sources, &[])?;
        }
        if self.same(&names.placed).any(|(_, record)| self.obstacle(&record).is_none()) {
            return Ok(());
        }
        match Quotes::of(&said.messages, self.here.roots) {
            Some(quotes) => self.store()?.record(&names.placed, &Same { result, quotes }, &[]),
            None => Ok(()),
        }
    }

    /// The results of the versions with a name, if their messages are good for this one.
    fn same(&self, placed: &Digest) -> impl Iterator<Item = (&Store, Record)> {
        let all = self.stores().flat_map(|it| it.records::<Same>(placed));
        all.filter(|it| it.quotes.hold(self.here.roots)).flat_map(|it| self.results(it.result))
    }

    /// Where the lists are of what compiles like this one looked at.
    fn name_of_sources(&self) -> Digest {
        let mut name = Key::new("sources");
        name.add("compile", &self.key.to_string());
        name.digest()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;

    use super::super::tests::with_unit;
    use super::*;
    use crate::arguments;
    use crate::dep_info::DepInfo;
    use crate::inputs::Inputs;

    /// rustc copies small functions from one crate to another when it optimises.
    #[test]
    fn what_is_in_a_function_shows_only_in_a_crate_that_is_optimised() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("src/lib.rs");
        fs::create_dir(dir.path().join("src")).unwrap();
        let shows_it = |settings: &[&str]| {
            let compile = arguments::Compile {
                out_dir: dir.path().join("target/debug/deps"),
                settings: settings.iter().map(|it| (*it).to_owned()).collect(),
                ..arguments::Compile::default()
            };
            let names = ["pub fn one() -> u8 { 1 }", "pub fn one() -> u8 { 200 }"].map(|text| {
                fs::write(&source, text).unwrap();
                let mut names = None;
                with_unit(dir.path(), &compile, &[], |unit| {
                    let read = DepInfo::read("a.d: src/lib.rs\n\nsrc/lib.rs:\n", &Default::default()).unwrap();
                    let roots = unit.here.roots;
                    let sources = Sources::new("src/lib.rs", &read, &BTreeSet::new(), &Inputs::default(), roots);
                    names = unit.names(&sources).ok();
                });
                names.unwrap()
            });
            assert_ne!(names[0].placed, names[1].placed, "it is other code");
            names[0].shows != names[1].shows
        };
        assert!(!shows_it(&["--emit=link"]) && !shows_it(&["--emit=link", "-Copt-level=0"]));
        assert!(shows_it(&["--emit=link", "-Copt-level=3"]) && shows_it(&["-Copt-level=s", "--emit=link"]));
    }
}
