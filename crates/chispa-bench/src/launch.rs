//! The first launch of a new program and the second. macOS may inspect a program that it has never seen,
//! and after each link it never has.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::machine::Ask;

/// Finds a program. A `*` stands for anything in the name of a file or of a directory, and of several
/// programs the newest is taken.
pub fn find(pattern: &Path) -> Option<PathBuf> {
    let newest = |path: PathBuf| {
        let about = fs::metadata(&path).ok()?;
        let is_program = about.is_file() && about.permissions().mode() & 0o100 != 0;
        is_program.then_some((about.modified().ok()?, path))
    };
    let start = vec![PathBuf::new()];
    let paths = pattern.components().fold(start, |paths, part| {
        let part = part.as_os_str();
        match part.to_str().and_then(|part| part.split_once('*')) {
            Some((start, end)) => paths.iter().flat_map(|path| named(path, start, end)).collect(),
            None => paths.iter().map(|path| path.join(part)).collect(),
        }
    });
    paths.into_iter().filter_map(newest).max().map(|(_, path)| path)
}

/// What a directory has whose name starts and ends like this.
fn named(directory: &Path, start: &str, end: &str) -> Vec<PathBuf> {
    let matches = |entry: &fs::DirEntry| {
        let name = entry.file_name();
        let name = name.to_str().unwrap_or_default();
        name.len() >= start.len() + end.len() && name.starts_with(start) && name.ends_with(end)
    };
    let entries = fs::read_dir(directory).into_iter().flatten().flatten();
    entries.filter(matches).map(|entry| entry.path()).collect()
}

/// The linker that made a program and its version, as the program itself says. Apple's is `LD`.
pub fn linker_of(program: &Path, ask: Ask) -> Option<String> {
    let said = ask(&["vtool", "-show-build", program.to_str()?])?;
    let after = |label| said.lines().find_map(|line| line.trim().strip_prefix(label));
    Some(format!("{} {}", after("tool ")?, after("version ")?))
}

/// Whether a linker is the one of Apple.
pub fn is_apples(linker: &str) -> bool {
    linker.starts_with("LD ")
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    #[test]
    fn the_newest_program_that_matches_is_found() {
        let directory = tempfile::tempdir().unwrap();
        let file = |name: &str, mode: u32, age: u64| {
            let path = directory.path().join(name);
            fs::write(&path, "x").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            let time = SystemTime::now() - Duration::from_secs(age);
            fs::File::options().append(true).open(&path).unwrap().set_modified(time).unwrap();
            path
        };
        file("tool-old", 0o755, 100);
        let newest = file("tool-new", 0o755, 50);
        file("tool-new.d", 0o644, 10);
        file("other-new", 0o755, 10);
        fs::create_dir(directory.path().join("tool-directory")).unwrap();
        assert_eq!(find(&directory.path().join("tool-*")), Some(newest.clone()));
        assert_eq!(find(&newest), Some(newest));
        assert_eq!(find(&directory.path().join("nothing-*")), None);
        assert_eq!(find(&directory.path().join("missing/*")), None);
    }

    /// Cargo puts each program in a directory of its own, whose name nobody can guess.
    #[test]
    fn directories_can_have_a_star_too() {
        let directory = tempfile::tempdir().unwrap();
        for (place, name) in [("build/tool/0a1b/out", "tool-0a1b"), ("build/other/2c3d/out", "other-2c3d")] {
            fs::create_dir_all(directory.path().join(place)).unwrap();
            let path = directory.path().join(place).join(name);
            fs::write(&path, "x").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let found = find(&directory.path().join("build/tool/*/out/tool-*")).unwrap();
        assert!(found.ends_with("build/tool/0a1b/out/tool-0a1b"));
        assert_eq!(find(&directory.path().join("build/tool/*/nothing/tool-*")), None);
    }

    #[test]
    fn a_program_says_who_linked_it() {
        let says = |tool: &str| {
            let said = format!(
                "/x/tiny:\nLoad command 10\n      cmd LC_BUILD_VERSION\n  cmdsize 32\n platform MACOS\n    minos 11.0\n      sdk 27.0\n   ntools 1\n     tool {tool}\n  version 27037.1\n"
            );
            linker_of(Path::new("/x/tiny"), &move |command| {
                assert_eq!(command, ["vtool", "-show-build", "/x/tiny"]);
                Some(said.clone())
            })
        };
        assert_eq!(says("LD").as_deref(), Some("LD 27037.1"));
        assert!(is_apples("LD 27037.1") && !is_apples("LLD 21.1"));
        assert_eq!(says("LLD").as_deref(), Some("LLD 27037.1"));
        assert_eq!(linker_of(Path::new("/x/tiny"), &|_| None), None);
        assert_eq!(linker_of(Path::new("/x/tiny"), &|_| Some("/x/tiny:\n".into())), None);
    }
}
