//! The files of a snapshot as the system finds them: in directories, and with links from one place to another.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use crate::Error;
use crate::needs::{Needs, Role, Says};
use crate::paths::{before, plain};
use crate::snapshot::{File, Kind};

/// Links in one path. The system does not follow more.
const MOST_LINKS: usize = 40;

/// Names that links give to what already has one. A net of links has more than anybody could look at.
const MOST_NAMES: usize = 50_000;

/// The files of a snapshot, in directories and with their links.
pub(crate) struct Tree<'a> {
    files: &'a [(Vec<u8>, File)],
    /// Where each link leads, as it is written there.
    links: HashMap<&'a [u8], &'a Path>,
}

/// A file, and the name by which somebody reads it.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Alias {
    pub name: PathBuf,
    pub says: Says,
    /// Which one of the files it is.
    pub at: usize,
}

impl<'a> Tree<'a> {
    /// What links need is where they lead.
    pub fn new(files: &'a [(Vec<u8>, File)], needs: &'a [Needs]) -> Self {
        let links = needs.iter().filter(|it| it.says == Says::Link);
        let target = |it: &'a Needs| Some((it.from.as_os_str().as_bytes(), &*it.paths.first()?.written));
        Self { files, links: links.filter_map(target).collect() }
    }

    pub fn has_links(&self) -> bool {
        !self.links.is_empty()
    }

    /// Where the system gets with a path, whatever links there are in it. Nowhere, if that is not in the worktree.
    pub fn follow(&self, path: &Path) -> Option<PathBuf> {
        let mut real = PathBuf::new();
        let mut rest: Vec<_> = path.components().rev().collect();
        let mut links = 0;
        while let Some(part) = rest.pop() {
            match part {
                Component::Normal(name) => {
                    real.push(name);
                    if let Some(target) = self.links.get(real.as_os_str().as_bytes()) {
                        links += 1;
                        real.pop();
                        rest.extend(target.components().rev());
                    }
                }
                Component::CurDir => {}
                Component::ParentDir if real.pop() => {}
                _ => return None,
            }
            if links > MOST_LINKS {
                return None;
            }
        }
        Some(real)
    }

    /// Whether there is a file at a path or below it, whatever links lead there.
    pub fn has(&self, path: &Path) -> bool {
        self.follow(path).is_some_and(|it| !self.at(&it).is_empty())
    }

    /// The file at a path without links, or all those below it.
    fn at(&self, path: &Path) -> Range<usize> {
        let path = path.as_os_str().as_bytes();
        let first = |from: &[u8]| self.files.partition_point(|(it, _)| it[..] < *from);
        let start = first(path);
        if path.is_empty() {
            return 0..self.files.len();
        }
        if self.files.get(start).is_some_and(|(it, _)| it == path) {
            return start..start + 1;
        }
        let below = [path, b"/"].concat();
        let start = first(&below);
        start..start + self.files[start..].partition_point(|(it, _)| it.starts_with(&below))
    }

    /// The files that Cargo reads by another name than their own: what is behind a link, and what a configuration
    /// includes. The new ones are those that nobody asked about yet.
    pub fn aliases(&self, needs: &[Needs], new: Range<usize>) -> Result<Vec<Alias>, Error> {
        let known: HashSet<_> = needs.iter().filter(|it| it.says == Says::Configuration).map(|it| &it.from).collect();
        let mut found: Vec<_> = needs[new.clone()].iter().flat_map(|it| self.included(&known, it)).collect();
        let mut names = found.len();
        let links = needs[new].iter().filter(|it| it.says == Says::Link);
        // The link, the name by which somebody gets there, and the directories that this has gone through.
        let mut next: Vec<_> = links.map(|it| (it.from.clone(), it.from.clone(), Vec::new())).collect();
        while let Some((link, name, mut through)) = next.pop() {
            // If it goes back to one of those directories, it would never end.
            let goes_on = |it: &PathBuf| through.len() < MOST_LINKS && !through.contains(it);
            let Some(real) = self.follow(&link).filter(goes_on) else { continue };
            through.push(real.clone());
            for at in self.at(&real) {
                let (path, file) = &self.files[at];
                let is_link = file.kind == Kind::Link;
                // Others cannot be anything for Cargo, unless it is the name of the link itself that says it.
                if !is_link && path[..] != *real.as_os_str().as_bytes() && !may_be_for_cargo(path) {
                    continue;
                }
                let path = Path::new(OsStr::from_bytes(path));
                let name = plain(&name.join(path.strip_prefix(&real).unwrap_or(path)));
                if is_link {
                    next.push((path.into(), name, through.clone()));
                } else if let Some(says) = Says::by_name(name.as_os_str().as_bytes()) {
                    found.push(Alias { name, says, at });
                } else {
                    continue;
                }
                names += 1;
                if names > MOST_NAMES {
                    return Err(too_many(&link));
                }
            }
        }
        if let Some(last) = found.last().filter(|_| names > MOST_NAMES) {
            return Err(too_many(&last.name));
        }
        found.retain(|it| self.files[it.at].1.kind.is_there());
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    /// The files that one includes, unless somebody has read them already.
    fn included(&self, known: &HashSet<&PathBuf>, from: &Needs) -> Vec<Alias> {
        let names = from.paths.iter().filter(|it| it.role == Role::Included).map(|it| plain(&it.place));
        let alias = |name: PathBuf| {
            let real = self.follow(&name)?;
            let at = self.at(&real).next().filter(|at| self.files[*at].0 == real.as_os_str().as_bytes())?;
            Some(Alias { name, says: Says::Configuration, at })
        };
        names.filter(|it| !known.contains(it)).filter_map(alias).collect()
    }
}

fn too_many(path: &Path) -> Error {
    Error::cannot_name(path.as_os_str().as_bytes(), "links give too many names to what is behind it")
}

/// Whether a file may be a manifest or a configuration, by the end of its name.
fn may_be_for_cargo(path: &[u8]) -> bool {
    before(path, b".toml").or_else(|| before(path, b"config")).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Format;

    /// A tree with these files and these links.
    fn with(files: &[&str], links: &[(&str, &str)], test: impl Fn(&Tree, &[Needs])) {
        let file = |kind| File { kind, content: Format::Sha1.name_bytes(b""), stat: None, unusual: None };
        let mut all: Vec<(Vec<u8>, File)> = files.iter().map(|it| ((*it).into(), file(Kind::File))).collect();
        all.extend(links.iter().map(|it| (it.0.into(), file(Kind::Link))));
        all.sort_by(|one, other| one.0.cmp(&other.0));
        let link = |(from, to): &(&str, &str)| Needs::read(Path::new(from), Says::Link, to.as_bytes());
        let needs: Vec<_> = links.iter().map(link).collect();
        test(&Tree::new(&all, &needs), &needs);
    }

    #[test]
    fn links_are_followed_as_the_system_does() {
        let links = [
            ("link", "a/deep"),
            ("a/up", "../b"),
            ("b/file", "./../a/deep/../file"),
            ("one", "two"),
            ("two", "one"),
            ("away", "../elsewhere"),
            ("whole", "/etc"),
            ("a/top", ".."),
        ];
        with(&["a/file", "a/deep/x", "a-b", "a.b/c", "b/y"], &links, |tree, _| {
            let follow = |path: &str| tree.follow(Path::new(path)).map(|it| it.display().to_string());
            for (path, expected) in [
                ("a/file", Some("a/file")),
                ("link/x", Some("a/deep/x")),
                ("link/../file", Some("a/file")),
                ("a/up/file", Some("a/file")),
                ("a/top/a/top/link/x", Some("a/deep/x")),
                ("a/top", Some("")),
                ("nothing/there", Some("nothing/there")),
                ("a/../..", None),
                ("one", None),
                ("away/x", None),
                ("whole", None),
                ("/a", None),
            ] {
                assert_eq!(follow(path).as_deref(), expected, "{path}");
            }
            let has = |path: &str| tree.has(Path::new(path));
            assert!(has("a") && has("link") && has("a/up") && has("a.b") && has("a-b") && has(""));
            assert!(!has("a-") && !has("a/de") && !has("b/file/x") && !has("one") && !has("c"));
        });
    }

    #[test]
    fn a_name_has_no_more_links_than_the_system_follows() {
        // From each directory to the next one.
        let links: Vec<_> = (0..90).map(|it| (format!("d{it}/x"), format!("../d{}", it + 1))).collect();
        let links: Vec<_> = links.iter().map(|(from, to)| (&**from, &**to)).collect();
        with(&["d90/Cargo.toml"], &links, |tree, needs| {
            let found = tree.aliases(needs, 0..needs.len()).unwrap();
            let links = |it: &Alias| it.name.iter().filter(|it| *it == "x").count();
            assert_eq!(found.iter().map(links).max(), Some(MOST_LINKS));
            assert_eq!(found.len(), MOST_LINKS);
        });
    }

    #[test]
    fn many_links_are_not_a_net() {
        let links: Vec<_> = (0..=MOST_NAMES).map(|it| format!("licenses/{it}")).collect();
        let links: Vec<_> = links.iter().map(|it| (&**it, "../LICENSE")).collect();
        with(&["LICENSE"], &links, |tree, needs| {
            assert_eq!(tree.aliases(needs, 0..needs.len()).unwrap(), []);
        });
    }

    #[test]
    fn many_files_behind_many_links_do_not_take_forever() {
        let files: Vec<_> = (0..400).map(|it| format!("crates/{it}/Cargo.toml")).collect();
        let files: Vec<_> = files.iter().map(|it| &**it).collect();
        let links: Vec<_> = (0..400).map(|it| format!("examples/{it}")).collect();
        let links: Vec<_> = links.iter().map(|it| (&**it, "../crates")).collect();
        with(&files, &links, |tree, needs| assert!(tree.aliases(needs, 0..needs.len()).is_err()));
        with(&files, &links[..100], |tree, needs| {
            assert_eq!(tree.aliases(needs, 0..needs.len()).unwrap().len(), 100 * files.len());
        });
    }

    #[test]
    fn a_net_of_links_does_not_take_forever() {
        let names: Vec<_> = (0..12).map(|it| format!("d{it}")).collect();
        let links: Vec<_> = names.iter().flat_map(|from| names.iter().map(move |to| (from, to))).collect();
        let links: Vec<_> = links.into_iter().map(|(from, to)| (format!("{from}/{to}"), format!("../{to}"))).collect();
        let links: Vec<_> = links.iter().map(|(from, to)| (&**from, &**to)).collect();
        with(&["d3/Cargo.toml"], &links, |tree, needs| {
            let said = tree.aliases(needs, 0..needs.len()).unwrap_err().to_string();
            assert!(said.ends_with("links give too many names to what is behind it"), "{said}");
        });
        // One of these leads to the directory where it is, so there is a second way to each of the others.
        with(&["d3/Cargo.toml"], &links[..12], |tree, needs| {
            let found = tree.aliases(needs, 0..needs.len()).unwrap();
            let names: Vec<_> = found.iter().map(|it| it.name.to_str().unwrap()).collect();
            assert_eq!(names, ["d0/d0/d3/Cargo.toml", "d0/d3/Cargo.toml"]);
        });
    }
}
