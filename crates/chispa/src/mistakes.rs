//! What the shared cache was wrong about, for whoever got answers with it.
//!
//! Whoever confirms compiles a few of its results again. If one is not right, nobody knows what else had to do with it,
//! so no answer from before counts, not even those that stock Rust gave: it had the same cache. From then on every
//! question has another name, and it stays, also when somebody has the package shared again. Everybody who was here
//! hears of it once.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use std::{fs, io};

use chispa_cache::Wrong;
use chispa_process::files::if_there;
use chispa_verdict::journal;
use chispa_verdict::time::Time;
use chispa_verdict::verdict::Digest;
use serde::{Deserialize, Serialize};

use crate::notes;

/// A package about which the shared cache was wrong.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Mistake {
    /// When somebody found out.
    pub found: Time,
    /// The package.
    pub package: String,
    /// Which version of it.
    pub version: String,
    /// What happened, for a person.
    pub report: PathBuf,
}

impl TryFrom<Wrong> for Mistake {
    type Error = io::Error;

    /// Somebody may have taken the report away. If we cannot look at it now, another date would be another mistake.
    fn try_from(it: Wrong) -> io::Result<Self> {
        let found = if_there(fs::metadata(&it.report).and_then(|it| it.modified()))?.unwrap_or(UNIX_EPOCH);
        Ok(Self { found: found.into(), package: it.package, version: it.version, report: it.report })
    }
}

/// All that there have been, and which of them are known in one worktree.
pub struct Mistakes {
    list: PathBuf,
    /// What we keep about the worktree.
    worktree: PathBuf,
}

impl Mistakes {
    /// The list is in this file, which does not have to exist. What we keep about the worktree is in this directory.
    pub fn open(list: PathBuf, worktree: PathBuf) -> Self {
        Self { list, worktree }
    }

    /// All that there have been, with those of the caches in these directories that nobody had seen until now.
    pub fn look<'a>(&self, caches: impl IntoIterator<Item = &'a Path>) -> io::Result<BTreeSet<Mistake>> {
        let mut all: BTreeSet<_> = journal::read(&self.list)?.into_iter().collect();
        for cache in caches {
            for wrong in chispa_cache::wrong(cache)? {
                let mistake = Mistake::try_from(wrong)?;
                if all.insert(mistake.clone()) {
                    journal::append(&self.list, &mistake)?;
                }
            }
        }
        Ok(all)
    }

    /// Those that nobody has told in this worktree. Whoever comes later has no answer from before.
    pub fn untold(&self, all: &BTreeSet<Mistake>) -> Vec<Mistake> {
        let told = notes::read::<BTreeSet<Mistake>>(&self.told());
        let came = fs::metadata(&self.worktree).and_then(|it| it.created()).map_or(UNIX_EPOCH.into(), Time::from);
        let is_new = |it: &&Mistake| told.as_ref().map_or(it.found >= came, |told| !told.contains(it));
        all.iter().filter(is_new).cloned().collect()
    }

    /// From now on all of these are known here.
    pub fn tell(&self, all: &BTreeSet<Mistake>) -> io::Result<()> {
        if self.untold(all).is_empty() {
            return Ok(());
        }
        notes::write(&self.told(), all)
    }

    fn told(&self) -> PathBuf {
        self.worktree.join("mistakes")
    }
}

/// The name of all of them, or nothing if the cache has always been right as far as anybody knows.
pub fn name(all: &BTreeSet<Mistake>) -> Option<Digest> {
    (!all.is_empty()).then(|| blake3::hash(format!("{all:?}").as_bytes()).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Place(tempfile::TempDir);

    impl Place {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        /// What somebody in this worktree sees.
        fn worktree(&self, name: &str) -> Mistakes {
            fs::create_dir_all(self.0.path().join(name)).unwrap();
            Mistakes::open(self.0.path().join("list"), self.0.path().join(name))
        }

        fn look(&self) -> BTreeSet<Mistake> {
            self.worktree("one").look([self.0.path()]).unwrap()
        }

        fn folder(&self, package: &str) -> PathBuf {
            self.0.path().join("wrong").join(package).join("0.1.0-0123456789abcdef")
        }

        fn is_wrong_about(&self, package: &str) {
            fs::create_dir_all(self.folder(package)).unwrap();
            fs::write(self.folder(package).join("report.txt"), "").unwrap();
        }
    }

    fn packages<'a>(of: impl IntoIterator<Item = &'a Mistake>) -> Vec<&'a str> {
        of.into_iter().map(|it| &*it.package).collect()
    }

    #[test]
    fn as_long_as_the_cache_is_right_nothing_changes() {
        let place = Place::new();
        assert_eq!(name(&place.look()), None);
        assert_eq!(place.worktree("one").untold(&place.look()), []);
        place.worktree("one").tell(&place.look()).unwrap();
        assert!(!place.0.path().join("list").exists() && !place.0.path().join("one/mistakes").exists());
    }

    #[test]
    fn if_we_cannot_look_nobody_says_that_all_is_well() {
        let place = Place::new();
        assert!(place.worktree("one").look([Path::new("no\0where")]).is_err());
        let report = |name: &str| Wrong { package: "mid".into(), version: "0.1.0".into(), report: name.into() };
        assert!(Mistake::try_from(report("no\0where")).is_err());
        assert_eq!(Mistake::try_from(report("/not/there")).unwrap().found, UNIX_EPOCH.into());
    }

    #[test]
    fn what_was_answered_before_a_mistake_never_counts_again() {
        let place = Place::new();
        place.is_wrong_about("mid");
        let first = place.look();
        assert_eq!(packages(&first), ["mid"]);
        assert!(name(&first).is_some());
        assert_eq!(place.look(), first);
        // Somebody wants it shared again.
        fs::remove_dir_all(place.folder("mid")).unwrap();
        assert_eq!(place.look(), first);
        // And it goes wrong once more.
        std::thread::sleep(std::time::Duration::from_millis(20));
        place.is_wrong_about("mid");
        assert_eq!(packages(&place.look()), ["mid", "mid"]);
        assert_ne!(name(&place.look()), name(&first));
    }

    #[test]
    fn everybody_who_was_here_hears_of_it_once() {
        let place = Place::new();
        let [one, two] = ["one", "two"].map(|it| place.worktree(it));
        place.is_wrong_about("mid");
        let all = place.look();
        assert_eq!(packages(&one.untold(&all)), ["mid"]);
        one.tell(&all).unwrap();
        assert_eq!(one.untold(&all), []);
        assert_eq!(packages(&two.untold(&all)), ["mid"]);

        std::thread::sleep(std::time::Duration::from_millis(20));
        let three = place.worktree("three");
        assert_eq!(three.untold(&all), [], "nobody has answered anything there");
        place.is_wrong_about("leaf");
        let all = place.look();
        for (worktree, news) in [(one, vec!["leaf"]), (two, vec!["mid", "leaf"]), (three, vec!["leaf"])] {
            assert_eq!(packages(&worktree.untold(&all)), news);
        }
    }
}
