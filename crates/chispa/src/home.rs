//! Where Chispa keeps its things. In a project there is only what the engines build (`place`).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::{fs, iter};

use chispa_cache::review;
use chispa_snapshot::{Error, Worktree};

/// The directories of one user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    /// Verdicts and the ledger. If it is deleted, trust starts from zero.
    pub state: PathBuf,
    /// Shadow copies and compiled results. If it is deleted, they are made again.
    pub cache: PathBuf,
    /// The home of everybody, if this one is only for a worktree [under review](crate::review).
    everybody: Option<Box<Home>>,
}

impl Home {
    /// The home of everybody, in these two directories.
    pub fn new(state: PathBuf, cache: PathBuf) -> Self {
        Self { state, cache, everybody: None }
    }

    /// What happens in each worktree, in a directory for each one.
    pub fn worktrees(&self) -> PathBuf {
        self.state.join("worktrees")
    }

    /// Where stock Rust confirms, in a copy of each worktree.
    pub fn copies(&self) -> PathBuf {
        self.cache.join("copies")
    }

    /// Where our own engine and those of others build if they cannot do it in the project, in a directory for each
    /// worktree. Wherever they build, that directory says who is doing it.
    pub fn quick(&self) -> PathBuf {
        self.cache.join("quick")
    }

    /// Finds them from the variables of a user. `CHISPA_HOME` puts everything in one place, and `CHISPA_CACHE_DIR`
    /// moves only what can be made again, for example to a faster disk.
    pub fn find(variable: impl Fn(&str) -> Option<OsString>) -> Result<Self, String> {
        let directory = |name: &str| match variable(name).filter(|it| !it.is_empty()).map(PathBuf::from) {
            Some(path) if path.is_relative() => Err(format!("{name} has to be a whole path, not {}", path.display())),
            path => Ok(path),
        };
        let nowhere = "HOME is not set, so there is nowhere to keep anything";
        directory(chispa_cache::CACHE_DIR_VARIABLE)?;
        let state = match directory("CHISPA_HOME")? {
            Some(home) => home.join("state"),
            None if cfg!(target_os = "macos") => {
                directory("HOME")?.ok_or(nowhere)?.join("Library/Application Support/chispa")
            }
            None => match directory("XDG_STATE_HOME")? {
                Some(state) => state.join("chispa"),
                None => directory("HOME")?.ok_or(nowhere)?.join(".local/state/chispa"),
            },
        };
        // What rustc's wrapper keeps is there too, and it has to find it by itself.
        let cache = chispa_cache::directory(variable).ok_or(nowhere)?;
        Ok(Self::new(state, cache))
    }

    /// The same one, if nobody else can change what is in it. If it is not there, this does not create it.
    pub fn checked(self) -> Result<Self, String> {
        [&self.state, &self.cache].into_iter().try_for_each(|it| chispa_cache::check(it))?;
        Ok(self)
    }

    /// The home of a worktree under review, below this one. It is created if it is not there.
    pub fn apart(self, worktree: &Worktree) -> Result<Self, Error> {
        let place = |it: &Path| worktree.place_in(&it.join(review::FOLDER));
        Ok(Self { state: place(&self.state)?, cache: place(&self.cache)?, everybody: Some(Box::new(self)) })
    }

    /// Whether it is only for a worktree under review.
    pub fn is_under_review(&self) -> bool {
        self.everybody.is_some()
    }

    /// What is about the whole machine is here: whose turn it is, and what has a limit.
    pub fn of_everybody(&self) -> &Self {
        self.everybody.as_deref().unwrap_or(self)
    }

    /// The caches that what is built here may have come from: its own, and the one of everybody.
    pub fn caches(&self) -> impl Iterator<Item = &Path> {
        iter::successors(Some(self), |it| it.everybody.as_deref()).map(|it| &*it.cache)
    }

    /// This one, and those of the worktrees under review.
    pub fn all(&self) -> Vec<Self> {
        let entries = fs::read_dir(self.cache.join(review::FOLDER)).into_iter().flatten().flatten();
        let names = entries.filter(|it| it.path().is_dir()).map(|it| it.file_name());
        let below = |it: &Path, name: &OsStr| it.join(review::FOLDER).join(name);
        let reviews = names.map(|it| Self::new(below(&self.state, &it), below(&self.cache, &it)));
        iter::once(self.clone()).chain(reviews).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(variables: &[(&str, &str)]) -> Result<Home, String> {
        Home::find(|name| variables.iter().find(|it| it.0 == name).map(|it| it.1.into()))
    }

    #[test]
    fn one_variable_moves_everything() {
        let home = find(&[("CHISPA_HOME", "/elsewhere"), ("HOME", "/home/me")]).unwrap();
        assert_eq!(home, Home::new("/elsewhere/state".into(), "/elsewhere/cache".into()));
        let moved = find(&[("CHISPA_HOME", "/elsewhere"), ("CHISPA_CACHE_DIR", "/fast")]).unwrap();
        assert_eq!(moved, Home { cache: "/fast".into(), ..home });
    }

    #[test]
    fn each_system_has_its_customs() {
        let home = find(&[("HOME", "/home/me")]).unwrap();
        let (state, cache) = if cfg!(target_os = "macos") {
            ("/home/me/Library/Application Support/chispa", "/home/me/Library/Caches/chispa")
        } else {
            ("/home/me/.local/state/chispa", "/home/me/.cache/chispa")
        };
        assert_eq!((home.state.as_path(), home.cache.as_path()), (Path::new(state), Path::new(cache)));
    }

    #[test]
    fn what_is_built_under_review_can_come_from_the_cache_of_everybody() {
        let home = Home::new("/state".into(), "/cache".into());
        assert_eq!(home.caches().collect::<Vec<_>>(), [Path::new("/cache")]);
        let review = Home { cache: "/cache/review/it".into(), everybody: Some(Box::new(home.clone())), ..home };
        assert_eq!(review.caches().collect::<Vec<_>>(), [Path::new("/cache/review/it"), Path::new("/cache")]);
    }

    #[test]
    fn without_a_home_it_says_so() {
        assert!(find(&[]).unwrap_err().contains("HOME"));
        assert!(find(&[("HOME", "")]).unwrap_err().contains("HOME"));
        for name in ["CHISPA_HOME", "CHISPA_CACHE_DIR"] {
            assert!(find(&[(name, "relative"), ("HOME", "/home/me")]).unwrap_err().contains(name));
        }
    }
}
