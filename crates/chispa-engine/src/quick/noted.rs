//! What Cargo notes of the files that something was made with.
//!
//! Of what rustc has read it writes a list of its own. Of what a build script has done it keeps where that says that it
//! looks, which can be a whole folder.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// Where all of that can be, given the directory of the package and the one of the notes. Nothing if we cannot read
/// them.
pub(super) fn read(package: &Path, notes: &Path) -> Option<Vec<PathBuf>> {
    let mut all = Vec::new();
    for note in fs::read_dir(notes).ok()? {
        let note = note.ok()?.path();
        if is_list(&note) {
            all.extend(of_rustc(&fs::read(note).ok()?, package)?);
        } else if note.extension().is_some_and(|it| it == "json") {
            all.extend(of_script(&fs::read(note).ok()?, package)?);
        }
    }
    Some(all)
}

/// Whether this one is a list of what rustc has read.
pub(super) fn is_list(note: &Path) -> bool {
    note.file_name().is_some_and(|it| it.as_bytes().starts_with(b"dep-"))
}

/// The files in a list of what rustc has read, except those that Cargo has built.
fn of_rustc(list: &[u8], package: &Path) -> Option<Vec<PathBuf>> {
    /// Since 1.85 a list begins with this. The last number is the version.
    const MARK: [u8; 6] = [1, 0, 0, 0, 0xff, 1];
    let list = list.strip_prefix(&MARK).unwrap_or(list);
    // Since 1.84 each file can have a hash. Whoever reads a list in the wrong way does not get to its end.
    let files = [false, true].into_iter().find_map(|has_hashes| List(list).files(has_hashes))?;
    let mut all = Vec::new();
    for (start, path) in files {
        match start {
            0 => all.push(package.join(path)),
            // It begins where Cargo builds, unless it is a whole one.
            1 => all.extend(path.is_absolute().then(|| path.into())),
            // Since 1.101 it can begin at the workspace, which is one of those above.
            2 => all.extend(package.ancestors().map(|it| it.join(path))),
            _ => return None,
        }
    }
    Some(all)
}

/// The paths that a build script has told, from what Cargo notes of when to run it again.
fn of_script(note: &[u8], package: &Path) -> Option<Vec<PathBuf>> {
    let note: Value = serde_json::from_slice(note).ok()?;
    let reasons = note.get("local")?.as_array()?.iter();
    let paths = reasons.filter_map(|it| it.get("RerunIfChanged")?.get("paths")?.as_array()).flatten();
    Some(paths.filter_map(Value::as_str).map(|it| package.join(it)).collect())
}

/// What is left of a list. A number has four bytes, and before each text there is one that says how long it is.
struct List<'a>(&'a [u8]);

impl<'a> List<'a> {
    /// All the files with where the path of each one starts, if that is what this is.
    fn files(mut self, has_hashes: bool) -> Option<Vec<(u8, &'a Path)>> {
        let mut files = Vec::new();
        for _ in 0..self.number()? {
            files.push((self.byte()?, Path::new(OsStr::from_bytes(self.text()?))));
            if has_hashes && self.byte()? != 0 {
                self.bytes(size_of::<u64>())?;
                self.text()?;
            }
        }
        // Then come the variables.
        for _ in 0..self.number()? {
            self.text()?;
            if self.byte()? != 0 {
                self.text()?;
            }
        }
        self.0.is_empty().then_some(files)
    }

    fn bytes(&mut self, many: usize) -> Option<&'a [u8]> {
        let (first, rest) = self.0.split_at_checked(many)?;
        self.0 = rest;
        Some(first)
    }

    fn byte(&mut self) -> Option<u8> {
        self.bytes(1)?.first().copied()
    }

    fn number(&mut self) -> Option<usize> {
        let bytes = self.bytes(size_of::<u32>())?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes) as usize)
    }

    fn text(&mut self) -> Option<&'a [u8]> {
        let many = self.number()?;
        self.bytes(many)
    }
}

/// For the tests of whoever reads one.
#[cfg(test)]
pub(super) mod testing {
    /// A list as Cargo has written it since 1.85, with where the path of each file starts.
    pub fn list(files: &[(u8, &str)]) -> Vec<u8> {
        let files: Vec<_> = files.iter().map(|(start, path)| [&[*start][..], &text(path), &[0]].concat()).collect();
        [&[1_u8, 0, 0, 0, 0xff, 1][..], &number(files.len()), &files.concat(), &number(0)].concat()
    }

    pub fn number(it: usize) -> [u8; 4] {
        u32::try_from(it).unwrap().to_le_bytes()
    }

    pub fn text(it: &str) -> Vec<u8> {
        [&number(it.len())[..], it.as_bytes()].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::super::part::testing::Place;
    use super::testing::{list, number, text};
    use super::*;

    const PACKAGE: &str = "/w/deep/leaf";
    const SHARED: &str = "/w/deep/leaf/src/../../../shared.txt";

    fn paths(list: &[u8]) -> Option<Vec<PathBuf>> {
        of_rustc(list, Path::new(PACKAGE))
    }

    #[test]
    fn every_cargo_that_we_know_says_what_rustc_has_read() {
        let files = [(0, "src/lib.rs"), (1, "debug/build/leaf-1/out/made.rs"), (1, SHARED)];
        let all = Some(vec![Path::new(PACKAGE).join("src/lib.rs"), SHARED.into()]);
        assert_eq!(paths(&list(&files)), all);
        // The one of 1.84 has no mark yet, and before that there was nothing after each path.
        assert_eq!(paths(&list(&files)[6..]), all);
        let variables = [&number(2)[..], &text("WORDS"), &[0], &text("CARGO"), &[1], &text("/cargo")].concat();
        let first: Vec<_> = files.iter().map(|(start, path)| [&[*start][..], &text(path)].concat()).collect();
        assert_eq!(paths(&[&number(3)[..], &first.concat(), &variables].concat()), all);
        let hash = [&[1_u8][..], &7_u64.to_le_bytes(), &text("blake3=0123")].concat();
        let hashed: Vec<_> = first.iter().map(|it| [&it[..], &hash].concat()).collect();
        assert_eq!(paths(&[&[1_u8, 0, 0, 0, 0xff, 1][..], &number(3), &hashed.concat(), &variables].concat()), all);
    }

    #[test]
    fn a_path_from_the_workspace_can_be_in_any_directory_above() {
        let above = [PACKAGE, "/w/deep", "/w", "/"].map(|it| Path::new(it).join("shared.txt"));
        assert_eq!(paths(&list(&[(2, "shared.txt")])), Some(above.into()));
    }

    #[test]
    fn a_list_that_nobody_knows_says_nothing() {
        let good = list(&[(0, "src/lib.rs"), (0, "src/other.rs")]);
        assert!(paths(&good).is_some());
        let other_version = [&good[..5], &[2], &good[6..]].concat();
        let longer = [&good[..], &[0]].concat();
        for list in [&[][..], &good[..good.len() - 1], &longer, &other_version, &list(&[(3, "src/lib.rs")])] {
            assert_eq!(paths(list), None, "{list:?}");
        }
        assert_eq!(of_script(b"{}", Path::new(PACKAGE)), None);
        assert_eq!(of_script(b"{\"local\":", Path::new(PACKAGE)), None);
    }

    #[test]
    fn a_build_script_says_where_it_looks() {
        let note = br#"{"rustc":7,"local":[
            {"RerunIfEnvChanged":{"var":"WORDS","val":null}},
            {"RerunIfChanged":{"output":"debug/build/leaf-1/output","paths":["build.rs","../shared","/usr/include"]}}]}"#;
        let all = ["/w/deep/leaf/build.rs", "/w/deep/leaf/../shared", "/usr/include"].map(PathBuf::from);
        assert_eq!(of_script(note, Path::new(PACKAGE)), Some(all.into()));
        let of_rustc = br#"{"local":[{"CheckDepInfo":{"dep_info":"debug/.fingerprint/leaf-1/dep-lib-leaf"}}]}"#;
        assert_eq!(of_script(of_rustc, Path::new(PACKAGE)), Some(vec![]));
    }

    #[test]
    fn all_the_notes_of_something_are_read() {
        let place = Place::new();
        let notes = place.write("notes/lib-leaf", "0123456789abcdef").with_file_name("");
        fs::write(notes.join("dep-lib-leaf"), list(&[(1, SHARED)])).unwrap();
        place.write("notes/lib-leaf.json", r#"{"local":[{"RerunIfChanged":{"paths":["build.rs"]}}]}"#);
        place.write("notes/invoked.timestamp", "This file has an mtime of when this was started.");
        let mut all = read(Path::new(PACKAGE), &notes).unwrap();
        all.sort();
        assert_eq!(all, [Path::new(PACKAGE).join("build.rs"), SHARED.into()]);
        fs::write(notes.join("dep-lib-leaf"), "").unwrap();
        assert_eq!(read(Path::new(PACKAGE), &notes), None);
    }
}
