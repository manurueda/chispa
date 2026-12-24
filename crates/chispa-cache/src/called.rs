//! Places that are called after a worktree.
//!
//! Next to `work/one` there can be a `work/one.txt`, and a `one` in some folder far away. Whoever looks there from
//! `work/two` looks for another one. We see which place it was, and not where they got its name, so we compare the
//! words.

use std::ffi::OsStr;
use std::path::Path;

/// The folders on the way to a directory, and that one too, whose names are in the name of a place outside. The folders
/// that both are in do not count for the place, and it does not matter how the words are joined or written. A name
/// without letters and digits could be in any place, because we do not look at the rest.
pub(crate) fn names_in<'a>(place: &Path, directory: &'a Path) -> Vec<&'a str> {
    let shared = place.iter().zip(directory).take_while(|(one, other)| one == other).count();
    let place: Vec<_> = place.iter().skip(shared).flat_map(words).collect();
    let is_there = |name: &&str| {
        let name = words(name.as_ref()).concat();
        name.is_empty() || (0..place.len()).any(|at| begins_with(&place[at..], &name))
    };
    directory.iter().filter_map(OsStr::to_str).filter(|it| *it != "/").filter(is_there).collect()
}

/// The way to a directory, where only the folders with this name can be seen. Whoever has the same one and takes a name
/// from there gets this one too.
pub(crate) fn where_is(name: &str, directory: &Path) -> String {
    let steps = directory.iter().map(|it| if it == name { name } else { "*" });
    steps.collect::<Vec<_>>().join("/")
}

/// The words in a name, without what joins them.
fn words(name: &OsStr) -> Vec<String> {
    let name = name.to_string_lossy().to_lowercase();
    name.split(|it: char| !it.is_alphanumeric()).filter(|it| !it.is_empty()).map(str::to_owned).collect()
}

/// Whether the first ones of these words, or all of them, are the whole name.
fn begins_with(words: &[String], name: &str) -> bool {
    let mut left = name;
    let lefts = words.iter().map_while(|word| {
        left = left.strip_prefix(word.as_str())?;
        Some(left)
    });
    lefts.into_iter().any(str::is_empty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_can_have_the_name_of_a_worktree_in_many_ways() {
        let one = "/home/me/dev/one";
        for place in ["/home/me/dev/one.txt", "/home/me/dev/data/one", "/home/me/dev/test-one/x", "/tmp/One_1.sock"] {
            assert_eq!(names_in(Path::new(place), Path::new(one)), ["one"], "{place}");
        }
        for place in ["/home/me/dev/none", "/home/me/dev/one1", "/home/me/dev/two.txt", "/home/me/dev", "/tmp/o/n/x"] {
            assert_eq!(names_in(Path::new(place), Path::new(one)), [""; 0], "{place}");
        }
        for place in ["/tmp/feature-x", "/tmp/a.feature_x.lock", "/tmp/featureX/y", "/tmp/feature/x"] {
            assert_eq!(names_in(Path::new(place), Path::new("/home/me/feature-x")), ["feature-x"], "{place}");
        }
        assert_eq!(names_in(Path::new("/tmp/feature"), Path::new("/home/me/feature-x")), [""; 0], "only a part of it");
        assert_eq!(names_in(Path::new("/tmp/_.txt"), Path::new("/home/me/_")), ["_"], "it has no words");
    }

    #[test]
    fn the_name_can_be_that_of_a_folder_above() {
        let repo = Path::new("/home/me/.tool/worktrees/3f2a/repo");
        assert_eq!(names_in(Path::new("/home/me/.tool/locks/3f2a"), repo), ["3f2a"]);
        assert_eq!(names_in(Path::new("/tmp/-home-me--tool-worktrees-3f2a-repo/x"), repo).len(), 6);
        assert_eq!(names_in(Path::new("/home/me/.config/tool"), repo), [".tool"], "the project of all of them");
    }

    #[test]
    fn a_name_is_the_same_for_those_that_have_it_in_the_same_place() {
        let of = |directory: &str| where_is("dev", Path::new(directory));
        assert_eq!(of("/home/me/dev/one"), "*/*/*/dev/*");
        assert_eq!(of("/home/me/dev/one"), of("/home/me/dev/two"));
        for other in ["/home/me/dev", "/home/me/dev/deep/two", "/home/me/work/two", "/dev/home/me/two"] {
            assert_ne!(of("/home/me/dev/one"), of(other), "{other}");
        }
    }
}
