//! What tells whether a file may have changed, without reading it.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Size, inode and time of the last change of the content, in nanoseconds since 1970. Another name for the same file
/// changes none of them: rustc and Cargo give a second one to many.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stamp([i64; 3]);

impl Stamp {
    /// The stamp of what a path leads to.
    pub fn of(path: &Path) -> io::Result<Self> {
        let file = fs::metadata(path)?;
        let modified = file.mtime().saturating_mul(1_000_000_000).saturating_add(file.mtime_nsec());
        Ok(Self([file.size() as i64, file.ino() as i64, modified]))
    }

    #[cfg(all(test, target_os = "macos"))]
    pub fn inode(self) -> i64 {
        self.0[1]
    }
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;
    use std::time::Duration;

    use super::*;

    #[test]
    fn it_changes_with_the_content_and_not_with_the_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("one.o");
        fs::write(&path, "one").unwrap();
        let before = Stamp::of(&path).unwrap();
        fs::hard_link(&path, dir.path().join("two.o")).unwrap();
        assert_eq!(Stamp::of(&path).unwrap(), before);
        sleep(Duration::from_millis(20));
        fs::write(&path, "two").unwrap();
        assert_ne!(Stamp::of(&path).unwrap(), before);
        assert!(Stamp::of(&dir.path().join("none")).is_err());
    }
}
