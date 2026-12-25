//! What a build script looks at. When any of it changes, it has to run again, and only Cargo knows how.

use std::collections::BTreeSet;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::{fs, io};

use blake3::Hasher;
use serde::{Deserialize, Serialize};

use super::apart::{Apart, Seen};
use super::files::{Files, Stamp, full_stamp, time};
use super::reason::Reason;
use crate::cargo;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Watch {
    /// The package of the script.
    pub who: String,
    /// The file with what it said. Without it Cargo runs the script again.
    file: PathBuf,
    what: What,
    /// How all of that was, as one hash.
    how: String,
    /// What there was in the variables that it has named.
    seen: Seen,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
enum What {
    /// These files and directories, which it has named.
    Named(Vec<PathBuf>),
    /// It has not named any, so it is every file of its package, without those of the packages that are `inside`.
    All { package: PathBuf, inside: BTreeSet<PathBuf> },
}

/// A build script that has run.
pub(super) struct Ran<'a> {
    /// The name of its package.
    pub who: &'a str,
    /// Where that is.
    pub package: &'a Path,
    /// Where other packages are that somebody has inside of it.
    pub inside: BTreeSet<PathBuf>,
    /// Whether Cargo thinks that somebody works in that package.
    pub is_ours: bool,
    pub said: &'a str,
    /// The file with that. Its time is when the script started.
    pub file: &'a Path,
    pub at: Stamp,
}

impl Watch {
    /// What a script looks at. Nothing if none of it can change while the question is the same.
    pub fn new(ran: &Ran, files: &Files, apart: &Apart) -> Result<Option<Self>, Reason> {
        let said = ran.said.lines().map(str::trim).filter_map(|it| it.strip_prefix("cargo:"));
        let said: Vec<_> =
            said.map(|it| it.strip_prefix(':').unwrap_or(it)).filter_map(|it| it.split_once('=')).collect();
        let values = |key: &str| said.iter().filter(move |it| it.0 == key).map(|it| it.1).collect::<Vec<_>>();
        let (names, variables) = (values("rerun-if-changed"), values("rerun-if-env-changed"));
        let seen = apart.seen(&variables);
        let what = if !names.is_empty() {
            let paths = names.iter().map(|it| ran.package.join(it)).filter(|it| !cargo::is_downloaded(it));
            What::Named(paths.collect())
        } else if variables.is_empty() && ran.is_ours {
            What::All { package: ran.package.into(), inside: ran.inside.clone() }
        } else if !seen.is_empty() {
            What::Named(Vec::new())
        } else {
            return Ok(None);
        };
        // If any of it changed after the start, nobody knows what the script saw.
        let look = what.look(files).ok().filter(|it| it.newest < time(ran.at));
        let how = look.ok_or_else(|| Reason::Restless(ran.who.into()))?.name();
        Ok(Some(Self { who: ran.who.into(), file: ran.file.into(), what, how, seen }))
    }

    /// Why the script has to run again, if it does.
    pub fn changed(&self, files: &Files, apart: &Apart) -> Option<Reason> {
        if let Some(variable) = apart.changed(&self.seen) {
            return Some(Reason::Variable(variable.into()));
        }
        (!self.is_same(files)).then(|| Reason::Watched(self.who.clone()))
    }

    /// Has Cargo run the script again if any of that has changed. If the script has not named anything, Cargo goes by
    /// the last date in the package, so it does not see that a file is gone.
    pub fn forget(&self, files: &Files) {
        if !self.is_same(files) {
            _ = fs::remove_file(&self.file);
        }
    }

    fn is_same(&self, files: &Files) -> bool {
        self.what.look(files).is_ok_and(|it| it.name() == self.how)
    }
}

impl What {
    /// Looks at it as it is now. An error means that Cargo runs the script every time, or that we cannot see all of it.
    fn look(&self, files: &Files) -> io::Result<Look> {
        let mut look = Look::default();
        match self {
            Self::Named(paths) => paths.iter().try_for_each(|it| look.add_all(it, files))?,
            Self::All { package, inside } => {
                let all = files.reached(package, inside).ok_or_else(|| io::Error::other("there is more in it"))?;
                // One that leads nowhere does not matter to Cargo.
                all.iter().for_each(|(path, stamp)| look.add(path, stamp.unwrap_or_default()));
            }
        }
        Ok(look)
    }
}

/// How some files are.
#[derive(Default)]
struct Look {
    key: Hasher,
    /// The time of the last one that was written.
    newest: (i64, i64),
}

impl Look {
    fn add(&mut self, path: &Path, stamp: Stamp) {
        self.key.update(path.as_os_str().as_bytes()).update(&[0]);
        stamp.iter().for_each(|it| _ = self.key.update(&it.to_le_bytes()));
        self.newest = self.newest.max(time(stamp));
    }

    /// Adds a file, or a directory with all that is in it. If it is not there, Cargo runs the script every time.
    fn add_all(&mut self, path: &Path, files: &Files) -> io::Result<()> {
        self.add(path, before(path, files).ok_or(io::ErrorKind::NotFound)?);
        if !path.is_dir() {
            return Ok(());
        }
        let mut inside = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
        inside.sort_by_key(fs::DirEntry::file_name);
        for it in inside {
            let (path, is_link) = (it.path(), it.file_type()?.is_symlink());
            if !is_link {
                self.add_all(&path, files)?;
            } else if path.is_dir() {
                return Err(io::Error::other("a link to a directory may lead back here"));
            } else {
                // It may lead nowhere, and Cargo does not mind.
                self.add(&path, before(&path, files).unwrap_or_default());
            }
        }
        Ok(())
    }

    fn name(&self) -> String {
        self.key.finalize().to_string()
    }
}

/// How a file was when somebody looked. Whoever puts another one in its place while everything is built can give it an
/// older date, and then only this shows that it is another one. If nobody has looked at it, how it is now.
fn before(path: &Path, files: &Files) -> Option<Stamp> {
    // `../data` has another name there.
    files.get(path).or_else(|| files.get(&path.canonicalize().ok()?)).or_else(|| full_stamp(path))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::time::UNIX_EPOCH;

    use chispa_vandal::read_damaged;

    use super::super::apart::testing::apart;
    use super::super::part::testing::tick;
    use super::*;

    struct Package {
        /// As links lead to it.
        root: PathBuf,
        _dir: tempfile::TempDir,
    }

    impl Package {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let it = Self { root: dir.path().canonicalize().unwrap(), _dir: dir };
            for path in ["build.rs", "src/lib.rs", "data/one", "data/deep/two", "protos/a.proto"] {
                it.write(path, path);
            }
            it
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn files(&self) -> Files {
            Files::read(&self.root)
        }

        /// What a script looks at that has just run and said this.
        fn watch(&self, said: &str) -> Result<Option<Watch>, Reason> {
            Watch::new(&self.ran(said), &self.files(), &apart(&[]))
        }

        fn has_changed(&self, watch: &Watch) -> bool {
            watch.changed(&self.files(), &apart(&[])).is_some()
        }

        fn ran<'a>(&'a self, said: &'a str) -> Ran<'a> {
            let inside = [self.root.join("inner")].into();
            let file = Path::new("/nobody/keeps/what/it/said");
            Ran { who: "leaf", package: &self.root, inside, is_ours: true, said, file, at: [0, i64::MAX, 0, 0] }
        }

        /// Whether a script that said this has to run again after an edit.
        fn notices(&self, said: &str, edit: &str) -> bool {
            let watch = self.watch(said).unwrap().unwrap();
            assert!(!self.has_changed(&watch), "{said}");
            self.write(edit, "something longer than any path");
            self.has_changed(&watch)
        }
    }

    #[test]
    fn what_it_names_is_what_it_looks_at() {
        let said = "hello\ncargo:rerun-if-changed=build.rs\n  cargo::rerun-if-changed=data \ncargo::rustc-cfg=x\n";
        for (edit, is_seen) in [
            ("build.rs", true),
            ("data/one", true),
            ("data/deep/two", true),
            ("data/deep/new", true),
            ("src/lib.rs", false),
            ("protos/a.proto", false),
        ] {
            assert_eq!(Package::new().notices(said, edit), is_seen, "{edit}");
        }
        let package = Package::new();
        let watch = package.watch(said).unwrap().unwrap();
        fs::remove_file(package.root.join("data/one")).unwrap();
        assert!(package.has_changed(&watch), "one that is gone");
    }

    /// A program can give a file that it has written the date of before.
    #[test]
    fn a_date_that_somebody_puts_back_hides_nothing() {
        for said in ["", "cargo::rerun-if-changed=data", "cargo::rerun-if-changed=data/one"] {
            let package = Package::new();
            let watch = package.watch(said).unwrap().unwrap();
            let file = fs::File::options().write(true).open(package.root.join("data/one")).unwrap();
            let date = file.metadata().unwrap().modified().unwrap();
            tick();
            package.write("data/one", "data/two");
            file.set_modified(date).unwrap();
            assert!(package.has_changed(&watch), "{said}");
        }
    }

    /// Cargo and the others are still building by then, and nobody knows which of the two the script has read.
    #[test]
    fn one_that_takes_the_place_of_another_meanwhile_counts() {
        for named in ["data", "data/one", "data/deep/../one"].map(|it| format!("cargo::rerun-if-changed={it}")) {
            let package = Package::new();
            let before = package.files();
            let aside = tempfile::NamedTempFile::new_in(&package.root).unwrap();
            fs::write(&aside, "data/two").unwrap();
            aside.as_file().set_modified(UNIX_EPOCH).unwrap();
            aside.persist(package.root.join("data/one")).unwrap();
            let watch = Watch::new(&package.ran(&named), &before, &apart(&[])).unwrap().unwrap();
            assert!(package.has_changed(&watch), "{named}");
        }
    }

    #[test]
    fn one_that_names_nothing_looks_at_its_whole_package() {
        for edit in ["src/lib.rs", "README.md", "data/deep/two"] {
            assert!(Package::new().notices("cargo::rustc-env=ONE=1", edit), "{edit}");
        }
        let package = Package::new();
        assert_eq!(package.watch("cargo::rerun-if-env-changed=CC"), Ok(None), "only a variable");
        let ran = Ran { is_ours: false, at: [0; 4], ..package.ran("") };
        let watch = Watch::new(&ran, &package.files(), &apart(&[]));
        assert_eq!(watch, Ok(None), "nobody changes what Cargo has downloaded");
    }

    #[test]
    fn it_runs_again_if_something_is_gone() {
        let (package, kept) = (Package::new(), tempfile::NamedTempFile::new().unwrap());
        let ran = Ran { file: kept.path(), ..package.ran("") };
        let watch = Watch::new(&ran, &package.files(), &apart(&[])).unwrap().unwrap();
        watch.forget(&package.files());
        assert!(kept.path().exists(), "nothing has changed");
        fs::remove_file(package.root.join("data/one")).unwrap();
        watch.forget(&package.files());
        assert!(!kept.path().exists());
    }

    #[test]
    fn a_variable_of_the_terminal_counts_only_for_whoever_names_it() {
        let package = Package::new();
        let files = package.files();
        for said in ["", "cargo::rerun-if-changed=data\n"] {
            let said = format!("{said}cargo:rerun-if-env-changed=level\ncargo::rerun-if-env-changed=CC");
            let watch = Watch::new(&package.ran(&said), &files, &apart(&[("level", "1")])).unwrap().unwrap();
            assert_eq!(watch.changed(&files, &apart(&[("level", "1"), ("term", "2"), ("CC", "3")])), None);
            assert_eq!(watch.changed(&files, &apart(&[("level", "2")])), Some(Reason::Variable("level".into())));
        }
    }

    #[test]
    fn the_package_of_a_workspace_does_not_have_the_others_inside() {
        assert!(!Package::new().notices("", "inner/src/lib.rs"));
        assert!(Package::new().notices("", "nobody/told/us/that/this/is/one/Cargo.toml"));
        let package = Package::new();
        package.write("inner/data/three", "3");
        symlink("inner/data", package.root.join("link")).unwrap();
        let watch = package.watch("").unwrap().unwrap();
        package.write("inner/src/lib.rs", "");
        assert!(!package.has_changed(&watch));
        package.write("inner/data/three", "33");
        assert!(package.has_changed(&watch), "this one is also in the other");
    }

    #[test]
    fn what_a_link_leads_to_counts() {
        let elsewhere = Package::new();
        let package = Package::new();
        symlink(elsewhere.root.join("data/one"), package.root.join("data/link")).unwrap();
        for said in ["", "cargo::rerun-if-changed=data", "cargo::rerun-if-changed=data/link"] {
            let watch = package.watch(said).unwrap().unwrap();
            assert!(!package.has_changed(&watch));
            elsewhere.write("data/one", &format!("another one, because of {said}"));
            assert!(package.has_changed(&watch), "{said}");
        }
    }

    #[test]
    fn if_nobody_can_tell_we_do_not_guess() {
        let package = Package::new();
        let restless = || Err(Reason::Restless("leaf".into()));
        assert_eq!(package.watch("cargo::rerun-if-changed=nothing"), restless());
        let (data, everything) = ("cargo::rerun-if-changed=data", "");
        symlink("nowhere", package.root.join("data/link")).unwrap();
        assert!(package.watch(data).is_ok() && package.watch(everything).is_ok());
        symlink("..", package.root.join("data/up")).unwrap();
        assert_eq!(package.watch(data), restless());
        assert!(package.watch(everything).is_ok(), "it leads to where we have been");
        symlink("/", package.root.join("away")).unwrap();
        assert_eq!(package.watch(everything), restless());

        // Somebody wrote a file while the script was running.
        let package = Package::new();
        let at = full_stamp(&package.root.join("data/one")).unwrap();
        let ran = Ran { at, ..package.ran(data) };
        assert_eq!(Watch::new(&ran, &package.files(), &apart(&[])), restless());
    }

    #[test]
    fn what_a_damaged_script_says_breaks_nothing() {
        let package = Package::new();
        let said = "cargo:rerun-if-changed=build.rs\n  cargo::rerun-if-changed=data \n\
                    cargo::rerun-if-env-changed=CC\ncargo:rustc-cfg=x\n";
        let (files, apart) = (package.files(), apart(&[("CC", "cc")]));
        read_damaged(&[said], move |text| {
            let said = String::from_utf8_lossy(text);
            if let Ok(Some(watch)) = Watch::new(&package.ran(&said), &files, &apart) {
                assert_eq!(watch.changed(&files, &apart), None);
            }
        });
    }
}
