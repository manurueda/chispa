//! What several tests need: a small repository, and commands that cost nothing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

/// A repository with one commit.
pub(crate) struct Tiny {
    pub(crate) directory: TempDir,
    pub(crate) commit: String,
}

impl Tiny {
    pub(crate) fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = directory.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("src/one.txt", "one\nlimit = 7\nend\n");
        write("src/two.txt", "two\n");
        write("old.txt", "old\n");
        let git = |arguments: &[&str]| {
            let who = ["-c", "user.name=Nobody", "-c", "user.email=nobody@example.com"];
            let output = Command::new("git").current_dir(&directory).args(who).args(arguments).output().unwrap();
            assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "--quiet"]);
        git(&["add", "."]);
        git(&["commit", "--quiet", "--no-gpg-sign", "-m", "first"]);
        let commit = git(&["rev-parse", "HEAD"]);
        Self { directory, commit }
    }

    pub(crate) fn path(&self) -> &Path {
        self.directory.path()
    }

    /// A patch next to nothing else, so that the repository stays as it was.
    pub(crate) fn patch(&self, text: &str) -> (TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("edit.patch");
        fs::write(&path, text).unwrap();
        (directory, path)
    }
}

/// Changes a number in one file, creates another and deletes a third.
pub(crate) const PATCH: &str = "\
diff --git a/new/three.txt b/new/three.txt
new file mode 100644
--- /dev/null
+++ b/new/three.txt
@@ -0,0 +1 @@
+three
diff --git a/old.txt b/old.txt
deleted file mode 100644
--- a/old.txt
+++ /dev/null
@@ -1 +0,0 @@
-old
diff --git a/src/one.txt b/src/one.txt
--- a/src/one.txt
+++ b/src/one.txt
@@ -1,3 +1,3 @@
 one
-limit = 7
+limit = 4242
 end
";

/// A command, as a scenario has it.
pub(crate) fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}
