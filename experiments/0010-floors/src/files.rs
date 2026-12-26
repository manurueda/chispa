//! Clones against copies, and a small file that has to be whole when somebody else sees it.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::case::{Cases, Run, timed};
use crate::sys;

const FILES: usize = 1000;
const WHOLE: usize = 16_000_000;

type Put = fn(&Path, &Path) -> Result<(), String>;

/// Adds everything about files. What compares clones happens in a folder of its own, because on Linux few file
/// systems can clone.
pub fn add(cases: &mut Cases, work: &Path, clones: &Path) -> Result<(), String> {
    publishing(cases, work)?;
    let (one, many) = sources(clones).map_err(|error| format!("{clones:?}: {error}"))?;
    let can_clone = clone(&one.join("0"), &clones.join("can-clone"));
    let case = |from: &PathBuf, put: Put| -> Run {
        let (from, to) = (from.clone(), clones.join("to"));
        Box::new(move |_| {
            // What was written before must not be paid by whoever comes now.
            sys::sync();
            let took = timed(|| put_all(&from, &to, put));
            fs::remove_dir_all(&to).map_err(|error| error.to_string())?;
            Ok(vec![took?])
        })
    };
    let cloned = |from| can_clone.clone().map(|()| case(from, clone));
    cases.group(vec![
        (&["005.8 Clone one file of 16 MB"], cloned(&one)),
        (&["005.8 Copy one file of 16 MB"], Ok(case(&one, copy))),
    ]);
    cases.group(vec![
        (&["005.8 Clone 1,000 files of 16 KB, one by one"], cloned(&many)),
        (&["005.8 Copy 1,000 files of 16 KB, one by one"], Ok(case(&many, copy))),
    ]);
    Ok(())
}

/// A folder with 16 MB in one file, and one with the same bytes in many.
fn sources(folder: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    let bytes: Vec<u8> = (0..WHOLE).map(|at| (at / 7 % 251) as u8).collect();
    let make = |name: &str, files: usize| {
        let folder = folder.join(name);
        fs::create_dir(&folder)?;
        for (number, part) in bytes.chunks(WHOLE / files).enumerate() {
            fs::write(folder.join(number.to_string()), part)?;
        }
        Ok::<_, std::io::Error>(folder)
    };
    Ok((make("one", 1)?, make("many", FILES)?))
}

/// Puts every file of a folder in a new one.
fn put_all(from: &Path, to: &Path, put: Put) -> Result<(), String> {
    fs::create_dir(to).map_err(|error| error.to_string())?;
    for entry in fs::read_dir(from).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        put(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

fn clone(from: &Path, to: &Path) -> Result<(), String> {
    sys::clone(from, to).map_err(|error| format!("cannot clone here: {error}"))
}

/// Reads and writes. The copy of the standard library would clone on a Mac, and may do so on Linux.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let copy = || {
        let (mut from, mut to) = (File::open(from)?, File::create_new(to)?);
        let mut buffer = vec![0; (from.metadata()?.len() as usize).clamp(1, 1 << 20)];
        loop {
            match from.read(&mut buffer)? {
                0 => return Ok(()),
                read => to.write_all(&buffer[..read])?,
            }
        }
    };
    copy().map_err(|error: std::io::Error| error.to_string())
}

type Sync = fn(&File) -> std::io::Result<()>;

#[cfg(target_os = "macos")]
const SYNCS: [(&[&str], Sync); 4] = [
    (&["005.9 Publish 4 KB with no sync"], |_| Ok(())),
    (&["005.9 Publish 4 KB with `fsync`"], sys::fsync),
    (&["005.9 Publish 4 KB with a write barrier"], sys::barrier),
    // This is what the standard library does on a Mac.
    (&["005.9 Publish 4 KB with a full flush"], File::sync_all),
];
/// Here `fsync` is the full flush, and nothing offers a barrier alone.
#[cfg(not(target_os = "macos"))]
const SYNCS: [(&[&str], Sync); 3] = [
    (&["005.9 Publish 4 KB with no sync"], |_| Ok(())),
    (&["005.9 Publish 4 KB with `fdatasync`"], File::sync_data),
    (&["005.9 Publish 4 KB with `fsync`, the full flush here"], File::sync_all),
];

fn publishing(cases: &mut Cases, work: &Path) -> Result<(), String> {
    let folder = work.join("published");
    fs::create_dir(&folder).map_err(|error| error.to_string())?;
    let case = |sync: Sync| -> Result<Run, String> {
        let folder = folder.clone();
        Ok(Box::new(move |_| {
            sys::sync();
            Ok(vec![timed(|| publish(&folder, sync).map_err(|error| error.to_string()))?])
        }))
    };
    cases.group(SYNCS.iter().map(|&(floors, sync)| (floors, case(sync))).collect());
    Ok(())
}

/// Writes a file aside and gives it its name when it is whole. The folder is not flushed.
fn publish(folder: &Path, sync: Sync) -> std::io::Result<()> {
    let aside = folder.join("aside");
    let mut file = File::create(&aside)?;
    file.write_all(&[7; 4096])?;
    sync(&file)?;
    drop(file);
    fs::rename(aside, folder.join("whole"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_has_the_same_files_with_the_same_bytes() {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("from"), folder.path().join("to"));
        fs::create_dir(&from).unwrap();
        fs::write(from.join("empty"), "").unwrap();
        fs::write(from.join("long"), vec![3; 3_000_000]).unwrap();
        put_all(&from, &to, copy).unwrap();
        assert_eq!(fs::read(to.join("long")).unwrap(), vec![3; 3_000_000]);
        assert_eq!(fs::read(to.join("empty")).unwrap(), b"");
        assert_eq!(fs::read_dir(to).unwrap().count(), 2);
    }

    #[test]
    fn every_way_to_publish_leaves_the_whole_file_and_nothing_else() {
        for (floors, sync) in SYNCS {
            let folder = tempfile::tempdir().unwrap();
            publish(folder.path(), sync).unwrap();
            assert_eq!(fs::read(folder.path().join("whole")).unwrap(), [7; 4096], "{floors:?}");
            assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1, "{floors:?}");
        }
    }

    #[test]
    fn the_same_bytes_are_in_one_file_and_in_a_thousand() {
        let folder = tempfile::tempdir().unwrap();
        let (one, many) = sources(folder.path()).unwrap();
        let size = |it: PathBuf| fs::read_dir(it).unwrap().map(|it| it.unwrap().metadata().unwrap().len()).sum::<u64>();
        assert_eq!((size(one), size(many)), (WHOLE as u64, WHOLE as u64));
        assert_eq!(fs::read_dir(folder.path().join("many")).unwrap().count(), FILES);
    }
}
