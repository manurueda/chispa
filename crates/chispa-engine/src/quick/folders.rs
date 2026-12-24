//! The folders where there are more libraries.
//!
//! What is compiled names the libraries that it uses. For those that these need, it only says in which folders they
//! are. Whoever compiles a library only wants to know what they show. But the tests of its documentation, as everything
//! that is linked, have the code of all of them inside.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use blake3::{Hash, Hasher};

use super::files::stamp;
use super::launch::Launch;

/// What a compiler can load.
const LIBRARIES: [&str; 4] = ["rlib", "rmeta", "dylib", "so"];

/// Those that a launch names.
pub(super) fn needed(launch: &Launch) -> impl Iterator<Item = &Path> {
    let folders = launch.after("-L").filter_map(|it| it.as_bytes().strip_prefix(b"dependency="));
    folders.map(|it| Path::new(OsStr::from_bytes(it)))
}

/// What there is in some folders, for as long as nobody changes them.
#[derive(Default)]
pub(super) struct Folders(HashMap<PathBuf, Hash>);

impl Folders {
    /// A name for the libraries of a folder. Nothing if the code of one is not there yet: Cargo goes on as soon as it
    /// knows what a library shows to others, so somebody can be ready long before the code of those that it uses.
    pub fn code(&mut self, folder: &Path) -> Option<Hash> {
        if let Some(known) = self.0.get(folder) {
            return Some(*known);
        }
        let is_library = |it: &PathBuf| it.extension().is_some_and(|it| LIBRARIES.iter().any(|one| it == *one));
        let files = fs::read_dir(folder).ok()?.flatten().map(|it| it.path());
        let mut files: Vec<_> = files.filter(is_library).collect();
        files.sort();
        let mut key = Hasher::new();
        for file in files {
            if file.extension().is_some_and(|it| it == "rmeta") && !file.with_extension("rlib").exists() {
                return None;
            }
            key.update(file.as_os_str().as_bytes()).update(&[0]);
            stamp(&file)?.iter().for_each(|it| _ = key.update(&it.to_le_bytes()));
        }
        Some(*self.0.entry(folder.into()).or_insert(key.finalize()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_has_a_name_once_all_its_code_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
        let now = || Folders::default().code(dir.path());
        write("libdeep.rmeta", "");
        let mut folders = Folders::default();
        assert_eq!(folders.code(dir.path()), None, "only what it shows is there");
        write("libdeep.rlib", "1");
        let first = folders.code(dir.path());
        assert!(first.is_some());

        write("libdeep.rlib.launch", "one of our notes");
        assert_eq!(now(), first);
        write("libdeep.rlib", "22");
        assert_ne!(now(), first);
        assert_eq!(folders.code(dir.path()), first, "nobody has to look twice while nobody builds");
        let second = now();
        write("libmacros.dylib", "");
        assert_ne!(now(), second);
        assert_eq!(Folders::default().code(&dir.path().join("nothing")), None);
    }
}
