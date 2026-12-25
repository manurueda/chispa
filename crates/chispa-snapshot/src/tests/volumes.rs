//! Copies on other disks than the one of the worktree, where files cannot be cloned. They need a disk image each, so
//! they only run when asked: `cargo test -p chispa-snapshot volumes -- --ignored`.

#[path = "../../../chispa-store/tests/common/volume.rs"]
mod volume;

use std::time::SystemTime;

use rustix::fs::CWD;

use super::*;
use crate::stat::Stat;
use crate::{Shadow, Updated};
use volume::Volume;

/// What Cargo looks at to know whether a source has changed.
fn time(file: &Path) -> SystemTime {
    fs::metadata(file).unwrap().modified().unwrap()
}

/// Uses a copy as whoever confirms does.
fn check(work: &Path, copies: &Path) {
    let place = format!("{} in {}", work.display(), copies.display());
    let repo = Repo::outside_git_in(TempDir::new_in(work).unwrap());
    repo.git(["init", "-q", "-b", "main"]);
    let files = ["src/lib.rs", "src/caf\u{e9}.rs", "src/link.rs", "run.sh", "ignored.log"];
    files.iter().for_each(|it| repo.write(it, "one\n"));
    repo.write("Cargo.toml", "[workspace]\n");
    repo.write(".gitignore", "*.log\n/target\n");
    repo.remove("src/link.rs");
    repo.link("src/link.rs", "lib.rs");
    repo.mode("run.sh", 0o755);
    repo.commit();
    let mut copy = Shadow::open(copies, &repo.worktree()).unwrap();
    let root = copy.root().to_path_buf();
    let all_say =
        |text: &str| assert!(files.iter().all(|it| fs::read_to_string(root.join(it)).unwrap() == text), "{place}");
    assert_eq!(copy.update(&repo.snapshot()).unwrap().written.len(), files.len() + 2, "{place}");
    all_say("one\n");
    assert_eq!(fs::metadata(root.join("run.sh")).unwrap().permissions().mode() & 0o777, 0o755, "{place}");
    assert_eq!(copy.update(&repo.snapshot()).unwrap(), Updated::default(), "{place}");

    let built = root.join("target/built");
    fs::create_dir(root.join("target")).unwrap();
    for round in 0..3 {
        // This is when the build starts, and it ends before the next edit.
        fs::write(&built, "").unwrap();
        let text = format!("{round} \n");
        repo.write("src/lib.rs", &text);
        assert_eq!(copy.update(&repo.snapshot()).unwrap().written, paths(&["src/lib.rs"]), "{place}");
        assert_eq!(fs::read_to_string(root.join("src/lib.rs")).unwrap(), text, "{place}");
        assert!(time(&root.join("src/lib.rs")) > time(&built), "{place}: Cargo would build nothing");
    }
    fs::write(root.join("src/lib.rs"), "x \n").unwrap();
    assert_eq!(copy.update(&repo.snapshot()).unwrap().written, paths(&["src/lib.rs"]), "{place}");
}

/// The first rounds its times to hundredths of a second, and the second to whole ones.
#[test]
#[ignore = "it mounts disk images"]
fn on_a_disk_that_rounds_its_times_every_change_shows_after_waiting() {
    for (format, rounds) in [("ExFAT", 20), ("HFS+", 3)] {
        let volume = Volume::new(format, 40);
        let file = volume.mount.join("file");
        let changed = || {
            fs::write(&file, "text").unwrap();
            Stat::at(CWD, file.as_os_str().as_encoded_bytes()).unwrap().unwrap()
        };
        for round in 0..rounds {
            let before = changed();
            before.settle();
            assert_ne!(changed().changed, before.changed, "{format}, round {round}");
        }
    }
}

#[test]
#[ignore = "it mounts disk images"]
fn a_copy_on_another_disk_is_as_good() {
    let home = tempfile::tempdir().unwrap();
    // The first cannot clone at all, and keeps whole seconds. The second can, but not to or from anywhere else.
    for format in ["HFS+", "APFS"] {
        let volume = Volume::new(format, 40);
        let (here, there) = (home.path(), volume.mount.as_path());
        for (work, copies) in [(here, there), (there, here), (there, there)] {
            check(work, &copies.join("copies"));
        }
    }
}
