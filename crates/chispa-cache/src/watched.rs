//! Everything that a compile looked at.
//!
//! rustc names the files it opened. It does not name those it looked for and did not find, so we add the
//! other place where each module could have been: `parser/mod.rs` for `parser.rs`. What its macros looked at
//! comes from watching them.

use std::collections::BTreeSet;

use crate::dep_info::DepInfo;
use crate::roots::{PROFILE, Roots};
use crate::watcher::Seen;

/// How the libraries of the macros start that put files into a program, and next to each one when it was changed and
/// made: those of `rust-embed` and of its sister for the web. A server says it to browsers. Of other macros we cannot
/// tell, because whoever only wants to know whether a file is there gets its dates too.
const WRITES_DATES: &str = "librust_embed";

/// Paths and variables whose state is part of what a result was made from, by their neutral names.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Watched {
    pub files: BTreeSet<String>,
    /// Folders whose list of names somebody read.
    pub folders: BTreeSet<String>,
    /// What must go on being there, whatever is in it.
    pub present: BTreeSet<String>,
    /// What must go on not being there.
    pub absent: BTreeSet<String>,
    /// Other places of modules where there is something too. rustc refuses a module with two files, so one of them is
    /// not a module, or it has come since rustc looked.
    pub twins: BTreeSet<String>,
    /// What must go on leading to the same place.
    pub links: BTreeSet<String>,
    pub variables: BTreeSet<String>,
    /// Programs that ran. Only what counts of them when they run matters.
    pub programs: BTreeSet<String>,
    /// What must go on being there and being as long as it is.
    pub sizes: BTreeSet<String>,
    /// What must go on having the same dates.
    pub dates: BTreeSet<String>,
    /// Libraries of which only matters what they show to whoever compiles with them.
    pub shows: BTreeSet<String>,
    /// Folders where somebody looked for libraries.
    pub libraries: BTreeSet<String>,
    /// Whether somebody went through all the variables.
    pub all_variables: bool,
    /// Whether somebody asked for the date.
    pub date: bool,
    /// What the code or a macro looked at in the profile. The libraries are not here, because Cargo says where they
    /// are.
    pub in_profile: BTreeSet<String>,
    /// Whether a macro looked at something of the worktree, or near it, that is not in the profile.
    pub leaves_profile: bool,
}

impl Watched {
    /// What rustc says it read, and what it could have read instead.
    pub fn new(read: &DepInfo, roots: &Roots) -> Self {
        let files: BTreeSet<_> = read.files.iter().map(|it| roots.name(it)).collect();
        // What Cargo downloads does not change. It is where every worktree has it, so its name is the whole path.
        let may_change = |it: &&String| !roots.is_download || !it.starts_with('/');
        let twins = files.iter().filter(may_change).filter_map(|it| twin(it));
        let (twins, absent) = twins.partition(|it| roots.path(it).exists());
        let variables = read.variables.iter().cloned().collect();
        let in_profile = files.iter().filter(|it| it.starts_with(PROFILE)).cloned().collect();
        Self { absent, twins, variables, in_profile, files, ..Self::default() }
    }

    /// Adds what macros looked at.
    pub fn add(&mut self, seen: Seen, roots: &Roots) {
        let names = |paths: &BTreeSet<String>| paths.iter().map(|it| roots.name(it)).collect::<Vec<_>>();
        let looked_at = [&seen.files, &seen.folders, &seen.present, &seen.sizes, &seen.absent, &seen.links];
        let looked_at: BTreeSet<_> = looked_at.into_iter().flatten().map(|it| roots.name(it)).collect();
        // The compiler and the system do not always say in the same way where a library is.
        let libraries: BTreeSet<_> = seen.opened.iter().flatten().map(|it| roots.name(it)).collect();
        let (inside, outside): (Vec<_>, Vec<_>) =
            looked_at.difference(&libraries).cloned().partition(|it| it.starts_with(PROFILE));
        self.in_profile.extend(inside);
        self.leaves_profile |= outside.iter().any(|it| !it.starts_with('/') || roots.is_near(it));
        // Some programs open folders as if they were files.
        let (folders, files): (Vec<_>, Vec<_>) = names(&seen.files).into_iter().partition(|it| roots.path(it).is_dir());
        if seen.files.iter().any(|it| writes_dates(it)) {
            // The macros themselves are new in each target directory, and nobody puts them into a program.
            self.dates.extend(files.iter().filter(|it| !libraries.contains(*it)).cloned());
        }
        self.files.extend(files);
        self.folders.extend(folders);
        self.folders.extend(names(&seen.folders));
        self.present.extend(names(&seen.present));
        self.sizes.extend(names(&seen.sizes));
        self.absent.extend(names(&seen.absent));
        self.links.extend(names(&seen.links));
        self.variables.extend(seen.variables);
    }
}

/// Whether something that the system has loaded for a macro is a library of one that writes dates.
fn writes_dates(file: &str) -> bool {
    file.rsplit('/').next().is_some_and(|it| it.starts_with(WRITES_DATES))
}

/// The other file where rustc looks for a module, given the one where it was.
fn twin(file: &str) -> Option<String> {
    let module = file.strip_suffix(".rs")?;
    Some(match module.strip_suffix("/mod") {
        Some(folder) => format!("{folder}.rs"),
        None => format!("{module}/mod.rs"),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|it| it.to_string()).collect()
    }

    #[test]
    fn a_module_can_be_in_two_places() {
        assert_eq!(twin("leaf/src/parser.rs").as_deref(), Some("leaf/src/parser/mod.rs"));
        assert_eq!(twin("leaf/src/parser/mod.rs").as_deref(), Some("leaf/src/parser.rs"));
        assert_eq!(twin("<profile>/build/x/out/table.rs").as_deref(), Some("<profile>/build/x/out/table/mod.rs"));
        assert_eq!(twin("leaf/README.md"), None);
    }

    /// The code can name a file that is not in the worktree, and somebody edits that one too.
    #[test]
    fn a_file_outside_can_be_in_two_places_too_unless_cargo_downloaded_it() {
        let list = |source: &str| DepInfo::read(&format!("a.d: {source}\n\n{source}:\n"), &Default::default()).unwrap();
        let member = Roots::of_member(Path::new("/home/w"));
        assert_eq!(Watched::new(&list("/home/common/all.rs"), &member).absent, set(&["/home/common/all/mod.rs"]));
        let serde = Path::new("/home/.cargo/registry/src/index/serde-1.0.228");
        let download = Roots::of_script(serde, [(PROFILE, "/home/w/target/debug".into())]);
        assert_eq!(Watched::new(&list(&serde.join("src/de.rs").to_string_lossy()), &download).absent, set(&[]));
        let made = Watched::new(&list("/home/w/target/debug/build/serde-1/out/de.rs"), &download).absent;
        assert_eq!(made, set(&["<profile>/build/serde-1/out/de/mod.rs"]));
    }

    #[test]
    fn what_rustc_says_and_what_it_does_not_say() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().to_str().unwrap();
        for file in ["leaf/src/lib.rs", "leaf/src/a.rs", "leaf/src/b.rs", "leaf/src/b/mod.rs"] {
            let file = dir.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        let list = format!("leaf/src/lib.rs {here}/leaf/src/a.rs leaf/src/a.rs leaf/src/b.rs");
        let each: String = list.split(' ').map(|it| format!("{it}:\n")).collect();
        let read =
            DepInfo::read(&format!("a.d: {list}\n\n{each}\n# env-dep:A\n# env-dep:B\n"), &Default::default()).unwrap();
        let roots = Roots::of_member(dir.path());
        let watched = Watched::new(&read, &roots);
        let files = ["leaf/src/a.rs", "leaf/src/b.rs", "leaf/src/lib.rs"];
        assert_eq!(watched.files, set(&files), "each one once, under one name");
        assert_eq!(watched.absent, set(&["leaf/src/a/mod.rs", "leaf/src/lib/mod.rs"]));
        assert_eq!(watched.twins, set(&["leaf/src/b/mod.rs"]));
        assert_eq!(watched.variables, set(&["A", "B"]));
        assert!(watched.folders.is_empty() && watched.present.is_empty());
    }

    #[test]
    fn what_rustc_reads_of_the_profile_is_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().display();
        let made = ["a", "b"].map(|it| format!("{here}/target/debug/build/{it}/out/table.rs"));
        let list = format!("leaf/src/lib.rs {}", made.join(" "));
        let each: String = list.split(' ').map(|it| format!("{it}:\n")).collect();
        let read = DepInfo::read(&format!("a.d: {list}\n\n{each}"), &Default::default()).unwrap();
        let watched = Watched::new(&read, &Roots::of_member(dir.path()));
        assert_eq!(watched.in_profile, set(&["<profile>/build/a/out/table.rs", "<profile>/build/b/out/table.rs"]));
    }

    /// Cargo says where the libraries are. For anything else, somebody has to know the way.
    #[test]
    fn what_macros_looked_at_is_in_the_profile_or_not() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("disk/w/target/debug")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("disk/w"), dir.path().join("w")).unwrap();
        let roots = Roots::of_member(&dir.path().join("w"));
        let place = |name: &str| BTreeSet::from([dir.path().canonicalize().unwrap().join(name).display().to_string()]);
        let opened = Some(BTreeSet::from([dir.path().join("w/target/debug/libmac.dylib").display().to_string()]));
        for (path, in_profile, leaves_profile) in [
            ("disk/w/target/debug/libmac.dylib", set(&[]), false),
            ("disk/w/target/debug/words.txt", set(&["<profile>/words.txt"]), false),
            ("disk/w/target/words.txt", set(&[]), true),
            ("disk/words.txt", set(&[]), true),
        ] {
            for list in [|it| Seen { absent: it, ..Seen::default() }, |it| Seen { files: it, ..Seen::default() }] {
                let mut watched = Watched::default();
                watched.add(Seen { opened: opened.clone(), ..list(place(path)) }, &roots);
                assert_eq!((&watched.in_profile, watched.leaves_profile), (&in_profile, leaves_profile), "{path}");
            }
        }
    }

    #[test]
    fn the_dates_count_of_what_is_put_into_a_program_with_them() {
        let roots = Roots::of_member(Path::new("/w"));
        let dates = |library: &str| {
            let library = format!("/w/target/debug/deps/{library}");
            let (files, opened) = (["/w/web/logo.svg".into(), library.clone()].into(), Some([library].into()));
            let mut watched = Watched::default();
            watched.add(Seen { files, opened, ..Seen::default() }, &roots);
            watched.dates
        };
        for library in ["librust_embed_impl-0f.dylib", "librust_embed_for_web_impl-0f.dylib"] {
            assert_eq!(dates(library), set(&["web/logo.svg"]), "{library}");
        }
        assert_eq!(dates("libserde_derive-0f.dylib"), set(&[]));
    }

    #[test]
    fn what_macros_looked_at_gets_neutral_names() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("leaf/sql")).unwrap();
        let roots = Roots::of_member(dir.path());
        let here = |names: &[&str]| names.iter().map(|it| dir.path().join(it).display().to_string()).collect();
        let seen = Seen {
            files: here(&["leaf/../words.txt", "leaf/sql"]),
            folders: here(&["leaf"]),
            present: here(&["target/debug/build/x"]),
            sizes: here(&["leaf/words.txt"]),
            absent: here(&["leaf/.env"]),
            links: here(&["leaf/now"]),
            variables: set(&["HOME"]),
            opened: None,
        };
        let mut watched = Watched::default();
        watched.add(seen, &roots);
        assert_eq!(watched.files, set(&["leaf/../words.txt"]));
        assert_eq!(watched.folders, set(&["leaf", "leaf/sql"]));
        assert_eq!(watched.present, set(&["<profile>/build/x"]));
        assert_eq!(watched.sizes, set(&["leaf/words.txt"]));
        assert_eq!(watched.links, set(&["leaf/now"]));
        assert_eq!(watched.absent, set(&["leaf/.env"]));
        assert_eq!(watched.variables, set(&["HOME"]));
    }
}
