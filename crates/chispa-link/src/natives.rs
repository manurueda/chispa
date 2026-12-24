//! The libraries that are not of Rust, which a command line only names.

use std::path::{Path, PathBuf};

use crate::Reason;

/// Where the linker finds a library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Native {
    /// An archive. What a program uses of it becomes a part of the program.
    Archive(PathBuf),
    /// Another image, which the program loads when it starts.
    Image(PathBuf),
    /// One of the system. We do not look for these.
    System,
}

/// Where the compiler tells the linker to look, after the folders of the command line and before the system.
const USUAL: &str = "/usr/local/lib";

/// Looks for a library as the linker does: the first folder that has it. If there are both kinds in it, the image goes
/// before the archive.
pub(crate) fn find(name: &str, folders: &[PathBuf]) -> Result<Native, Reason> {
    for folder in folders.iter().map(PathBuf::as_path).chain([Path::new(USUAL)]) {
        let file = |kind: &str| Some(folder.join(format!("lib{name}.{kind}"))).filter(|it| it.exists());
        let images: Vec<_> = ["tbd", "dylib", "so"].into_iter().filter_map(file).collect();
        match images.as_slice() {
            [] => {}
            [image] => return Ok(Native::Image(image.clone())),
            _ => return Err(format!("there are several libraries called {name} in {}", folder.display())),
        }
        if let Some(archive) = file("a") {
            return Ok(Native::Archive(archive));
        }
    }
    Ok(Native::System)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_first_folder_that_has_it_is_the_one() {
        let dir = tempfile::tempdir().unwrap();
        let folders = ["none", "a", "b"].map(|it| dir.path().join(it));
        folders.iter().skip(1).for_each(|it| fs::create_dir(it).unwrap());
        for file in ["a/libone.a", "b/libone.dylib", "b/libtwo.dylib", "b/libthree.tbd", "b/libthree.dylib"] {
            fs::write(dir.path().join(file), "").unwrap();
        }
        assert_eq!(find("one", &folders), Ok(Native::Archive(dir.path().join("a/libone.a"))));
        assert_eq!(find("two", &folders), Ok(Native::Image(dir.path().join("b/libtwo.dylib"))));
        assert!(find("three", &folders).unwrap_err().contains("three"));
        assert_eq!(find("System", &folders), Ok(Native::System));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_linker_finds_the_same_one_if_there_are_both() {
        use crate::linker::CC;
        use crate::testing::{library, linker, object, run};

        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        object(dir.path(), "main", "int both(void); int main(void) { return both(); }");
        fs::rename(library(dir.path(), "both", &["int both(void) { return 1; }"]), path("libboth.a")).unwrap();
        run(dir.path(), CC, &["-dynamiclib", "both-0.o", "-o", "libboth.dylib"]);
        let [object, folder, program] = [path("main.o"), path(""), path("main")].map(|it| it.display().to_string());
        let args = [&object, "-lboth", "-L", &folder, "-o", &program].map(str::to_owned);
        let linked = linker().link(&args, dir.path()).unwrap();
        let Ok(Native::Image(ours)) = find("both", &[dir.path().into()]) else { panic!("it is not an image") };
        let is_ours = |it: &&PathBuf| it.file_name() == ours.file_name();
        assert!(linked.read.iter().any(|it| is_ours(&it)), "{:?}", linked.read);
        assert!(!linked.read.iter().any(|it| it.ends_with("libboth.a")), "{:?}", linked.read);
    }
}
