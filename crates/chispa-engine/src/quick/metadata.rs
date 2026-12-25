//! Metadata that look older than they are.
//!
//! [Since 1.90](https://github.com/rust-lang/rust/pull/114669) rustc does not write the metadata of a crate that shows
//! the same as the last time. It gives a second name to those that it remembers, and they keep their old date. For the
//! library of a crate above, Cargo looks at nothing else. So after an edit in a library in C, `cargo test -p leaf` and
//! then `cargo test` run the programs of before, for as long as nobody edits anything else.
//!
//! Where the shared cache compiles, it gives them the date of now. This is for what somebody else has left: plain Cargo
//! in the project itself, or any Cargo while the cache is off, has another program in its place, or cannot share a
//! compile.
//!
//! [Since 1.102](https://github.com/rust-lang/cargo/pull/17732) Cargo goes by when it started to make each thing. Once
//! nobody asks an older one, this file can go.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use std::{io, iter, process, slice};

use super::Lock;
use super::dates::inside;
use super::profiles::profiles;

/// Gives the metadata in a target directory a date as if rustc had written them, for each profile for which nobody is
/// building now. Cargo only waits for whoever builds for the same one, so nobody has to wait for the others here.
pub fn date_metadata(target: &Path) {
    for profile in profiles(target).iter().filter(|it| Lock::is_in(it)) {
        let profile = slice::from_ref(profile);
        _ = Lock::take_all(profile).map(|_alone| date(profile));
    }
}

/// The same in the directories of these profiles. Nobody else can be building there meanwhile. What is not possible
/// stays as with plain Cargo.
pub(super) fn date(profiles: &[PathBuf]) {
    let files = profiles.iter().flat_map(|it| folders(it)).flat_map(|it| inside(&it));
    // First all of them, because each one that changes changes the folder too.
    let files: Vec<_> = files.filter(|it| it.extension().is_some_and(|it| it == "rmeta")).collect();
    files.iter().for_each(|it| _ = date_one(it));
}

/// Where rustc leaves libraries. Until 1.100 all those of a profile are together.
fn folders(profile: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let of_packages = inside(&profile.join("build")).flat_map(|it| inside(&it)).map(|it| it.join("out"));
    iter::once(profile.join("deps")).chain(of_packages)
}

fn date_one(metadata: &Path) -> io::Result<()> {
    let Some(date) = left_since(metadata)? else { return Ok(()) };
    // The file belongs to what rustc remembers too, and maybe to another worktree (`cp -l`). There a new date would
    // hide that something else has changed. So this one gets a copy.
    let copy = metadata.with_file_name(format!(".chispa-{}", process::id()));
    let copied = fs::copy(metadata, &copy).and_then(|_| File::open(&copy)?.set_modified(date));
    copied.and_then(|()| fs::rename(&copy, metadata)).inspect_err(|_| _ = fs::remove_file(&copy))
}

/// When rustc ran, if it has left the metadata of before. It always writes the list of what it reads, then the
/// metadata, and the code at the end. If the code is older than the list, somebody else has written that. If there is
/// no code, somebody only checks, and there Cargo gives them a date itself.
fn left_since(metadata: &Path) -> io::Result<Option<SystemTime>> {
    let name = metadata.file_stem().unwrap_or_default().to_string_lossy();
    let list = metadata.with_file_name(format!("{}.d", name.strip_prefix("lib").unwrap_or(&name)));
    let modified = |file: &Path| fs::metadata(file)?.modified();
    let (ran, ended) = (modified(&list)?, modified(&metadata.with_extension("rlib"))?);
    Ok((modified(metadata)? < ran && ran <= ended).then_some(ran))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;
    use std::time::Duration;

    use super::*;

    /// A library that rustc has made for a profile, in one of its folders, with these dates in seconds, and its
    /// metadata.
    fn library(profile: &Path, folder: &str, dates: [u64; 3]) -> PathBuf {
        let folder = profile.join(folder);
        fs::create_dir_all(&folder).unwrap();
        let files = ["libleaf-0123.rmeta", "leaf-0123.d", "libleaf-0123.rlib"].map(|it| folder.join(it));
        for (file, date) in files.iter().zip(dates) {
            fs::write(file, "what it says").unwrap();
            File::options().write(true).open(file).unwrap().set_modified(at(date)).unwrap();
        }
        files.into_iter().next().unwrap()
    }

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn metadata_that_rustc_has_left_get_the_date_of_when_it_ran() {
        let dir = tempfile::tempdir().unwrap();
        let profiles = ["debug", "x86_64-unknown-linux-gnu/release"].map(|it| dir.path().join(it));
        for (profile, folder) in profiles.iter().flat_map(|it| [(it, "deps"), (it, "build/leaf/0123/out")]) {
            for (dates, expected) in [([1, 5, 9], 5), ([6, 5, 9], 6), ([5, 5, 5], 5), ([1, 9, 5], 1)] {
                let metadata = library(profile, folder, dates);
                date(&profiles);
                assert_eq!(fs::metadata(&metadata).unwrap().modified().unwrap(), at(expected), "{folder} {dates:?}");
                assert_eq!(inside(metadata.parent().unwrap()).count(), 3, "nothing else is left there");
            }
        }
    }

    #[test]
    fn what_is_checked_only_and_what_is_no_library_stay_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        for goes in ["libleaf-0123.rlib", "leaf-0123.d"] {
            let metadata = library(dir.path(), "deps", [1, 5, 9]);
            fs::remove_file(metadata.with_file_name(goes)).unwrap();
            date(&[dir.path().into()]);
            assert_eq!(fs::metadata(&metadata).unwrap().modified().unwrap(), at(1), "{goes}");
        }
    }

    #[test]
    fn where_somebody_is_building_they_stay_as_they_are_and_nobody_waits() {
        let dir = tempfile::tempdir().unwrap();
        let [(ours, _), (theirs, builds)] = ["debug", "there/release"].map(|it| {
            let metadata = library(&dir.path().join(it), "deps", [1, 5, 9]);
            (metadata, File::create(dir.path().join(it).join(".cargo-build-lock")).unwrap())
        });
        let dates = || {
            date_metadata(dir.path());
            [&ours, &theirs].map(|it| fs::metadata(it).unwrap().modified().unwrap())
        };
        builds.lock().unwrap();
        assert_eq!(dates(), [at(5), at(1)]);
        builds.unlock().unwrap();
        assert_eq!(dates(), [at(5), at(5)]);
    }

    #[test]
    fn nobody_else_who_has_the_same_file_sees_another_date() {
        let dir = tempfile::tempdir().unwrap();
        let (metadata, remembered) = (library(dir.path(), "deps", [1, 5, 9]), dir.path().join("metadata.rmeta"));
        fs::hard_link(&metadata, &remembered).unwrap();
        date(&[dir.path().into()]);
        let [ours, theirs] = [&metadata, &remembered].map(|it| fs::metadata(it).unwrap());
        assert_eq!((ours.modified().unwrap(), theirs.modified().unwrap()), (at(5), at(1)));
        assert!(ours.ino() != theirs.ino() && fs::read(metadata).unwrap() == fs::read(remembered).unwrap());
    }
}
