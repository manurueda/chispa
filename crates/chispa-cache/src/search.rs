//! Finds programs as the system does.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::inputs::Environment;

/// Where a program is, given its path or only its name.
pub(crate) fn find(program: &Path, environment: &Environment) -> Option<PathBuf> {
    if program.components().count() > 1 {
        return is_program(program).then(|| program.into());
    }
    all(program, environment).next()
}

/// All the programs with a name, and the first one is the one that runs.
pub(crate) fn all<'a>(name: &'a Path, environment: &'a Environment) -> impl Iterator<Item = PathBuf> + 'a {
    folders(environment).map(move |it| it.join(name)).filter(|it| is_program(it))
}

/// Where the system looks for programs.
pub(crate) fn folders(environment: &Environment) -> impl Iterator<Item = &Path> {
    environment.get("PATH").into_iter().flat_map(|it| it.split(':')).map(Path::new)
}

fn is_program(file: &Path) -> bool {
    file.metadata().is_ok_and(|it| it.is_file() && it.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};

    use super::*;

    #[test]
    fn the_first_program_in_the_path_is_the_one() {
        let dir = tempfile::tempdir().unwrap();
        for (file, mode) in [("a/rustc", 0o644), ("b/rustc", 0o755), ("c/rustc", 0o755)] {
            let file = dir.path().join(file);
            fs::create_dir(file.parent().unwrap()).unwrap();
            fs::write(&file, "").unwrap();
            fs::set_permissions(file, Permissions::from_mode(mode)).unwrap();
        }
        fs::create_dir(dir.path().join("a/cc")).unwrap();
        let folders = ["none", "a", "b", "c"].map(|it| dir.path().join(it).display().to_string());
        let environment = [("PATH".to_owned(), folders.join(":"))].into();
        let find = |name: &str| find(Path::new(name), &environment);
        assert_eq!(find("rustc"), Some(dir.path().join("b/rustc")));
        assert_eq!(find("cc"), None);
        let whole = dir.path().join("c/rustc");
        assert_eq!(find(whole.to_str().unwrap()), Some(whole));
        assert_eq!(super::find(Path::new("rustc"), &Environment::new()), None);
    }
}
