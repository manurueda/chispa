//! When there is no room left where the cache is. It needs a disk image, so it only runs when asked:
//! `cargo test -p chispa-cache --test cargo full -- --ignored`.

#[path = "../../../chispa-store/tests/common/volume.rs"]
mod volume;

use std::fs::{self, File};
use std::io::Write;
use std::time::{Duration, SystemTime};

use volume::Volume;

use crate::desk::{Desk, Worktree, files, wait_for};

/// Nobody can keep anything then, so what was kept does not say that it is time.
#[test]
#[ignore = "it mounts a disk image and fills it"]
fn on_a_full_disk_somebody_makes_room() {
    let (desk, disk) = (Desk::new(), Volume::new("APFS", 60));
    let cache = disk.mount.join("cache");
    let build = |worktree: &Worktree, args: &str| {
        let mut cargo = worktree.cargo(args);
        cargo.env("CHISPA_CACHE_DIR", &cache);
        assert!(worktree.run(cargo).success, "what happens to the cache is not the business of Cargo");
    };
    build(&desk.worktree("one"), "build -p tool");
    let old = files(cache.join("store/blobs"));
    let an_hour_ago = SystemTime::now() - Duration::from_secs(3600);
    let results = ["blobs", "records"].iter().flat_map(|it| files(cache.join("store").join(it)));
    // The disk is so small that somebody has looked at it already.
    let looked = cache.join("looked");
    wait_for(|| looked.exists());
    for file in results.chain([looked]) {
        File::open(file).unwrap().set_modified(an_hour_ago).unwrap();
    }
    let mut filler = File::create(disk.mount.join("filler")).unwrap();
    while filler.write_all(&[1; 4096]).is_ok() {}
    let two = desk.worktree("two");
    two.write("leaf/src/parser.rs", "pub fn largest(_: &[u64]) -> Option<u64> {\n    None\n}\n");
    build(&two, "build -p leaf");
    wait_for(|| old.iter().any(|it| !fs::exists(it).unwrap()));
}
