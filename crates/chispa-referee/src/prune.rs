//! What is left of a target directory when somebody removes a part of it.

use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::facts::LONG_TYPE;
use crate::lab;
use crate::step::Part;

/// How the name starts of the file that says that a build script has run.
const HAS_RUN: &str = "run-build-script-";

/// Removes a part of what there is in the folder of a profile. If it is not there, no build has needed it.
///
/// The files that a message names stay. When only the outputs of a crate are gone, rustc says again the warnings that
/// it remembers in `incremental`, and does not write again the file where a type that is too long is whole. So stock
/// Cargo would name a file that is not there, and nobody can be compared with that.
pub fn prune(profile: &Path, part: Part) -> io::Result<()> {
    for folder in folders(profile, part)? {
        let named = named_by_messages(&folder)?;
        lab::remove(&folder)?;
        for (file, text) in named {
            file.parent().map_or(Ok(()), fs::create_dir_all)?;
            fs::write(file, text)?;
        }
    }
    Ok(())
}

/// Where Cargo has it. Since 1.100 each crate has a folder in `build`, with what Cargo knows about it and what comes
/// out of it, and before that they were in two folders for all.
fn folders(profile: &Path, part: Part) -> io::Result<Vec<PathBuf>> {
    let in_each = |name: &str| crates(profile).map(|all| all.into_iter().map(|it| it.join(name)).collect::<Vec<_>>());
    Ok(match part {
        Part::Incremental => vec![profile.join("incremental")],
        Part::Scripts => vec![profile.join("build")],
        Part::Fingerprints => [vec![profile.join(".fingerprint")], in_each("fingerprint")?].concat(),
        Part::Products => {
            // Cargo does not look whether what a build script has written is still there.
            let mut all = in_each("out")?;
            all.retain(|out| !is_of_a_script_that_ran(out));
            all.push(profile.join("deps"));
            all
        }
    })
}

/// The folder of each crate, in the Cargos that have one: `build/<package>/<hash>`.
fn crates(profile: &Path) -> io::Result<Vec<PathBuf>> {
    let mut all = Vec::new();
    for package in inside(&profile.join("build"))? {
        all.extend(inside(&package)?.into_iter().filter(|it| it.join("fingerprint").is_dir()));
    }
    Ok(all)
}

fn is_of_a_script_that_ran(out: &Path) -> bool {
    let known = inside(&out.with_file_name("fingerprint")).unwrap_or_default();
    known.iter().filter_map(|it| it.file_name()?.to_str()).any(|name| name.starts_with(HAS_RUN))
}

/// The files with a long type, and what is in them.
fn named_by_messages(folder: &Path) -> io::Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut all = Vec::new();
    for path in inside(folder)? {
        if path.is_dir() {
            all.extend(named_by_messages(&path)?);
        } else if path.to_string_lossy().contains(LONG_TYPE) {
            let text = fs::read(&path)?;
            all.push((path, text));
        }
    }
    Ok(all)
}

/// What there is in a folder, which may not be one, or not be there.
fn inside(folder: &Path) -> io::Result<Vec<PathBuf>> {
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    fs::read_dir(folder)?.map(|it| Ok(it?.path())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLDER: [&str; 5] = [
        ".fingerprint/leaf-01/lib-leaf",
        "build/leaf-02/out/made.rs",
        "deps/libleaf-01.rlib",
        "deps/leaf-01.long-type-7.txt",
        "incremental/leaf-01/dep-graph.bin",
    ];
    const NEWER: [&str; 6] = [
        "build/leaf/01/fingerprint/lib-leaf",
        "build/leaf/01/out/libleaf-01.rlib",
        "build/leaf/01/out/leaf-01.long-type-7.txt",
        "build/leaf/02/fingerprint/run-build-script-build-script-build",
        "build/leaf/02/out/made.rs",
        "incremental/leaf-01/dep-graph.bin",
    ];

    /// Which of the files are gone.
    fn gone<'a>(files: &[&'a str], part: Part) -> Vec<&'a str> {
        let profile = tempfile::tempdir().unwrap();
        for file in files {
            let file = profile.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        prune(profile.path(), part).unwrap();
        files.iter().copied().filter(|file| !profile.path().join(file).exists()).collect()
    }

    #[test]
    fn each_part_goes_wherever_cargo_has_it_and_what_a_message_names_stays() {
        assert_eq!(gone(&OLDER, Part::Incremental), [OLDER[4]]);
        assert_eq!(gone(&OLDER, Part::Fingerprints), [OLDER[0]]);
        assert_eq!(gone(&OLDER, Part::Products), [OLDER[2]]);
        assert_eq!(gone(&OLDER, Part::Scripts), [OLDER[1]]);
        assert_eq!(gone(&NEWER, Part::Incremental), [NEWER[5]]);
        assert_eq!(gone(&NEWER, Part::Fingerprints), [NEWER[0], NEWER[3]]);
        assert_eq!(gone(&NEWER, Part::Products), [NEWER[1]]);
        assert_eq!(gone(&NEWER, Part::Scripts), [NEWER[0], NEWER[1], NEWER[3], NEWER[4]]);
        assert!(Part::ALL.into_iter().all(|part| gone(&[], part).is_empty()));
    }
}
