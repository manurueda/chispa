//! The packages about which the cache was wrong. None of what they compile is shared any more.
//!
//! ```text
//! wrong/mid/0.1.0-f8bcd6171af60275/
//!     report.txt    what happened, for a person
//!     kept/         what was in the cache
//!     made/         what the compiler makes now of the same
//!     forgotten/    the target directories where Cargo does not have it any more
//! ```
//!
//! Something counts for them that we do not see, so it could happen again with any other result. Whoever deletes the
//! folder has the package shared again. A version of ours that keeps its results in another way does not look at it.

use std::ffi::OsStr;
use std::fs::{self, DirBuilder};
use std::io::{self, ErrorKind};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use chispa_process::files::if_there;

use crate::apart;
use crate::inputs::Environment;
use crate::key::Key;

const WRONG: &str = "wrong";

/// The name of the report in the folder of a package.
pub(crate) const REPORT: &str = "report.txt";

/// Where the wrong results of a package would be. `directory` is the one of the package, by the name that it has in
/// every worktree.
pub(crate) fn place(cache: &Path, environment: &Environment, directory: &str) -> PathBuf {
    let about = |it: &str| environment.get(it).map(String::as_str).unwrap_or("unknown");
    let (name, version) = (about("CARGO_PKG_NAME"), about("CARGO_PKG_VERSION"));
    let mut key = Key::new("wrong");
    for (what, value) in [("name", name), ("version", version), ("directory", directory)] {
        key.add(what, value);
    }
    // These are the variables of somebody, who can write anything there.
    let clean = |it: &str| it.replace(|it: char| !it.is_alphanumeric() && !"-_+".contains(it), "_");
    let version = version.split('.').map(clean).collect::<Vec<_>>().join(".");
    cache.join(WRONG).join(clean(name)).join(format!("{version}-{}", &key.digest().to_string()[..16]))
}

/// Puts a folder with both results and the report in the place of its package.
pub(crate) fn keep(folder: &Path, place: &Path) -> io::Result<()> {
    make(place.parent().unwrap_or(place))?;
    match fs::rename(folder, place) {
        // Somebody else has found it at the same time.
        Err(_) if place.exists() => Ok(()),
        done => done,
    }
}

/// Makes a folder that nobody else can open, and those above it. It has code of somebody.
pub(crate) fn make(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

/// A package about which the cache was wrong.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Wrong {
    /// Its name.
    pub package: String,
    /// Which version of it.
    pub version: String,
    /// The file that says what happened.
    pub report: PathBuf,
}

/// All of them in the cache that is in a directory, in alphabetical order. If we cannot look now, that does not mean
/// that there is nothing.
pub fn wrong(cache: &Path) -> io::Result<Vec<Wrong>> {
    let text = |it: &OsStr| it.to_string_lossy().into_owned();
    let mut all = Vec::new();
    for package in inside(&cache.join(WRONG))? {
        for folder in inside(&package)? {
            let name = text(folder.file_name().unwrap_or_default());
            let version = name.rsplit_once('-').map_or(&*name, |it| it.0).to_owned();
            let package = text(package.file_name().unwrap_or_default());
            all.push(Wrong { package, version, report: folder.join(REPORT) });
        }
    }
    all.sort_unstable();
    Ok(all)
}

/// Makes Cargo build those packages again in a target directory, because what it has there may have come from the
/// cache. Once for each of them is enough, since nobody takes them from it any more.
pub fn forget_wrong(cache: &Path, target: &Path) -> io::Result<()> {
    let mut name = Key::new("target");
    name.add("directory", &target.to_string_lossy());
    let name = name.digest().to_string();
    for it in wrong(cache)? {
        let done = it.report.with_file_name("forgotten").join(&name);
        if !done.is_dir() {
            forget(target, &it.package)?;
            make(&done)?;
        }
    }
    Ok(())
}

/// Takes away what Cargo goes by to know that it has built a package. Only the files, because somebody else may be
/// building it now, and needs the folders.
fn forget(target: &Path, package: &str) -> io::Result<()> {
    let mut profiles = inside(target)?;
    // For another machine than this one, the profiles are one level below.
    for at in 0..profiles.len() {
        profiles.extend(inside(&profiles[at])?);
    }
    for profile in profiles {
        let of_newer_cargos =
            inside(&profile.join("build").join(package))?.into_iter().map(|it| it.join("fingerprint"));
        let is_its = |it: &PathBuf| {
            let hash =
                it.file_name().and_then(OsStr::to_str).and_then(|it| it.strip_prefix(package)?.strip_prefix('-'));
            hash.is_some_and(|it| !it.contains('-'))
        };
        let of_older_ones = inside(&profile.join(".fingerprint"))?.into_iter().filter(is_its);
        for folder in of_newer_cargos.chain(of_older_ones) {
            for file in inside(&folder)? {
                apart::tell_others(&file)?;
                if_there(fs::remove_file(file))?;
            }
        }
    }
    Ok(())
}

/// What there is in a folder, which may not be one, or not be there.
fn inside(folder: &Path) -> io::Result<Vec<PathBuf>> {
    match fs::read_dir(folder) {
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(Vec::new()),
        found => found?.map(|it| Ok(it?.path())).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_has_a_place_of_its_own() {
        let place = |name: &str, version: &str, directory: &str| {
            let variables = [("CARGO_PKG_NAME", name), ("CARGO_PKG_VERSION", version)];
            let environment = variables.map(|(name, value)| (name.to_owned(), value.to_owned())).into();
            let place = place(Path::new("/cache"), &environment, directory);
            place.strip_prefix("/cache/wrong").unwrap().to_str().unwrap().to_owned()
        };
        let leaf = place("leaf", "1.0.0+a", "leaf");
        assert!(leaf.starts_with("leaf/1.0.0+a-") && leaf.len() == "leaf/1.0.0+a-".len() + 16, "{leaf}");
        assert_eq!(leaf, place("leaf", "1.0.0+a", "leaf"));
        for other in [("leaf", "1.0.1", "leaf"), ("lea", "1.0.0+a", "leaf"), ("leaf", "1.0.0+a", "other/leaf")] {
            assert_ne!(leaf, place(other.0, other.1, other.2));
        }
        assert!(place("../x", "../1", "x").starts_with("___x/.._1-"), "{}", place("../x", "../1", "x"));
    }

    /// Leaves a wrong result of `leaf` in a cache.
    fn be_wrong(cache: &Path, text: &str) -> PathBuf {
        let (folder, place) = (cache.join(text), cache.join("wrong/leaf/1.0.0-rc.1-0123456789abcdef"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join(REPORT), text).unwrap();
        keep(&folder, &place).unwrap();
        place
    }

    #[test]
    fn nobody_else_can_look_at_what_was_wrong() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        be_wrong(dir.path(), "one");
        forget_wrong(dir.path(), &dir.path().join("target")).unwrap();
        for folder in ["", "/leaf", "/leaf/1.0.0-rc.1-0123456789abcdef/forgotten"] {
            let about = fs::metadata(dir.path().join(format!("{WRONG}{folder}"))).unwrap();
            assert_eq!(about.permissions().mode() & 0o777, 0o700, "{folder}");
        }
    }

    #[test]
    fn whoever_comes_second_finds_it_done() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(wrong(dir.path()).unwrap(), []);
        let place = be_wrong(dir.path(), "one");
        be_wrong(dir.path(), "two");
        let expected = Wrong { package: "leaf".into(), version: "1.0.0-rc.1".into(), report: place.join(REPORT) };
        assert_eq!(wrong(dir.path()).unwrap(), [expected]);
        assert_eq!(fs::read_to_string(place.join(REPORT)).unwrap(), "one");
    }

    /// Nobody can look in a folder with this name, whoever they are.
    #[test]
    fn if_we_cannot_look_something_may_be_wrong() {
        let (dir, nowhere) = (tempfile::tempdir().unwrap(), Path::new("no\0where"));
        assert!(wrong(nowhere).is_err());
        assert!(forget_wrong(nowhere, dir.path()).is_err());
        be_wrong(dir.path(), "one");
        assert!(forget_wrong(dir.path(), nowhere).is_err());
        let done = dir.path().join("wrong/leaf/1.0.0-rc.1-0123456789abcdef/forgotten");
        assert!(!done.exists(), "it has to be done the next time");
    }

    #[test]
    fn cargo_does_not_have_it_any_more() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        let its = [
            "debug/build/leaf/0011/fingerprint/lib-leaf",
            "debug/build/leaf/0022/fingerprint/invoked.timestamp",
            "aarch64-apple-darwin/release/build/leaf/0011/fingerprint/lib-leaf",
            "debug/.fingerprint/leaf-0011/lib-leaf",
        ];
        let others = [
            "debug/build/leaf/0011/out/libleaf.rlib",
            "debug/build/leaf-more/0011/fingerprint/lib-leaf_more",
            "debug/.fingerprint/leaf-more-0011/lib-leaf_more",
            "debug/.fingerprint/leaflet-0011/lib-leaflet",
        ];
        let write = || {
            for file in its.iter().chain(&others).map(|it| target.join(it)) {
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, "").unwrap();
            }
        };
        let left = || its.iter().chain(&others).copied().filter(|it| target.join(it).exists()).collect::<Vec<_>>();
        let all = [&its[..], &others].concat();

        write();
        forget_wrong(dir.path(), &target).unwrap();
        assert_eq!(left(), all, "nothing is wrong");
        be_wrong(dir.path(), "one");
        forget_wrong(dir.path(), &target).unwrap();
        assert_eq!(left(), others);
        assert!(target.join("debug/build/leaf/0011/fingerprint").is_dir(), "somebody may be about to write in it");
        write();
        forget_wrong(dir.path(), &target).unwrap();
        assert_eq!(left(), all, "what is there now did not come from the cache");
        // Another target directory has not been cleaned yet.
        let another = dir.path().join("another");
        fs::rename(&target, &another).unwrap();
        forget_wrong(dir.path(), &another).unwrap();
        forget_wrong(dir.path(), &dir.path().join("none")).unwrap();
        fs::rename(&another, &target).unwrap();
        assert_eq!(left(), others);
    }
}
