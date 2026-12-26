//! The names of files and directories that Cargo goes by.
//!
//! It finds programs, tests and examples by the names of their sources, and packages by the names of directories. It
//! also sees whether a package has something to be read first. With other names there can be something else to build.
//!
//! Nearly all the files that come and go are modules, and those are for rustc. Of what is in the `src` of a package
//! Cargo only looks at `main.rs`, `lib.rs` and `bin` (`targets.rs` in its sources). In the edition of 2015 it can be
//! any file there, and a pattern of the workspace can want a package in any directory. So a `src` is only for modules
//! if nobody has said anything like that, and in doubt every name counts.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use blake3::Hasher;
use toml::{Table, Value};

use super::files::Files;

/// The names that count, as one hash. `modules` are the directories [where](only_modules) others do not.
pub(super) fn names(files: &Files, modules: &BTreeSet<PathBuf>) -> String {
    let places = Places::new(files, modules);
    let sources = files.iter().map(|it| it.0).filter(|it| is_source(it) && places.count(it) || is_readme(it));
    let directories = files.directories().iter().map(PathBuf::as_path).filter(|it| !places.inside.contains(it));
    let mut key = Hasher::new();
    for path in sources.chain(directories) {
        key.update(path.as_os_str().as_bytes()).update(&[0]);
    }
    key.finalize().to_string()
}

fn is_source(path: &Path) -> bool {
    path.extension().is_some_and(|it| it == "rs")
}

fn is_readme(path: &Path) -> bool {
    let name = path.file_name().map(OsStrExt::as_bytes).and_then(|it| it.get(..6));
    name.is_some_and(|it| it.eq_ignore_ascii_case(b"README"))
}

/// Many disks do not mind capital letters, and then Cargo finds a file by any of its names.
pub(super) fn is_called(path: &Path, names: &[&str]) -> bool {
    path.file_name().is_some_and(|it| names.iter().any(|name| it.eq_ignore_ascii_case(name)))
}

/// Where there are only modules now.
struct Places<'a> {
    files: &'a Files,
    /// Each `src`.
    tops: BTreeSet<&'a Path>,
    /// The directories in them, at any depth.
    inside: HashSet<&'a Path>,
}

impl<'a> Places<'a> {
    fn new(files: &'a Files, modules: &'a BTreeSet<PathBuf>) -> Self {
        // Somebody can have the tests of another package lead here.
        let led: Vec<_> = files.links().filter_map(|it| it.canonicalize().ok()).filter(|it| it.is_dir()).collect();
        let is_led = |top: &Path| {
            let meets = |top: PathBuf| led.iter().any(|it| it.starts_with(&top) || top.starts_with(it));
            !led.is_empty() && top.canonicalize().map_or(true, meets)
        };
        let tops: BTreeSet<_> = modules.iter().map(PathBuf::as_path).filter(|it| !is_led(it)).collect();
        let packages: HashSet<_> = manifests(files).filter_map(Path::parent).collect();
        let mut inside = HashSet::new();
        // Each one comes after the one that it is in.
        for directory in files.directories() {
            let is_in =
                |above: &Path| inside.contains(above) || tops.contains(above) && !is_called(directory, &["bin"]);
            if directory.parent().is_some_and(is_in) && !packages.contains(directory.as_path()) {
                inside.insert(directory.as_path());
            }
        }
        Self { files, tops, inside }
    }

    /// Whether it matters that this source is there.
    fn count(&self, source: &Path) -> bool {
        let is_module = source.parent().is_some_and(|it| {
            self.inside.contains(it) || self.tops.contains(it) && !is_called(source, &["main.rs", "lib.rs"])
        });
        // rustc refuses a module with two files, and Cargo does not see the second one.
        !is_module || twin(source).is_some_and(|it| self.files.get(&it).is_some() || self.files.is_link(&it))
    }
}

/// The other place where a module can be: `parser/mod.rs` for `parser.rs`.
fn twin(source: &Path) -> Option<PathBuf> {
    let is_folder = source.ends_with("mod.rs");
    Some(if is_folder { source.parent()?.with_extension("rs") } else { source.with_extension("").join("mod.rs") })
}

fn manifests(files: &Files) -> impl Iterator<Item = &Path> {
    files.iter().map(|it| it.0).filter(|it| is_called(it, &["Cargo.toml"]))
}

/// Each `src` where Cargo looks for nothing but the usual names, as long as the manifests are the same.
pub(super) fn only_modules(files: &Files) -> BTreeSet<PathBuf> {
    let above = files.above().iter().filter(|it| it.1.is_some()).map(|it| it.0);
    // If one cannot be read, Cargo has not needed it.
    let read = |it: &'_ Path| Some((it.parent()?.to_owned(), fs::read_to_string(it).ok()?.parse::<Table>().ok()?));
    let all: Vec<_> =
        manifests(files).chain(above.filter(|it| is_called(it, &["Cargo.toml"]))).filter_map(read).collect();
    let patterns: Vec<_> = all.iter().flat_map(|(place, it)| patterns(it).map(move |it| (place, it))).collect();
    let is_shared_new = has_new_edition(all.iter().filter_map(|it| it.1.get("workspace")?.get("package")));
    let packages = all.iter().filter(|(_, it)| it.get("package").is_some_and(|it| is_new(it, is_shared_new)));
    let tops = packages.map(|it| it.0.join("src"));
    tops.filter(|top| !patterns.iter().any(|(place, pattern)| reaches(place, pattern, top))).collect()
}

/// Whether a package has an edition where Cargo does not look for programs in other places. If it takes the one of its
/// workspace, that has to be so for any that it can be.
fn is_new(package: &Value, is_shared_new: bool) -> bool {
    match package.get("edition") {
        Some(Value::Table(_)) => is_shared_new && package.get("workspace").is_none(),
        _ => has_new_edition([package].into_iter()),
    }
}

/// Whether all of these say an edition, and none the first one. Without any, nobody knows.
fn has_new_edition<'a>(all: impl Iterator<Item = &'a Value>) -> bool {
    let mut editions = all.filter_map(|it| it.get("edition")).peekable();
    editions.peek().is_some() && editions.all(|it| it.as_str().is_some_and(|it| it != "2015"))
}

/// Where a workspace says that there are packages.
fn patterns(manifest: &Table) -> impl Iterator<Item = &str> {
    let lists = ["members", "default-members"].map(|it| manifest.get("workspace")?.get(it)?.as_array());
    lists.into_iter().flatten().flatten().filter_map(Value::as_str)
}

/// Whether a pattern of the workspace in `place` can want a package in some directory below `top`.
fn reaches(place: &Path, pattern: &str, top: &Path) -> bool {
    let Ok(top) = top.strip_prefix(place) else { return pattern.contains("..") || Path::new(pattern).is_absolute() };
    let mut top = top.components();
    for part in Path::new(pattern).components().filter(|it| *it != Component::CurDir) {
        let Component::Normal(part) = part else { return true };
        let is_pattern = part.as_bytes().iter().any(|it| b"*?[".contains(it));
        // As many directories as there are.
        if part.as_bytes().windows(2).any(|it| it == b"**") {
            return true;
        }
        match top.next() {
            Some(it) if is_pattern || part.eq_ignore_ascii_case(it) => {}
            Some(_) => return false,
            None => return true,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    const PACKAGE: &str = "[package]\nname = \"leaf\"\nedition = \"2021\"\n";

    struct Worktree(tempfile::TempDir);

    impl Worktree {
        /// A workspace with two packages, and some modules in one of them.
        fn new(workspace: &str, leaf: &str) -> Self {
            let it = Self(tempfile::tempdir().unwrap());
            it.write("Cargo.toml", workspace);
            it.write("leaf/Cargo.toml", leaf);
            it.write("other/Cargo.toml", "[package]\nname = \"other\"\n");
            for path in ["leaf/src/lib.rs", "leaf/src/one.rs", "leaf/src/deep/two.rs", "other/src/lib.rs"] {
                it.write(path, "");
            }
            it
        }

        fn usual() -> Self {
            Self::new("[workspace]\nmembers = [\"leaf\", \"oth*\"]\n", PACKAGE)
        }

        fn path(&self, path: &str) -> PathBuf {
            self.0.path().canonicalize().unwrap().join(path)
        }

        fn write(&self, path: &str, text: &str) {
            fs::create_dir_all(self.path(path).parent().unwrap()).unwrap();
            fs::write(self.path(path), text).unwrap();
        }

        fn files(&self) -> Files {
            Files::read(&self.path(""))
        }

        /// Whether the names are others after somebody does this.
        fn sees(&self, edit: impl FnOnce(&Self)) -> bool {
            let modules = only_modules(&self.files());
            let before = names(&self.files(), &modules);
            edit(self);
            names(&self.files(), &modules) != before
        }

        fn sees_new(&self, path: &str) -> bool {
            self.sees(|it| it.write(path, ""))
        }
    }

    #[test]
    fn modules_come_and_go_and_cargo_does_not_look_at_them() {
        for path in [
            "leaf/src/new.rs",
            "leaf/src/deep/new.rs",
            "leaf/src/new/mod.rs",
            "leaf/src/a/b/c.rs",
            "leaf/src/deep/bin/x.rs",
        ] {
            let it = Worktree::usual();
            assert!(!it.sees_new(path), "{path}");
            assert!(!it.sees(|it| fs::remove_file(it.path(path)).unwrap()), "{path} is gone");
        }
        assert!(!Worktree::usual().sees(|it| fs::remove_dir_all(it.path("leaf/src/deep")).unwrap()));
    }

    #[test]
    fn where_cargo_looks_every_name_counts() {
        for path in [
            "leaf/src/main.rs",
            "leaf/src/Main.rs",
            "leaf/src/bin/new.rs",
            "leaf/src/bin/new/main.rs",
            "leaf/src/bin/new/other.rs",
            "leaf/src/bin/file",
            "leaf/src/README.md",
            "leaf/build.rs",
            "leaf/new.rs",
            "leaf/tests/new.rs",
            "leaf/tests/src/new.rs",
            "leaf/examples/new/main.rs",
            "leaf/benches/new.rs",
            "leaf/new/file",
            "src/new.rs",
            "other/src/new.rs",
            "other/src/deep/new.rs",
        ] {
            assert!(Worktree::usual().sees_new(path), "{path}");
        }
        assert!(Worktree::usual().sees(|it| fs::remove_file(it.path("leaf/src/lib.rs")).unwrap()));
    }

    #[test]
    fn a_module_with_two_files_counts() {
        for (path, other) in [("leaf/src/one/mod.rs", "one.rs"), ("leaf/src/deep/two/mod.rs", "deep/two.rs")] {
            let it = Worktree::usual();
            assert!(it.sees_new(path), "{path}");
            assert!(it.sees(|it| fs::remove_file(it.path("leaf/src").join(other)).unwrap()), "{other} is gone");
        }
        let it = Worktree::usual();
        it.write("leaf/src/new/mod.rs", "");
        assert!(it.sees_new("leaf/src/new.rs"));
    }

    #[test]
    fn a_package_inside_of_another_one_has_its_own_places() {
        let it = Worktree::usual();
        it.write("leaf/src/inner/Cargo.toml", PACKAGE);
        it.write("leaf/src/inner/src/lib.rs", "");
        assert!(!it.sees_new("leaf/src/inner/src/new.rs") && !it.sees_new("leaf/src/new.rs"));
        for path in ["leaf/src/inner/tests/new.rs", "leaf/src/inner/new.rs", "leaf/src/inner/src/main.rs"] {
            assert!(it.sees_new(path), "{path}");
        }
        it.write("leaf/src/old/Cargo.toml", "[package]\nname = \"old\"\n");
        assert!(it.sees_new("leaf/src/old/src/new.rs"));
    }

    #[test]
    fn only_an_edition_that_somebody_has_said_and_is_not_the_first_one_is_new() {
        let shared = |edition: &str| format!("[workspace]\nmembers = [\"leaf\"]\n[workspace.package]\n{edition}\n");
        let package = |edition: &str| format!("[package]\nname = \"leaf\"\n{edition}\n");
        let inherits = "edition.workspace = true";
        for (workspace, leaf, is_new) in [
            ("", "edition = \"2018\"", true),
            ("", "edition = \"2015\"", false),
            ("", "", false),
            ("", "edition = 2021", false),
            ("", inherits, false),
            ("edition = \"2024\"", inherits, true),
            ("edition = \"2015\"", inherits, false),
            ("edition = \"2015\"", "edition = \"2024\"", true),
            ("edition = \"2024\"", "edition.workspace = true\nworkspace = \"../../far\"", false),
        ] {
            let it = Worktree::new(&shared(workspace), &package(leaf));
            assert_eq!(!it.sees_new("leaf/src/new.rs"), is_new, "{workspace} {leaf}");
        }
        // Nobody says which of the two it is.
        let it = Worktree::new(&shared("edition = \"2024\""), &package(inherits));
        it.write("other/Cargo.toml", &shared("edition = \"2015\""));
        assert!(it.sees_new("leaf/src/new.rs"));
    }

    #[test]
    fn a_workspace_can_want_a_package_in_any_directory() {
        for (pattern, reaches) in [
            ("leaf", false),
            ("./leaf", false),
            ("*", false),
            ("leaf/*", false),
            ("leaf/src", false),
            ("other/*/*", false),
            ("leaf/tests/*", false),
            ("leaf/src/*", true),
            ("LEAF/src/new", true),
            ("*/*/*", true),
            ("le[a]f/s?c/*", true),
            ("**", true),
            ("../*/leaf/src/*", true),
            ("/work/*", true),
        ] {
            for list in ["members", "default-members"] {
                let it = Worktree::new(&format!("[workspace]\n{list} = [{pattern:?}]\n"), PACKAGE);
                assert_eq!(it.sees_new("leaf/src/new/file"), reaches, "{pattern}");
            }
        }
    }

    #[test]
    fn what_a_link_leads_to_can_be_where_cargo_looks() {
        for (to, at) in [("../leaf/src", "other/tests"), ("../leaf/src/deep", "other/tests"), ("..", "other/tests")] {
            let it = Worktree::usual();
            symlink(to, it.path(at)).unwrap();
            assert!(it.sees_new("leaf/src/deep/new.rs"), "{at} leads to {to}");
        }
        // It leads there as soon as there is something.
        let it = Worktree::usual();
        symlink("../leaf/src/new", it.path("other/tests")).unwrap();
        assert!(it.sees_new("leaf/src/new/one.rs"));
        let it = Worktree::usual();
        symlink("../leaf/Cargo.toml", it.path("other/link")).unwrap();
        symlink("../other/src", it.path("leaf/more")).unwrap();
        assert!(!it.sees_new("leaf/src/new.rs"));
    }
}
