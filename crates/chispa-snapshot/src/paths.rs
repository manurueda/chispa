//! Paths by their letters.
//!
//! Cargo takes the dots out of a path without looking at the disk. If there is a link in it, that is not where the
//! system would go.

use std::path::{Component, Path, PathBuf};

/// A path without dots, except for those at its start that lead further up.
pub(crate) fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if plain.file_name().is_some() => _ = plain.pop(),
            // There is nothing above the top of the disk.
            Component::ParentDir if plain.has_root() => {}
            part => plain.push(part),
        }
    }
    plain
}

/// The same for a path from the top of a worktree, if it does not leave it.
pub(crate) fn inside(path: &Path) -> Option<PathBuf> {
    let leaves = |it: &Path| matches!(it.components().next(), Some(Component::ParentDir | Component::RootDir));
    Some(plain(path)).filter(|it| !leaves(it))
}

/// What comes before the end of a path, if this is its end. Capital letters make no difference, because on many disks
/// Cargo finds a `cargo.toml` too.
pub(crate) fn before<'a>(path: &'a [u8], end: &[u8]) -> Option<&'a [u8]> {
    let (start, rest) = path.split_at(path.len().checked_sub(end.len())?);
    rest.eq_ignore_ascii_case(end).then_some(start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_go_away_unless_they_lead_further_up() {
        for (path, expected) in [
            ("a/./b//c", "a/b/c"),
            ("a/b/../../c", "c"),
            ("a/..", ""),
            ("../a/../../b", "../../b"),
            ("./..", ".."),
            ("/a/../../../b", "/b"),
            ("/", "/"),
            ("", ""),
        ] {
            // Two paths with other slashes are the same path, and here they have to be the same text.
            assert_eq!(plain(Path::new(path)).as_os_str(), expected, "{path}");
        }
        let is_inside = |path: &str| inside(Path::new(path)).is_some();
        assert!(is_inside("a/../b") && is_inside("a/..") && is_inside(""));
        assert!(!is_inside("a/../..") && !is_inside("../work/a") && !is_inside("/a"));
    }

    #[test]
    fn capital_letters_make_no_difference_at_the_end() {
        assert_eq!(before(b"a/cargo.TOML", b"Cargo.toml"), Some(&b"a/"[..]));
        assert_eq!(before(b"Cargo.toml", b"Cargo.toml"), Some(&b""[..]));
        assert_eq!((before(b"argo.toml", b"Cargo.toml"), before(b"Cargo.tom", b".toml")), (None, None));
    }
}
