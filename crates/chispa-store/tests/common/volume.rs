//! Disks that are not like the one of this Mac. The tests of other crates use this file too.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

/// A disk image of its own, until dropped.
pub struct Volume {
    pub mount: PathBuf,
    _folder: TempDir,
}

impl Volume {
    pub fn new(format: &str, megabytes: u32) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (image, mount) = (folder.path().join("image.dmg"), folder.path().join("volume"));
        fs::create_dir(&mount).unwrap();
        let size = format!("{megabytes}m");
        hdiutil(&["create", "-quiet", "-size", &size, "-fs", format, "-volname", "chispa-test"], &image);
        let at = mount.to_str().unwrap();
        hdiutil(&["attach", "-quiet", "-nobrowse", "-owners", "on", "-mountpoint", at], &image);
        Self { mount, _folder: folder }
    }
}

impl Drop for Volume {
    fn drop(&mut self) {
        hdiutil(&["detach", "-quiet", "-force"], &self.mount);
    }
}

fn hdiutil(args: &[&str], path: &Path) {
    let done = Command::new("/usr/bin/hdiutil").args(args).arg(path).status().unwrap();
    assert!(done.success(), "hdiutil {args:?}: {done}");
}
