//! Which files Git ignores.

use std::sync::Arc;

use crate::pattern::Pattern;

/// The ignore files that apply in a directory: one of them, and those above it.
#[derive(Debug, Default)]
pub(crate) struct Rules {
    patterns: Vec<Pattern>,
    /// How much of a path leads to the directory of these patterns, slash included.
    depth: usize,
    above: Option<Arc<Rules>>,
}

impl Rules {
    /// Reads an ignore file. It decides before those above it.
    pub fn read(text: &[u8], depth: usize, above: Arc<Self>) -> Self {
        let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
        let lines = text.split(|it| *it == b'\n').map(|it| it.strip_suffix(b"\r").unwrap_or(it));
        let patterns = lines.filter(|it| !it.starts_with(b"#")).filter_map(|it| Pattern::read(trim(it))).collect();
        Self { patterns, depth, above: Some(above) }
    }

    /// Whether Git ignores a path, if it does not ignore a directory above it already.
    pub fn ignore(&self, path: &[u8], is_directory: bool, any_case: bool) -> bool {
        let about = |it: &&Pattern| it.matches(&path[self.depth..], is_directory, any_case);
        match self.patterns.iter().rev().find(about) {
            Some(last) => !last.is_exception(),
            None => self.above.as_ref().is_some_and(|it| it.ignore(path, is_directory, any_case)),
        }
    }
}

/// Spaces at the end do not count, unless a backslash protects them.
fn trim(line: &[u8]) -> &[u8] {
    let mut end = 0;
    let mut at = 0;
    while at < line.len() {
        let is_protected = line[at] == b'\\';
        at += if is_protected { 2 } else { 1 };
        if is_protected || line[at - 1] != b' ' {
            end = at;
        }
    }
    &line[..end.min(line.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ignores(text: &str, path: &str) -> bool {
        Rules::read(text.as_bytes(), 0, Arc::default()).ignore(path.as_bytes(), false, false)
    }

    #[test]
    fn the_last_line_that_matches_decides() {
        assert!(ignores("*.log\n!keep.log\n", "x.log") && !ignores("*.log\n!keep.log\n", "keep.log"));
        assert!(ignores("!keep.log\n*.log\n", "keep.log") && !ignores("", "x"));
    }

    #[test]
    fn the_nearest_file_decides_and_knows_only_its_directory() {
        let top = Arc::new(Rules::read(b"*.log\n/only-top\n", 0, Arc::default()));
        let below = Rules::read(b"!keep.log\n/here\n", 2, Arc::clone(&top));
        let ignores = |path: &[u8]| below.ignore(path, false, false);
        assert!(ignores(b"d/x.log") && !ignores(b"d/keep.log") && ignores(b"d/here"));
        assert!(!ignores(b"d/only-top") && top.ignore(b"only-top", false, false));
    }

    #[test]
    fn lines_are_read_as_git_does() {
        assert!(ignores("\u{feff}first\r\nsecond", "first") && ignores("\u{feff}first\r\nsecond", "second"));
        assert!(!ignores("#x\n", "#x") && ignores("\\#x\n", "#x"));
        assert!(
            ignores("a  \n", "a") && ignores("a\\ \n", "a ") && ignores("a\\  \n", "a ") && !ignores("a\\ \n", "a")
        );
        assert!(ignores("a\t\n", "a\t") && !ignores("  \n", " "));
    }
}
