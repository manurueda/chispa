//! Volumes where files cannot be cloned, and where there is no room. They need a disk image each, so
//! they only run when asked: `cargo test -p chispa-store --test volumes -- --ignored`.
#![cfg(target_os = "macos")]

#[path = "common/volume.rs"]
mod volume;

use std::fs::{self, File, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chispa_store::{Digest, Store};
use volume::Volume;

#[test]
#[ignore = "it mounts disk images"]
fn files_come_from_other_volumes_and_go_to_them() {
    let home = tempfile::tempdir().unwrap();
    // The first cannot clone at all. The second can, but not to or from anywhere else.
    for format in ["HFS+", "APFS"] {
        let volume = Volume::new(format, 20);
        let (here, there) = (home.path(), volume.mount.as_path());
        for (store, source, out) in [(here, there, there), (there, here, here), (there, there, there)] {
            let place = format!("{format}: {store:?}, {source:?}, {out:?}");
            let root = store.join("store");
            let (source, out) = (source.join("program"), out.join("out"));
            fs::write(&source, bytes(7, 1_000_000)).unwrap();
            fs::set_permissions(&source, Permissions::from_mode(0o755)).unwrap();
            let store = Store::open(&root).unwrap();
            let blob = store.put(&source).unwrap();
            assert_eq!(blob, Digest::of_file(&source).unwrap(), "{place}");
            assert!(store.restore(&blob, &out).unwrap(), "{place}");
            assert!(fs::read(&out).unwrap() == fs::read(&source).unwrap(), "{place}");
            let restored = fs::metadata(&out).unwrap();
            assert_eq!(restored.permissions().mode() & 0o777, 0o755, "{place}");
            assert!(restored.modified().unwrap().elapsed().unwrap() < Duration::from_secs(60), "{place}");
            assert_eq!(left_half_way(here) + left_half_way(there), 0, "{place}");
            [source, out].iter().for_each(|file| fs::remove_file(file).unwrap());
            fs::remove_dir_all(root).unwrap();
        }
    }
}

#[test]
#[ignore = "it mounts a disk image and fills it"]
fn a_full_volume_loses_nothing_and_can_be_trimmed() {
    let home = tempfile::tempdir().unwrap();
    let volume = Volume::new("APFS", 40);
    let root = volume.mount.join("store");
    let store = Store::open(&root).unwrap();
    let source = home.path().join("source");

    let mut stored = Vec::new();
    let refused = loop {
        let number = stored.len() as u64;
        fs::write(&source, bytes(number, 1_000_000)).unwrap();
        let key = Digest::of(&number.to_le_bytes());
        match store.put(&source).and_then(|blob| store.record(&key, &number, &[blob]).map(|()| blob)) {
            Ok(blob) => stored.push((key, blob)),
            Err(error) => {
                assert_eq!(error.kind(), ErrorKind::StorageFull, "{error}");
                break Digest::of_file(&source).unwrap();
            }
        }
    };
    println!("{} files of 1 MB fit", stored.len());
    assert!(stored.len() > 5);
    assert_eq!(left_half_way(&volume.mount), 0);
    let out = home.path().join("out");
    let answers = |(number, (key, blob)): (usize, &(Digest, Digest))| {
        store.records::<u64>(key) == [number as u64] && store.restore(blob, &out).unwrap()
    };
    assert!(stored.iter().enumerate().all(answers), "what was there before is still there");
    // The last file may have fitted when its record did not. Half a file is what cannot be.
    if store.restore(&refused, &out).unwrap() {
        assert_eq!(Digest::of_file(&out).unwrap(), refused);
    }

    let yesterday = SystemTime::now() - Duration::from_secs(24 * 3600);
    for file in ["blobs", "records"].iter().flat_map(|shelf| files(&root.join(shelf))) {
        File::open(file).unwrap().set_modified(yesterday).unwrap();
    }
    let trimmed = store.trim(5_000_000).unwrap();
    println!("{trimmed:?}");
    assert!(trimmed.left <= 5_000_000);
    store.put(&source).unwrap();
}

/// Bytes that nothing can compress, different for each number.
fn bytes(number: u64, size: usize) -> Vec<u8> {
    let blocks = (0_u64..).flat_map(|block| {
        let digest = Digest::of(&[number.to_le_bytes(), block.to_le_bytes()].concat()).to_string();
        digest.into_bytes()
    });
    blocks.take(size).collect()
}

fn left_half_way(folder: &Path) -> usize {
    files(folder).iter().filter(|file| file.to_string_lossy().contains("/.chispa-")).count()
}

/// Every file in a folder, except in those that the system keeps for itself.
fn files(folder: &Path) -> Vec<PathBuf> {
    let paths = fs::read_dir(folder).into_iter().flatten().map(|entry| entry.unwrap().path());
    paths.flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
}
