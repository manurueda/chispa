//! Which file each module is in.

use std::collections::{HashMap, HashSet};

use chispa_store::Digest;

use crate::names::Name;
use crate::piece::{Module, Place};
use crate::reader::seal;
use crate::{File, Reason};

/// The modules of a crate, whatever file they are in.
pub(crate) struct Tree<'a> {
    pub rooms: Vec<Room<'a>>,
    /// The files that are modules, by their number.
    pub files: HashSet<usize>,
    /// The addresses of modules that rustc did not read, because of conditions that we cannot check.
    pub missing: Vec<Digest>,
}

#[derive(Clone)]
pub(crate) struct Room<'a> {
    /// What it has.
    pub module: &'a Module,
    pub name: &'a str,
    pub is_public: bool,
    /// The one that it is in, by its number. The first one is in itself.
    pub around: usize,
    /// Its name and its attributes, and those of all the modules around it.
    pub address: Digest,
}

/// Follows every `mod` from the first file.
pub(crate) fn follow<'a>(files: &'a [File<'a>], is_test: bool) -> Result<Tree<'a>, Reason> {
    let first = files.first().ok_or("there are no files")?;
    let names = files.iter().enumerate().map(|(number, it)| (tidy(it.name), number)).collect();
    let tree = Tree { rooms: Vec::new(), files: HashSet::new(), missing: Vec::new() };
    let mut walk = Walk { files, names, is_test, above: Vec::new(), tree };
    let root = |module| Room { module, name: "", is_public: true, around: 0, address: Digest::of(b"") };
    walk.file(0, &Folder { path: parent(first.name), below: None }, root)?;
    Ok(walk.tree)
}

struct Walk<'a> {
    files: &'a [File<'a>],
    names: HashMap<String, usize>,
    is_test: bool,
    /// The files that we are inside of.
    above: Vec<usize>,
    tree: Tree<'a>,
}

impl<'a> Walk<'a> {
    /// `room` says all of the module but what is in the file.
    fn file(&mut self, number: usize, folder: &Folder, room: impl Fn(&'a Module) -> Room<'a>) -> Result<(), Reason> {
        let file = &self.files[number];
        if self.above.contains(&number) {
            return Err(format!("the module {} is inside itself", file.name));
        }
        let module = &file.summary.rust.as_ref().map_err(|it| format!("{}, {it}", file.name))?.module;
        let mut room = room(module);
        room.address = seal(&[room.address, Digest::of(file.name.as_bytes()), module.header]);
        self.tree.files.insert(number);
        self.above.push(number);
        self.room(room, folder)?;
        self.above.pop();
        Ok(())
    }

    fn room(&mut self, room: Room<'a>, folder: &Folder) -> Result<(), Reason> {
        let (around, address, module) = (self.tree.rooms.len(), room.address, room.module);
        self.tree.rooms.push(room);
        for inside in module.modules.iter().chain(self.written(&module.calls)) {
            let is_compiled = inside.is_compiled[usize::from(!self.is_test)];
            if is_compiled == Some(false) {
                continue;
            }
            let (name, is_public, address) = (inside.name.as_str(), inside.is_public, seal(&[address, inside.header]));
            let room = |module| Room { module, name, is_public, around, address };
            let Place::File { paths, is_usual } = &inside.place else {
                self.room(room(inside), &folder.inside(inside))?;
                continue;
            };
            let places = folder.places(name, paths, *is_usual).into_iter();
            let found: Vec<_> =
                places.filter_map(|(path, folder)| Some((*self.names.get(&tidy(&path))?, folder))).collect();
            if found.is_empty() && is_compiled == Some(true) {
                let file = self.above.last().map_or("", |it| self.files[*it].name);
                return Err(format!("the module {name} of {file} is not in the list of files"));
            }
            if found.is_empty() {
                self.tree.missing.push(address);
            }
            for (number, folder) in found {
                self.file(number, &folder, room)?;
            }
        }
        Ok(())
    }

    /// The modules that some macros write.
    fn written(&self, calls: &[Name]) -> Vec<&'a Module> {
        let macros = self.files.iter().filter_map(|it| it.summary.rust.as_ref().ok()).flat_map(|it| &it.macros);
        macros.filter(|it| calls.contains(&it.name)).flat_map(|it| &it.modules).collect()
    }
}

/// Where the files of the modules in a module are.
struct Folder {
    path: String,
    /// Those of `parser.rs` are in the directory `parser`, but what a `#[path]` says starts next to `parser.rs`.
    below: Option<String>,
}

impl Folder {
    fn usual(&self) -> String {
        self.below.as_ref().map_or(self.path.clone(), |it| join(&self.path, it))
    }

    /// The folder of a module that is written between braces.
    fn inside(&self, module: &Module) -> Self {
        let path = match &module.place {
            Place::Here(Some(path)) => join(&self.path, path),
            _ => join(&self.usual(), &module.name),
        };
        Self { path, below: None }
    }

    /// The files where a module can be, each one with the folder of those in it.
    fn places(&self, name: &str, paths: &[String], is_usual: bool) -> Vec<(String, Self)> {
        let said =
            paths.iter().map(|it| join(&self.path, it)).map(|it| (it.clone(), Self { path: parent(&it), below: None }));
        let own = join(&self.usual(), name);
        let usual = [
            (format!("{own}.rs"), Self { path: self.usual(), below: Some(name.to_owned()) }),
            (format!("{own}/mod.rs"), Self { path: own, below: None }),
        ];
        said.chain(usual.into_iter().filter(|_| is_usual)).collect()
    }
}

/// The shortest way to write a path: `a/b/../c` and `a/./c` are `a/c`.
fn tidy(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." if parts.last().is_some_and(|it| !["", ".."].contains(it)) => _ = parts.pop(),
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

fn parent(path: &str) -> String {
    path.rsplit_once('/').map_or(String::new(), |(it, _)| it.to_owned())
}

fn join(folder: &str, path: &str) -> String {
    if folder.is_empty() || path.starts_with('/') { path.to_owned() } else { format!("{folder}/{path}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Summary;

    /// The files that are modules, given what each file says.
    fn reached(files: &[(&str, &str)], is_test: bool) -> Result<Vec<String>, Reason> {
        let summaries: Vec<_> = files.iter().map(|(_, text)| Summary::of(text.as_bytes())).collect();
        let files: Vec<_> = files.iter().zip(&summaries).map(|((name, _), summary)| File { name, summary }).collect();
        let mut names: Vec<_> = follow(&files, is_test)?.files.iter().map(|it| files[*it].name.to_owned()).collect();
        names.sort();
        Ok(names)
    }

    fn all_reached(files: &[(&str, &str)]) {
        let mut names: Vec<_> = files.iter().map(|(name, _)| name.to_string()).collect();
        names.sort();
        assert_eq!(reached(files, false), Ok(names));
    }

    #[test]
    fn modules_are_next_to_who_declares_them_or_in_a_folder() {
        all_reached(&[
            ("a/src/lib.rs", "mod x; mod y;"),
            ("a/src/x.rs", "mod z;"),
            ("a/src/x/z.rs", ""),
            ("a/src/y/mod.rs", "mod z;"),
            ("a/src/y/z.rs", ""),
        ]);
        all_reached(&[("lib.rs", "mod r#type;"), ("type.rs", "")]);
        all_reached(&[("a/../b/lib.rs", "mod x;"), ("b/x.rs", "")]);
    }

    #[test]
    fn modules_between_braces_are_folders() {
        all_reached(&[
            ("src/lib.rs", "mod x; mod y { mod z; }"),
            ("src/x.rs", "mod y { mod z; }"),
            ("src/x/y/z.rs", ""),
            ("src/y/z.rs", ""),
        ]);
    }

    #[test]
    fn a_path_says_where_a_module_is() {
        all_reached(&[
            (
                "src/lib.rs",
                "#[path = \"other/x.rs\"] mod a; mod b; #[path = \"./in\"] mod c { mod d; #[path = \"../e.rs\"] mod e; }",
            ),
            ("src/other/x.rs", "mod y;"),
            ("src/other/y.rs", ""),
            ("src/b.rs", "#[path = \"c.rs\"] mod c;"),
            ("src/c.rs", ""),
            ("src/in/d.rs", ""),
            ("src/e.rs", ""),
        ]);
    }

    #[test]
    fn a_file_can_be_two_modules() {
        all_reached(&[("lib.rs", "#[path = \"x.rs\"] mod a; #[path = \"x.rs\"] mod b;"), ("x.rs", "")]);
    }

    #[test]
    fn a_path_can_depend_on_a_condition() {
        let library = "#[cfg_attr(unix, path = \"unix.rs\")] #[cfg_attr(windows, path = \"windows.rs\")] mod x;";
        all_reached(&[("lib.rs", library), ("unix.rs", "")]);
        all_reached(&[("lib.rs", library), ("x.rs", "")]);
    }

    #[test]
    fn a_module_that_is_not_there_is_a_reason_to_stop() {
        let said = reached(&[("src/lib.rs", "mod a; mod x;"), ("src/a.rs", "")], false);
        assert_eq!(said, Err("the module x of src/lib.rs is not in the list of files".into()));
        assert_eq!(reached(&[("lib.rs", "#[cfg(unix)] mod x; #[cfg(test)] mod y;")], false), Ok(vec!["lib.rs".into()]));
        assert!(reached(&[("lib.rs", "#[cfg(test)] mod y;")], true).is_err());
        assert!(reached(&[("lib.rs", "#[path = \"lib.rs\"] mod y;")], false).is_err());
        assert!(reached(&[], false).is_err());
    }

    #[test]
    fn a_file_that_a_macro_declares_is_a_module() {
        all_reached(&[("lib.rs", "choose! { if #[cfg(unix)] { mod x; } else { mod y; } }"), ("x.rs", "")]);
    }

    #[test]
    fn a_file_that_nobody_declares_is_not_a_module() {
        for library in [
            "const A: &str = include_str!(\"a.rs\");",
            "#[path = \"lib/b.rs\"] mod a; const A: &str = include_str!(\"a.rs\");",
            "make! { struct a; }",
        ] {
            let files = [("lib.rs", library), ("lib/b.rs", ""), ("a.rs", "fn f(")];
            assert!(reached(&files, false).is_ok(), "{library}");
        }
        let said = reached(&[("lib.rs", "mod a;"), ("a.rs", "\nfn f(")], false).unwrap_err();
        assert!(said.starts_with("a.rs, line 2: "), "{said}");
    }

    #[test]
    fn a_module_of_the_tests_is_not_there_without_them() {
        let files = [("lib.rs", "mod a; #[cfg(test)] mod b { mod c; }"), ("a.rs", "#![cfg(test)] mod d;")];
        assert_eq!(reached(&files, false).map(|it| it.len()), Ok(2));
        assert!(reached(&files, true).is_err());
    }
}
