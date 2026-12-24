//! Which path is which, and whose.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Component, Path, PathBuf};

/// The links that every Mac has, which are in the way of the temporary directories.
const LINKS_OF_THE_SYSTEM: [(&str, &str); 3] =
    [("/tmp", "private/tmp"), ("/var", "private/var"), ("/etc", "private/etc")];

/// More links than this in a path are a circle.
const MOST_LINKS: usize = 32;

/// What some programs have made up to some point of the log.
pub(crate) struct Paths {
    /// Their own directories, from the start.
    own: HashSet<PathBuf>,
    /// What they made or removed, and the first time that they did. What is below is theirs too.
    made: HashMap<PathBuf, Change>,
    /// The links that they made, and where each one leads.
    links: HashMap<PathBuf, PathBuf>,
}

/// Something that they did with a path.
#[derive(Clone, Copy)]
pub(crate) struct Change {
    pub how: How,
    /// Where the log ended before it, and where the line is that says it. It happened in between.
    pub since: u32,
    pub at: u32,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum How {
    /// There was nothing before.
    Appears,
    Changes,
    GoesAway,
}

/// A path that says the same in one way only.
#[derive(Debug, PartialEq)]
pub(crate) struct Plain {
    pub path: PathBuf,
    /// Folders that it only goes through, because after them there is `..`.
    pub folders: Vec<PathBuf>,
    /// Links that it goes through for the same reason. The programs did not make them.
    pub links: Vec<PathBuf>,
}

impl Paths {
    pub fn new(own: &[PathBuf]) -> Self {
        let mut paths = Self { own: HashSet::new(), made: HashMap::new(), links: HashMap::new() };
        for folder in own {
            // As they say it, and as the system does if it is still there.
            paths.own.insert(paths.plain(folder, true).path);
            paths.own.extend(folder.canonicalize());
        }
        paths
    }

    /// Follows the links that the programs made, and those of the system. If the path itself is one, only if
    /// `follows_last`.
    pub fn plain(&self, path: &Path, follows_last: bool) -> Plain {
        let mut plain = Plain { path: PathBuf::from("/"), folders: Vec::new(), links: Vec::new() };
        let mut rest = parts(path);
        let mut followed = 0;
        while let Some(part) = rest.pop() {
            let target = if part == "/" {
                plain.path = PathBuf::from("/");
                None
            } else if part == ".." {
                let link = fs::read_link(&plain.path).ok().inspect(|_| {
                    plain.links.push(plain.path.clone());
                    // Later, from where it leads.
                    rest.push(part);
                });
                if link.is_none() {
                    plain.folders.push(plain.path.clone());
                    plain.path.pop();
                }
                link
            } else {
                plain.path.push(part);
                self.link_at(&plain.path).filter(|_| follows_last || !rest.is_empty())
            };
            if let Some(target) = target
                && followed < MOST_LINKS
            {
                followed += 1;
                plain.path.pop();
                rest.extend(parts(&target));
            }
        }
        plain
    }

    fn link_at(&self, path: &Path) -> Option<PathBuf> {
        let of_the_system = LINKS_OF_THE_SYSTEM.iter().find(|(link, _)| path == Path::new(link));
        of_the_system.map(|(_, target)| PathBuf::from(target)).or_else(|| self.links.get(path).cloned())
    }

    /// Whether they had made it, or removed it, before that point of the log.
    pub fn are_theirs(&self, path: &Path, since: u32) -> bool {
        path.ancestors().any(|it| self.own.contains(it) || self.made.get(it).is_some_and(|made| made.at < since))
    }

    /// From then on it is theirs. If it was a link, it is not one any more.
    pub fn make(&mut self, path: &Path, change: Change) {
        self.links.remove(path);
        self.made.entry(path.into()).or_insert(change);
    }

    /// What made it theirs, or a folder where it is.
    pub fn first_change(&self, path: &Path) -> Option<&Change> {
        path.ancestors().filter_map(|it| self.made.get(it)).min_by_key(|it| it.at)
    }

    /// What is in `path` can also be reached from here.
    pub fn link(&mut self, link: &Path, target: PathBuf) {
        self.links.insert(link.into(), target);
    }

    /// Whether a path is a link that they made.
    pub fn is_link(&self, path: &Path) -> bool {
        self.links.contains_key(path)
    }

    /// Takes away the links that there are in a path or below, to put them in another place.
    pub fn take_links(&mut self, from: &Path) -> Vec<(PathBuf, PathBuf)> {
        self.links.extract_if(|link, _| link.starts_with(from)).collect()
    }

    /// Puts below `to` the links that were below `from`.
    pub fn put_links(&mut self, links: Vec<(PathBuf, PathBuf)>, from: &Path, to: &Path) {
        for (link, target) in links {
            // To join nothing would leave a slash at the end.
            let new = match link.strip_prefix(from) {
                Ok(rest) if !rest.as_os_str().is_empty() => to.join(rest),
                _ => to.into(),
            };
            self.links.insert(new, target);
        }
    }
}

/// The parts of a path, from the last to the first.
fn parts(path: &Path) -> Vec<OsString> {
    let part = |it: Component| match it {
        Component::CurDir => None,
        it => Some(it.as_os_str().to_owned()),
    };
    path.components().rev().filter_map(part).collect()
}

/// Whether it is a device that says nothing about the machine. The terminal belongs to whoever starts the programs,
/// like their standard input.
pub(crate) fn is_harmless_device(path: &Path) -> bool {
    let Ok(device) = path.strip_prefix("/dev") else { return false };
    let harmless = ["null", "zero", "random", "urandom", "fd", "stdin", "stdout", "stderr", "tty"];
    device.iter().next().is_some_and(|first: &OsStr| harmless.iter().any(|it| first == *it))
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    use std::os::unix::fs::symlink;

    use super::*;

    fn plain(paths: &Paths, path: &str) -> String {
        paths.plain(Path::new(path), true).path.to_str().unwrap().into()
    }

    #[test]
    fn a_path_says_the_same_in_one_way_only() {
        let paths = Paths::new(&[]);
        for (path, expected) in [
            ("/a/b", "/a/b"),
            ("//a/.//b/", "/a/b"),
            ("/a/b/.", "/a/b"),
            ("/no/../a", "/a"),
            ("/../a", "/a"),
            ("/", "/"),
            ("/tmp/a", "/private/tmp/a"),
            ("/var/../etc", "/private/etc"),
            ("/private/tmp/a", "/private/tmp/a"),
            ("/a/tmp", "/a/tmp"),
        ] {
            assert_eq!(plain(&paths, path), expected, "{path}");
        }
    }

    #[test]
    fn what_a_path_goes_through_counts_only_if_the_path_depends_on_it() {
        let paths = Paths::new(&[]);
        assert_eq!(paths.plain(Path::new("/no/no/../a"), true).folders, [Path::new("/no/no")]);
        assert!(paths.plain(Path::new("/no/no/a"), true).folders.is_empty());
    }

    #[test]
    fn a_link_that_they_made_leads_to_its_target() {
        let mut paths = Paths::new(&[]);
        paths.link(Path::new("/a/link"), "../b".into());
        paths.link(Path::new("/b/other"), "/c".into());
        assert_eq!(plain(&paths, "/a/link/other/d"), "/c/d");
        assert_eq!(plain(&paths, "/a/link"), "/b");
        assert_eq!(paths.plain(Path::new("/a/link"), false).path, Path::new("/a/link"));
        assert!(paths.is_link(Path::new("/a/link")) && !paths.is_link(Path::new("/b")));
        // It is something else now.
        paths.make(Path::new("/a/link"), Change { how: How::Changes, since: 0, at: 1 });
        assert_eq!(plain(&paths, "/a/link/other/d"), "/a/link/other/d");
    }

    #[test]
    fn links_in_a_circle_do_not_go_on_for_ever() {
        let mut paths = Paths::new(&[]);
        paths.link(Path::new("/a"), "/b".into());
        paths.link(Path::new("/b"), "/a".into());
        assert!(["/a/c", "/b/c"].contains(&plain(&paths, "/a/c").as_str()));
    }

    #[test]
    fn links_move_with_their_folder() {
        let mut paths = Paths::new(&[]);
        for link in ["/a/one", "/a/b/two", "/ab"] {
            paths.link(Path::new(link), "/target".into());
        }
        let links = paths.take_links(Path::new("/a"));
        assert_eq!(links.len(), 2);
        paths.put_links(links, Path::new("/a"), Path::new("/new"));
        let links = paths.take_links(Path::new("/new/one"));
        paths.put_links(links, Path::new("/new/one"), Path::new("/alone"));
        for (path, expected) in
            [("/new/b/two", "/target"), ("/alone", "/target"), ("/ab", "/target"), ("/a/one", "/a/one")]
        {
            assert_eq!(plain(&paths, path), expected, "{path}");
        }
        // To join nothing would have left a slash.
        assert!(paths.is_link(Path::new("/alone")) && !paths.links.keys().any(|it| it.as_os_str() == "/alone/"));
    }

    // Elsewhere the temporary directory is in `/tmp`, and for us that is a link.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_link_that_was_there_before_is_followed_to_go_up_from_it() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        fs::create_dir_all(folder.join("a/b")).unwrap();
        symlink("a/b", folder.join("link")).unwrap();
        let plain = Paths::new(&[]).plain(&folder.join("link/../c"), true);
        let expected =
            Plain { path: folder.join("a/c"), folders: vec![folder.join("a/b")], links: vec![folder.join("link")] };
        assert_eq!(plain, expected);
    }

    #[test]
    fn what_they_make_is_theirs_from_then_on() {
        let mut paths = Paths::new(&["/tmp/own".into()]);
        for at in [100, 200] {
            paths.make(Path::new("/a"), Change { how: How::Appears, since: 90, at });
        }
        for (path, since, expected) in [
            ("/a", 99, false),
            ("/a", 100, false),
            ("/a", 101, true),
            ("/a/b/c", 101, true),
            ("/ab", 101, false),
            ("/", 101, false),
            ("/private/tmp/own/a", 0, true),
            ("/private/tmp", 0, false),
        ] {
            assert_eq!(paths.are_theirs(Path::new(path), since), expected, "{path} {since}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_folder_of_their_own_has_all_its_names() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        fs::create_dir(folder.join("real")).unwrap();
        symlink("real", folder.join("link")).unwrap();
        let paths = Paths::new(&[folder.join("link")]);
        for name in ["link/a", "real/a"] {
            assert!(paths.are_theirs(&folder.join(name), 0), "{name}");
        }
    }

    #[test]
    fn some_devices_say_nothing() {
        for (device, expected) in [
            ("/dev/null", true),
            ("/dev/fd/3", true),
            ("/dev/tty", true),
            ("/dev", false),
            ("/dev/ttys001", false),
            ("/dev/nullable", false),
            ("/null", false),
            ("/a/dev/null", false),
        ] {
            assert_eq!(is_harmless_device(Path::new(device)), expected, "{device}");
        }
    }
}
