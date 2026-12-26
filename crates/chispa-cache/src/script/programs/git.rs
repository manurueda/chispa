//! Git, where there is nothing for it.
//!
//! Some scripts bring their sources with it when they are in a repository. In what comes from a registry there is none,
//! and there all that Git does is say so.

use std::path::Path;

use super::super::log::Start;
use super::super::looked::Looks;
use crate::arguments::Reason;

/// What it only does in a repository.
const NEEDS_ONE: &[&str] = &["describe", "log", "rev-parse", "show", "status", "submodule"];

/// Variables that say where the repository is.
const NAMES_ONE: &[&str] = &["GIT_DIR", "GIT_WORK_TREE"];
/// And those that say in which language it complains.
const SPEAKS: &[&str] = &["LANG", "LANGUAGE", "LC_ALL", "LC_MESSAGES"];

/// Adds that there is no repository. It is an error if there is one.
pub(super) fn follow(start: &Start, folder: &Path, looks: &mut Looks) -> Result<(), Reason> {
    let reason = || format!("it runs git {}", start.words.join(" "));
    NAMES_ONE.iter().chain(SPEAKS).for_each(|it| looks.asks_for(it));
    let is_named = NAMES_ONE.iter().any(|it| looks.is_given(start, it));
    let needs_one = start.words.first().is_some_and(|it| NEEDS_ONE.contains(&it.as_str()));
    if is_named || !needs_one {
        return Err(reason());
    }
    folder.ancestors().try_for_each(|it| looks.misses(&it.join(".git"))).map_err(|_| reason())
}

#[cfg(test)]
mod tests {
    use super::super::super::bench::{Bench, OUT, PACKAGE, ran, start};
    use super::super::super::log::Acts;
    use super::super::super::looked::Looked;
    use super::*;

    fn follow(bench: &Bench, words: &str, given: &[&str], more: &[(&str, &str)]) -> Result<Looked, Reason> {
        let given = given.iter().map(|it| it.to_string()).collect();
        let acts = Acts { starts: vec![Start { given, ..start("git", words) }], ..Acts::default() };
        bench.at("one", more, |places, here| Looked::take(&ran(Acts::default()), &acts, places, here).map(|it| it.0))
    }

    #[test]
    fn where_there_is_no_repository_it_only_says_so() {
        let bench = Bench::new();
        let looked = follow(&bench, "submodule update --init", &[], &[]).unwrap();
        let state = |more: &[(&str, &str)]| bench.at("two", more, |places, here| looked.state(places, here));
        let before = state(&[]);
        for variable in [("GIT_DIR", "/w/.git"), ("GIT_WORK_TREE", "/w"), ("LANG", "es_ES.UTF-8")] {
            assert_ne!(state(&[variable]), before, "{variable:?}");
        }
        for repository in [PACKAGE, "cargo"] {
            bench.write(&format!("{repository}/.git/HEAD"), "");
            assert_ne!(state(&[]), before, "{repository}");
            assert!(follow(&bench, "submodule update --init", &[], &[]).is_err(), "{repository}");
            std::fs::remove_dir_all(bench.path(repository).join(".git")).unwrap();
        }
        assert_eq!(state(&[]), before);
    }

    #[test]
    fn what_it_does_anywhere_is_not_followed() {
        let bench = Bench::new();
        for words in ["clone https://example.invalid/a", "init", "--version", "", "-C /w log"] {
            assert!(follow(&bench, words, &[], &[]).unwrap_err().contains("it runs git"), "{words}");
        }
        assert!(follow(&bench, "log", &["LANG=C", "GIT_DIR=/a=b/.git"], &[]).is_err());
        assert!(follow(&bench, "log", &[], &[("GIT_WORK_TREE", "/w")]).is_err());
        let there = Start { folder: Some(bench.text(&format!("one/{OUT}"))), ..start("git", "log") };
        bench.write("one/.git", "gitdir: /w/.git/worktrees/one");
        let acts = Acts { starts: vec![there], ..Acts::default() };
        let why =
            bench.at("one", &[], |places, here| Looked::take(&ran(Acts::default()), &acts, places, here).unwrap_err());
        assert!(why.contains("it runs git log"), "{why}");
    }
}
