//! Copies of a worktree where nobody types.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use super::random::{Dice, rounds};
use super::staging::with_submodule;
use super::*;
use crate::stat::Stat;
use crate::{Shadow, Updated};

/// A repository and its copy.
struct Twins {
    repo: Repo,
    copy: Shadow,
}

fn twins() -> Twins {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\n");
    repo.write("src/lib.rs", "one\n");
    repo.write("src/deep/er/other.rs", "other\n");
    repo.write("run.sh", "#!/bin/sh\n");
    repo.mode("run.sh", 0o755);
    repo.write("secret", "only mine\n");
    repo.mode("secret", 0o600);
    repo.link("src/link", "deep/er/other.rs");
    repo.write(".gitignore", "*.log\n/ignored\n");
    repo.commit();
    let copy = open(&repo);
    Twins { repo, copy }
}

fn open(repo: &Repo) -> Shadow {
    Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap()
}

impl Twins {
    fn update(&mut self) -> Updated {
        let updated = self.copy.update(&self.repo.snapshot()).unwrap();
        assert_eq!(tree(self.copy.root()), tree(&self.repo.dir));
        updated
    }

    fn time(&self, path: &str) -> SystemTime {
        fs::symlink_metadata(self.copy.root().join(path)).unwrap().modified().unwrap()
    }

    /// The times of the files of the copy, to see later which ones were touched.
    fn times(&self) -> BTreeMap<PathBuf, SystemTime> {
        let files = tree(self.copy.root()).into_keys();
        files.map(|it| (it.clone(), self.time(it.to_str().unwrap()))).collect()
    }

    fn write_in_copy(&self, path: &str, content: &str) {
        let path = self.copy.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

/// The files below a directory with their permissions and what they say, and the empty directories.
type Tree = BTreeMap<PathBuf, (u32, Vec<u8>)>;

fn tree(dir: &Path) -> Tree {
    let mut tree = BTreeMap::new();
    let mut directories = vec![dir.to_path_buf()];
    while let Some(at) = directories.pop() {
        let children: Vec<_> = fs::read_dir(&at).unwrap().map(|it| it.unwrap().path()).collect();
        if children.is_empty() {
            tree.insert(at.strip_prefix(dir).unwrap().into(), (0, b"nothing".to_vec()));
        }
        for path in children {
            let about = fs::symlink_metadata(&path).unwrap();
            let name = path.strip_prefix(dir).unwrap().to_path_buf();
            if name == Path::new(".git") {
                continue;
            }
            if about.is_symlink() {
                tree.insert(name, (1, fs::read_link(&path).unwrap().into_os_string().into_encoded_bytes()));
            } else if about.is_file() {
                tree.insert(name, (about.mode() & 0o777, fs::read(&path).unwrap()));
            } else {
                directories.push(path);
            }
        }
    }
    tree
}

fn updated(written: &[&str], removed: &[&str]) -> Updated {
    Updated { written: paths(written), removed: paths(removed), missing: Vec::new() }
}

#[test]
fn a_new_copy_has_everything_and_nobody_else_can_enter() {
    let mut twins = twins();
    assert!(!twins.copy.root().starts_with(&twins.repo.dir));
    let all = [".gitignore", "Cargo.toml", "run.sh", "secret", "src/deep/er/other.rs", "src/lib.rs", "src/link"];
    assert_eq!(twins.update(), updated(&all, &[]));
    for path in all {
        let (one, other) = (twins.repo.dir.join(path), twins.copy.root().join(path));
        let inode = |path: &Path| fs::symlink_metadata(path).unwrap().ino();
        assert_ne!(inode(&one), inode(&other), "{path} would be the same file");
    }
    let outside = twins.copy.root().parent().unwrap();
    for dir in [outside, outside.parent().unwrap()] {
        assert_eq!(fs::metadata(dir).unwrap().mode() & 0o777, 0o700);
    }
    // Some tools take the directory above it for the workspace, so nothing else may be there.
    assert_eq!(twins.copy.target("stock"), outside.join("made/stock/target"));

    // The next one finds it as it was, and has nothing to do.
    let times = twins.times();
    assert_eq!(twins.update(), Updated::default());
    twins.copy = {
        let repo = &twins.repo;
        drop(twins.copy);
        open(repo)
    };
    assert_eq!(twins.update(), Updated::default());
    assert_eq!(twins.times(), times);
}

#[test]
fn for_git_the_copy_is_one_more_worktree() {
    let mut twins = twins();
    let agree = |twins: &Twins| {
        let questions = [&["log", "--format=%H %D"][..], &["status", "--porcelain"], &["diff-index", "HEAD"]];
        let [there, here] = [twins.copy.root(), &twins.repo.dir].map(|dir| questions.map(|it| twins.repo.run(dir, it)));
        assert!(there.iter().all(Result::is_ok), "{there:?}");
        assert_eq!(there, here);
    };
    twins.repo.write("src/lib.rs", "edited\n");
    twins.repo.write("src/new.rs", "new\n");
    twins.update();
    agree(&twins);
    twins.repo.commit();
    twins.update();
    agree(&twins);

    // What somebody does there does not get here.
    twins.write_in_copy("src/lib.rs", "a test did this\n");
    twins.repo.run(twins.copy.root(), &["add", "-A"]).unwrap();
    assert_eq!(twins.repo.git(["status", "--porcelain"]), "");
    assert_eq!(twins.repo.git(["worktree", "list"]).lines().count(), 1);
}

#[test]
fn only_what_differs_is_touched_and_it_gets_a_new_time() {
    let mut twins = twins();
    twins.update();
    let before = twins.times();
    thread::sleep(Duration::from_millis(20));
    // Everything that people do, with times from long ago.
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    twins.repo.write("src/lib.rs", "two\n");
    twins.repo.write("src/new/one.rs", "new\n");
    for path in ["src/lib.rs", "src/new/one.rs", "Cargo.toml"] {
        let file = fs::File::options().write(true).open(twins.repo.dir.join(path)).unwrap();
        file.set_modified(long_ago).unwrap();
    }
    twins.repo.remove("src/deep/er/other.rs");
    twins.repo.remove("src/link");
    twins.repo.link("src/link", "lib.rs");
    twins.repo.mode("run.sh", 0o644);
    twins.repo.mode("secret", 0o640);
    fs::remove_dir_all(twins.repo.dir.join("src/deep")).unwrap();
    let start = SystemTime::now();
    let written = ["src/lib.rs", "src/link", "src/new/one.rs"];
    assert_eq!(twins.update(), updated(&written, &["src/deep/er/other.rs"]));
    for (path, time) in twins.times() {
        let is_new = paths(&written).contains(&path);
        assert!(if is_new { time >= start } else { time == before[&path] }, "{path:?} has the wrong time");
    }
    assert!(!twins.copy.root().join("src/deep").exists());

    // Going back is one more change.
    let start = SystemTime::now();
    twins.repo.write("src/lib.rs", "one\n");
    assert_eq!(twins.update(), updated(&["src/lib.rs"], &[]));
    assert!(twins.time("src/lib.rs") >= start);
}

#[test]
fn what_programs_leave_in_the_copy_is_put_right() {
    let mut twins = twins();
    twins.update();
    let time = twins.time("src/lib.rs");
    twins.write_in_copy("src/lib.rs", "changed by a test\n");
    twins.write_in_copy("src/deep/er/other.rs", "other\n");
    twins.write_in_copy("run.sh", "");
    let same_again = twins.time("src/deep/er/other.rs");
    twins.write_in_copy("src/bin/extra.rs", "extra\n");
    twins.write_in_copy("left/over/file", "extra\n");
    fs::create_dir_all(twins.copy.root().join("left/empty/dir")).unwrap();
    fs::remove_file(twins.copy.root().join("secret")).unwrap();
    // What Git ignores may be the work of a build script, and Cargo thinks that it is still there.
    twins.write_in_copy("src/build.log", "made by a build\n");
    twins.write_in_copy("ignored/made.rs", "made by a build\n");
    let updated = twins.copy.update(&twins.repo.snapshot()).unwrap();
    assert_eq!(updated.written, paths(&["run.sh", "secret", "src/lib.rs"]));
    assert_eq!(updated.removed, paths(&["left/over/file", "src/bin/extra.rs"]));
    assert!(twins.time("src/lib.rs") > time);
    assert_eq!(twins.time("src/deep/er/other.rs"), same_again, "it says the same, so it did not change");
    let mut expected = tree(&twins.repo.dir);
    for path in ["src/build.log", "ignored/made.rs"] {
        expected.insert(path.into(), (0o644, b"made by a build\n".to_vec()));
    }
    assert_eq!(tree(twins.copy.root()), expected);
}

/// A test may leave a program behind.
#[test]
fn whoever_still_writes_in_the_copy_does_not_confuse_the_next_update() {
    let mut twins = twins();
    twins.repo.write("src/some.log", "one\n");
    twins.update();
    let snapshot = twins.repo.snapshot();
    for (name, counts) in [("src/lib.rs", true), ("src/some.log", false)] {
        let file = twins.copy.root().join(name);
        let mut refused = 0;
        for round in 0..rounds(100) {
            let is_over = AtomicBool::new(false);
            let updated = thread::scope(|scope| {
                scope.spawn(|| {
                    let times = if round % 5 == 0 { usize::MAX } else { round % 60 };
                    for _ in (0..times).take_while(|_| !is_over.load(Ordering::Relaxed)) {
                        // This has the same size as what has to be there.
                        fs::write(&file, "two\n").unwrap();
                    }
                });
                let updated = twins.copy.update(&snapshot);
                is_over.store(true, Ordering::Relaxed);
                updated
            });
            match updated {
                Err(Error::Io { path, .. }) if path == file => refused += 1,
                updated => _ = updated.unwrap(),
            }
            twins.copy.update(&snapshot).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), "one\n", "{name}, round {round}");
        }
        // If it knows that the copy is not as it has to be, it says so.
        assert_eq!(refused > 0, counts, "{name}: {refused}");
    }
}

#[test]
fn whoever_writes_the_same_in_the_copy_is_no_problem() {
    let mut twins = twins();
    twins.update();
    let snapshot = twins.repo.snapshot();
    let file = twins.copy.root().join("src/lib.rs");
    let inode = || fs::metadata(&file).unwrap().ino();
    for round in 0..rounds(100) {
        fs::write(&file, "two\n").unwrap();
        let (before, start) = (inode(), Instant::now());
        thread::scope(|scope| {
            scope.spawn(|| {
                // Until the update puts another one there.
                while inode() == before {
                    assert!(start.elapsed() < Duration::from_secs(10), "round {round}: nothing was updated");
                }
                fs::File::options().write(true).open(&file).unwrap().write_all(b"one\n").unwrap();
            });
            assert!(twins.copy.update(&snapshot).is_ok(), "round {round}");
        });
        twins.copy.update(&snapshot).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "one\n", "round {round}");
    }
}

#[test]
fn what_was_left_in_the_copy_goes_when_git_ignores_it_no_more() {
    let mut twins = twins();
    twins.repo.write(".gitignore", "/src/bin\n");
    twins.update();
    // Cargo takes this for a program of the crate.
    twins.write_in_copy("src/bin/extra.rs", "made by a build\n");
    assert_eq!(twins.copy.update(&twins.repo.snapshot()).unwrap(), Updated::default());
    assert!(twins.copy.root().join("src/bin/extra.rs").exists());
    twins.repo.write(".gitignore", "");
    assert_eq!(twins.update(), updated(&[".gitignore"], &["src/bin/extra.rs"]));
}

#[test]
fn files_directories_and_links_can_take_the_place_of_each_other() {
    let mut twins = twins();
    twins.update();
    let (repo, dir) = (&twins.repo, twins.repo.dir.clone());
    repo.remove("run.sh");
    repo.write("run.sh/now/a/directory", "1\n");
    fs::remove_dir_all(dir.join("src/deep")).unwrap();
    repo.write("src/deep", "now a file\n");
    repo.remove("src/link");
    repo.write("src/link/below", "2\n");
    repo.remove("src/lib.rs");
    repo.link("src/lib.rs", "deep");
    twins.update();
    // And in the copy, something that Git ignores is in the way.
    twins.write_in_copy("ignored/here/file", "left by a build\n");
    let repo = &twins.repo;
    repo.write(".gitignore", "*.log\n");
    repo.write("ignored", "now it is a file and it counts\n");
    twins.update();
    twins.repo.remove("ignored");
    twins.repo.write("ignored/here", "and again\n");
    twins.update();
}

#[test]
fn nothing_is_ever_written_through_a_link() {
    let mut twins = twins();
    twins.update();
    let root = twins.copy.root().to_path_buf();
    // Somebody replaced directories of the copy with links to the original.
    fs::remove_dir_all(root.join("src")).unwrap();
    symlink(twins.repo.dir.join("src"), root.join("src")).unwrap();
    fs::remove_file(root.join("run.sh")).unwrap();
    symlink(twins.repo.dir.join("run.sh"), root.join("run.sh")).unwrap();
    let elsewhere = twins.repo.beside("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, root.join("new")).unwrap();
    twins.repo.write("new/file", "new\n");
    let before = seen(&twins.repo.dir);
    twins.update();
    assert_eq!(seen(&twins.repo.dir), before, "the original was touched");
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    assert!(fs::symlink_metadata(root.join("src")).unwrap().is_dir());

    // A copy whose top is a link is not one of ours.
    let original = twins.repo.beside("original");
    fs::rename(&root, &original).unwrap();
    symlink(&original, &root).unwrap();
    let before = seen(&original);
    let _ = twins.copy.update(&twins.repo.snapshot());
    assert_eq!(seen(&original), before);
}

/// A test may start a repository of its own, and not where it wanted to.
#[test]
fn what_took_the_place_of_git_in_the_copy_goes_away() {
    let mut twins = twins();
    twins.repo.commit();
    twins.update();
    let (git, theirs) = (twins.copy.root().join(".git"), twins.repo.beside("theirs"));
    fs::write(&theirs, "not ours").unwrap();
    for replace in [|git: &Path, theirs: &Path| symlink(theirs, git), |git: &Path, _: &Path| fs::create_dir(git)] {
        fs::remove_file(&git).unwrap();
        replace(&git, &theirs).unwrap();
        twins.update();
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "not ours");
        assert_eq!(twins.repo.run(twins.copy.root(), &["status", "--porcelain"]).unwrap(), "");
    }
}

/// Inodes and times of everything below a directory.
fn seen(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let about = |path: PathBuf| {
        let about = fs::symlink_metadata(dir.join(&path)).unwrap();
        (path, about.ino(), about.modified().unwrap())
    };
    tree(dir).into_keys().map(about).collect()
}

/// What Git would write on disk for a commit made now.
fn checked_out(repo: &Repo) -> BTreeMap<PathBuf, (u32, Vec<u8>)> {
    let place = repo.beside("checked out");
    repo.git(["checkout-index", "--all", &format!("--prefix={}/", place.display())]);
    let tree = tree(&place);
    fs::remove_dir_all(place).unwrap();
    tree
}

#[test]
fn what_would_be_committed_can_be_copied_even_if_it_is_nowhere_on_disk() {
    let mut twins = twins();
    let repo = &twins.repo;
    repo.mode("secret", 0o644);
    repo.write(".gitattributes", "*.bat text eol=crlf\n*.big filter=upper\n");
    repo.git(["config", "filter.upper.clean", "tr a-z A-Z"]);
    repo.git(["config", "filter.upper.smudge", "tr A-Z a-z"]);
    for path in ["same.bat", "partly.bat", "partly.big"] {
        repo.write(path, "staged\r\n");
    }
    repo.write("src/lib.rs", "staged\n");
    repo.link("src/staged", "lib.rs");
    repo.mode("run.sh", 0o644);
    repo.git(["add", "-A"]);
    // And then somebody went on.
    repo.write("src/lib.rs", "edited after adding it\n");
    repo.write("src/forgotten.rs", "never added\n");
    repo.write("partly.bat", "edited\r\n");
    repo.write("partly.big", "edited\n");
    repo.remove("src/staged");
    repo.remove("src/deep/er/other.rs");
    repo.mode("run.sh", 0o755);
    let staged = repo.staged();
    twins.copy.update(&staged).unwrap();
    assert_eq!(tree(twins.copy.root()), checked_out(&twins.repo));
    let times = twins.times();
    assert_eq!(twins.copy.update(&staged).unwrap(), Updated::default());
    assert_eq!(twins.times(), times);

    // What is on disk is one more snapshot.
    let updated = twins.copy.update(&twins.repo.snapshot()).unwrap();
    let written = ["partly.bat", "partly.big", "src/forgotten.rs", "src/lib.rs"];
    assert_eq!(updated.written, paths(&written));
    assert_eq!(updated.removed, paths(&["src/deep/er/other.rs", "src/staged"]));
    assert_eq!(tree(twins.copy.root()), tree(&twins.repo.dir));
}

/// Nobody finds them by looking, because what Git ignores in the copy may be what a build made there.
#[test]
fn what_several_unfinished_updates_have_written_goes_away_too() {
    let mut twins = twins();
    twins.repo.write(".gitignore", "*.log\n");
    twins.repo.write("a/old", "");
    twins.repo.write("z/file", "one\n");
    twins.update();
    let locked = |dir: &str, mode| fs::set_permissions(dir, Permissions::from_mode(mode)).unwrap();
    let [first, last] = ["a", "z"].map(|it| twins.copy.root().join(it).display().to_string());
    // This one ends after it has written the new file.
    locked(&last, 0o555);
    twins.repo.write("new.log", "");
    twins.repo.write("z/file", "two\n");
    twins.copy.update(&twins.repo.snapshot()).unwrap_err();
    assert!(twins.copy.root().join("new.log").exists());
    // And this one before it removes that file.
    locked(&first, 0o555);
    twins.repo.remove("new.log");
    twins.repo.remove("a/old");
    twins.repo.write("newer.log", "");
    twins.copy.update(&twins.repo.snapshot()).unwrap_err();
    assert!(twins.copy.root().join("new.log").exists());
    locked(&first, 0o755);
    locked(&last, 0o755);
    twins.update();
}

/// On Linux, two changes in the same instant have the same time.
#[test]
fn what_an_update_has_just_written_is_known_to_the_next_one() {
    let mut twins = twins();
    twins.repo.write(".gitattributes", "*.bat text eol=crlf\n");
    for round in 0..20 {
        // Git writes this one, so to read it again would not say whether it is right.
        twins.repo.write("run.bat", &format!("{round}\r\n"));
        twins.repo.git(["add", "-A"]);
        twins.repo.write("run.bat", "edited\r\n");
        let staged = twins.repo.staged();
        assert!(twins.copy.update(&staged).unwrap().written.contains(&"run.bat".into()));
        assert_eq!(twins.copy.update(&staged).unwrap(), Updated::default(), "round {round}");
    }
}

/// All that is known of such a file is what the system says of it.
#[test]
fn an_ignored_file_that_changes_while_it_is_copied_is_copied_again() {
    let mut twins = twins();
    twins.repo.write(".gitignore", ".env\n");
    twins.repo.write(".env", "");
    let snapshot = twins.repo.snapshot();
    for round in 0..rounds(100) {
        // If it had this size before, the update reads it, and somebody writes all the time.
        let last = if round % 2 == 0 { 10 + round / 4 } else { 99 };
        if round % 2 == 0 {
            twins.repo.write(".env", "");
            twins.copy.update(&snapshot).unwrap();
        }
        thread::scope(|scope| {
            scope.spawn(|| (10..=last).for_each(|it| twins.repo.write(".env", &it.to_string())));
            twins.copy.update(&snapshot).unwrap();
        });
        twins.copy.update(&snapshot).unwrap();
        let copied = fs::read_to_string(twins.copy.root().join(".env")).unwrap();
        assert_eq!(copied, last.to_string(), "round {round}");
    }
}

#[test]
fn a_snapshot_that_is_gone_is_refused_and_the_copy_stays_as_it_was() {
    let mut twins = twins();
    twins.update();
    twins.repo.write("src/lib.rs", "nobody will see this again\n");
    twins.repo.write("run.sh", "changed too\n");
    let gone = twins.repo.snapshot();
    twins.repo.write("src/lib.rs", "newer\n");
    let before = (tree(twins.copy.root()), twins.times());
    match twins.copy.update(&gone) {
        Err(Error::Moved(moved)) => assert_eq!(moved, paths(&["src/lib.rs"])),
        other => panic!("expected that it moved, got {other:?}"),
    }
    assert_eq!((tree(twins.copy.root()), twins.times()), before);
    twins.update();
}

#[test]
fn an_older_snapshot_is_fine_if_git_still_has_it() {
    let mut twins = twins();
    let committed = (twins.repo.snapshot(), tree(&twins.repo.dir));
    twins.repo.write("src/lib.rs", "newer\n");
    twins.repo.remove("run.sh");
    twins.repo.git(["mv", "src/deep", "src/moved"]);
    let updated = twins.copy.update(&committed.0).unwrap();
    assert_eq!(updated.written.len(), 7);
    let mut expected = committed.1;
    // Git does not know more about permissions than whether a file can be executed.
    expected.insert("secret".into(), (0o600, b"only mine\n".to_vec()));
    assert_eq!(tree(twins.copy.root()), expected);
}

#[test]
fn what_git_ignores_is_there_too_and_never_the_original() {
    let mut twins = twins();
    let repo = &twins.repo;
    repo.write(".gitignore", "*.log\n/ignored\n.env*\n/target\n/dist\ngenerated.rs\n");
    repo.write(".env", "KEY=value\n");
    repo.mode(".env", 0o600);
    repo.write("src/generated.rs", "generated\n");
    repo.write("dist/assets/index.js", "js\n");
    fs::create_dir_all(repo.dir.join("dist/empty")).unwrap();
    fs::create_dir_all(repo.dir.join("tmp/also/empty")).unwrap();
    let name = twins.repo.snapshot().id();
    let mut expected = tree(&twins.repo.dir);
    // Neither caches nor other repositories.
    let repo = &twins.repo;
    repo.write("target/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n");
    repo.write("target/debug/huge", "huge\n");
    repo.write("ignored/target/.rustc_info.json", "{}");
    repo.git(["clone", "-q", ".", "ignored/clone"]);
    repo.write("ignored/file", "here\n");
    expected.insert("ignored/file".into(), (0o644, b"here\n".to_vec()));
    assert_eq!(repo.snapshot().id(), name);
    twins.copy.update(&twins.repo.snapshot()).unwrap();
    assert_eq!(tree(twins.copy.root()), expected);

    // What a test does to it stays in the copy, and the next one starts again from the original.
    let before = seen(&twins.repo.dir);
    twins.write_in_copy(".env", "KEY=changed\n");
    fs::remove_file(twins.copy.root().join("dist/assets/index.js")).unwrap();
    let times = twins.times();
    let updated = twins.copy.update(&twins.repo.snapshot()).unwrap();
    assert_eq!(updated, self::updated(&[".env", "dist/assets/index.js"], &[]));
    assert_eq!(tree(twins.copy.root()), expected);
    assert_eq!(seen(&twins.repo.dir), before);
    assert_eq!(twins.time("src/generated.rs"), times[Path::new("src/generated.rs")]);

    // A script makes it again, and it says the same.
    twins.repo.write("src/generated.rs", "generated\n");
    twins.repo.write(".env", "KEY=other\n");
    fs::remove_dir_all(twins.repo.dir.join("dist")).unwrap();
    twins.write_in_copy("dist/made/by.build", "a build\n");
    let updated = twins.copy.update(&twins.repo.snapshot()).unwrap();
    assert_eq!(updated, self::updated(&[".env"], &["dist/assets/index.js"]));
    assert_eq!(twins.time("src/generated.rs"), times[Path::new("src/generated.rs")]);
    assert!(twins.copy.root().join("dist/made/by.build").exists() && !twins.copy.root().join("dist/assets").exists());
}

#[test]
fn ignored_links_lead_to_the_copy_or_become_what_they_lead_to() {
    let mut twins = twins();
    let repo = &twins.repo;
    let whole = |path: &str| repo.dir.join(path).display().to_string();
    repo.write("../shared.env", "shared\n");
    repo.write("../modules/one/index.js", "one\n");
    fs::create_dir(repo.dir.join("ignored")).unwrap();
    repo.link("env.log", "../shared.env");
    repo.link("ignored/inside", "../src/lib.rs");
    repo.link("ignored/whole", &whole("src/lib.rs"));
    repo.link("ignored/away", "/bin/sh");
    repo.link("ignored/broken", "nowhere");
    repo.link("modules.log", &repo.beside("modules").display().to_string());
    twins.copy.update(&twins.repo.snapshot()).unwrap();
    let root = twins.copy.root();
    let target = |path: &str| fs::read_link(root.join(path)).unwrap();
    assert_eq!(target("ignored/inside"), Path::new("../src/lib.rs"));
    assert_eq!(target("ignored/whole"), root.join("src/lib.rs"));
    assert_eq!((target("ignored/away"), target("ignored/broken")), ("/bin/sh".into(), "nowhere".into()));
    for (path, content) in [("env.log", "shared\n"), ("modules.log/one/index.js", "one\n")] {
        assert_eq!(fs::read_to_string(root.join(path)).unwrap(), content);
        assert_eq!(fs::canonicalize(root.join(path)).unwrap(), root.join(path));
    }
    twins.repo.write("../shared.env", "changed\n");
    let updated = twins.copy.update(&twins.repo.snapshot()).unwrap();
    assert_eq!(updated, self::updated(&["env.log"], &[]));
}

#[test]
fn what_is_too_large_is_left_out_and_it_says_so() {
    let mut twins = twins();
    let repo = &twins.repo;
    repo.write(".gitignore", "/modules\n/data\n/small\n.env\n");
    repo.write(".env", "small\n");
    repo.write("small/file", "small\n");
    for at in 0..30 {
        repo.write(&format!("modules/{at}/index.js"), "x\n");
    }
    repo.write("data/huge.bin", &"x".repeat(5000));
    twins.copy.most = crate::ignored::Size { files: 20, bytes: 1000 };
    let updated = twins.copy.update(&twins.repo.snapshot()).unwrap();
    assert_eq!(updated.missing, paths(&["data", "modules"]));
    let there = |path: &str| twins.copy.root().join(path).exists();
    assert!(there(".env") && there("small/file") && !there("data") && !there("modules"));
    // What fitted before and does not fit any more goes away, so that nobody reads half of it.
    twins.repo.write("small/file", &"x".repeat(5000));
    let updated = twins.copy.update(&twins.repo.snapshot()).unwrap();
    assert_eq!(updated.missing, paths(&["data", "modules", "small"]));
    assert_eq!(updated.removed, paths(&["small/file"]));
}

#[test]
fn a_file_that_may_not_be_changed_does_not_get_stuck_in_the_copy() {
    let mut twins = twins();
    twins.repo.mode("src/lib.rs", 0o444);
    let lock = |how: &str| {
        let path = twins.repo.dir.join("run.sh");
        !cfg!(target_os = "macos") || Command::new("chflags").arg(how).arg(path).status().unwrap().success()
    };
    assert!(lock("uchg"));
    let updated = twins.copy.update(&twins.repo.snapshot());
    assert!(lock("nouchg"));
    updated.unwrap();
    assert_eq!(tree(twins.copy.root()), tree(&twins.repo.dir));
    twins.repo.mode("src/lib.rs", 0o644);
    twins.repo.write("src/lib.rs", "two\n");
    twins.repo.write("run.sh", "two\n");
    assert_eq!(twins.update(), updated_only(&["run.sh", "src/lib.rs"]));
}

fn updated_only(written: &[&str]) -> Updated {
    updated(written, &[])
}

#[test]
fn a_copy_with_a_broken_memory_starts_again() {
    let mut twins = twins();
    twins.write_in_copy("ignored/left", "over\n");
    twins.update_and_break(|memory| memory[40] ^= 1);
    assert_eq!(twins.update().written.len(), 7);
    twins.update_and_break(|memory| memory.truncate(100));
    assert_eq!(twins.update().written.len(), 7);
    twins.update_and_break(Vec::clear);
    assert_eq!(twins.update().written.len(), 7);
}

impl Twins {
    fn update_and_break(&mut self, harm: impl FnOnce(&mut Vec<u8>)) {
        self.copy.update(&self.repo.snapshot()).unwrap();
        let path = self.copy.root().parent().unwrap().join("memory");
        let mut memory = fs::read(&path).unwrap();
        harm(&mut memory);
        fs::write(&path, memory).unwrap();
    }
}

#[test]
fn only_one_can_use_a_copy_at_a_time() {
    let twins = twins();
    let again = || Shadow::open(&twins.repo.beside("copies"), &twins.repo.worktree());
    let said = again().unwrap_err().to_string();
    assert!(said.ends_with("another process is using it"), "{said}");
    drop(twins.copy);
    again().unwrap();
}

#[test]
fn the_copies_are_never_kept_inside_the_worktree() {
    let repo = Repo::new();
    let said = Shadow::open(&repo.dir.join("target/copies"), &repo.worktree()).unwrap_err().to_string();
    assert!(said.ends_with("it cannot be inside the worktree"), "{said}");
}

#[test]
fn copies_of_worktrees_that_are_gone_are_removed_and_nothing_else() {
    let repo = Repo::new();
    repo.write("src/lib.rs", "one\n");
    repo.commit();
    let home = repo.beside("copies");
    let mut copies = Vec::new();
    for name in ["kept", "gone", "busy"] {
        let linked = repo.beside(name);
        repo.git(["worktree", "add", "-q", linked.to_str().unwrap()]);
        let worktree = repo.worktree_at(&linked);
        let mut copy = Shadow::open(&home, &worktree).unwrap();
        copy.update(&worktree.snapshot().unwrap()).unwrap();
        fs::create_dir_all(copy.target("stock").join("debug")).unwrap();
        fs::create_dir_all(copy.root().join("target/debug")).unwrap();
        copies.push(copy);
    }
    let place = |copy: &Shadow| copy.root().parent().unwrap().to_path_buf();
    let places: Vec<_> = copies.iter().map(place).collect();
    let busy = copies.pop();
    drop(copies);
    fs::create_dir(home.join("0123456789abcdef0123456789abcdef")).unwrap();
    fs::write(home.join("somebody's file"), "").unwrap();
    assert_eq!(Shadow::clean_up(&home).unwrap(), paths(&[]));
    fs::remove_dir_all(repo.beside("gone")).unwrap();
    fs::remove_dir_all(repo.beside("busy")).unwrap();
    assert_eq!(Shadow::clean_up(&home).unwrap(), [repo.beside("gone")]);
    assert!(places[0].exists() && !places[1].exists() && places[2].exists());
    drop(busy);
    assert_eq!(Shadow::clean_up(&home).unwrap(), [repo.beside("busy")]);
    assert_eq!(fs::read_dir(&home).unwrap().count(), 3);
    assert_eq!(Shadow::clean_up(&repo.beside("nothing here")).unwrap(), paths(&[]));
}

/// Whoever builds somewhere else than in a copy leaves things that have to go away too.
#[test]
fn a_place_for_a_worktree_is_made_once_and_goes_away_with_it() {
    let repo = Repo::new();
    repo.write("src/lib.rs", "one\n");
    repo.commit();
    let home = repo.beside("cache/quick");
    let mut places = Vec::new();
    for name in ["kept", "gone"] {
        let linked = repo.beside(name);
        repo.git(["worktree", "add", "-q", linked.to_str().unwrap()]);
        let worktree = repo.worktree_at(&linked);
        let place = worktree.place_in(&home).unwrap();
        assert_eq!(place.parent(), Some(&*home));
        let look = || {
            let about = |path: &Path| Stat::at(fs::File::open(path).unwrap(), b".").unwrap().unwrap();
            let marker = Stat::at(fs::File::open(&place).unwrap(), b"worktree").unwrap().unwrap();
            [about(&home), about(&place), marker]
        };
        let before = look();
        assert_eq!(before.map(|it| it.mode & 0o777), [0o700, 0o700, 0o600]);
        fs::create_dir_all(place.join("target/debug")).unwrap();
        fs::write(place.join("target/debug/built"), "").unwrap();
        let before = look();
        assert_eq!(worktree.place_in(&home).unwrap(), place);
        assert_eq!(look(), before, "nobody wrote anything");
        // It is the one that a copy would have there.
        let copy = Shadow::open(&home, &worktree).unwrap();
        assert_eq!(copy.root().parent(), Some(&*place));
        places.push(place);
    }
    assert_eq!(Shadow::clean_up(&home).unwrap(), paths(&[]));
    fs::remove_dir_all(repo.beside("gone")).unwrap();
    assert_eq!(Shadow::clean_up(&home).unwrap(), [repo.beside("gone")]);
    assert!(places[0].join("target/debug/built").exists() && !places[1].exists());

    let inside = repo.worktree().place_in(&repo.dir.join("target/quick")).unwrap_err().to_string();
    assert!(inside.ends_with("it cannot be inside the worktree"), "{inside}");
    assert!(!repo.dir.join("target").exists());
}

#[test]
fn a_copy_stays_if_nobody_can_say_that_its_worktree_is_gone() {
    let Twins { repo, mut copy } = twins();
    copy.update(&repo.snapshot()).unwrap();
    let place = copy.root().parent().unwrap().to_path_buf();
    let home = repo.beside("copies");
    drop(copy);
    fs::rename(&repo.dir, repo.beside("moved")).unwrap();
    let is_kept = || Shadow::clean_up(&home).unwrap().is_empty() && place.join("source/Cargo.toml").exists();

    // Its disk is not connected, or only the directory where that disk goes is there.
    let marker = fs::read(place.join("worktree")).unwrap();
    let root = marker.split(|it| *it == 0).next().unwrap();
    let on_disk = |disk: &Path| [root, b"\0", disk.as_os_str().as_encoded_bytes()].concat();
    for disk in [&repo.beside("not connected"), &home] {
        fs::write(place.join("worktree"), on_disk(disk)).unwrap();
        assert!(is_kept(), "{}", disk.display());
    }
    // Somebody keeps a directory of ours under another name, or something of their own that looks like one.
    fs::write(place.join("worktree"), &marker).unwrap();
    let other = home.join("somebody keeps this");
    fs::rename(&place, &other).unwrap();
    assert_eq!(Shadow::clean_up(&home).unwrap(), paths(&[]));
    assert!(other.join("source/Cargo.toml").exists());
    fs::rename(&other, &place).unwrap();
    assert!(!is_kept());
}

#[test]
fn files_of_a_submodule_are_copied_from_wherever_they_are() {
    let repo = with_submodule();
    let mut copy = open(&repo);
    copy.update(&repo.snapshot()).unwrap();
    let read = |copy: &Shadow| fs::read_to_string(copy.root().join("vendor/library/lib.rs")).unwrap();
    assert_eq!(read(&copy), "library\n");
    assert!(!copy.root().join("vendor/library/.git").exists());
    let staged = repo.staged();
    repo.write("vendor/library/lib.rs", "edited\n");
    copy.update(&repo.snapshot()).unwrap();
    assert_eq!(read(&copy), "edited\n");
    copy.update(&staged).unwrap();
    assert_eq!(read(&copy), "library\n");
}

#[test]
fn two_files_that_this_disk_cannot_tell_apart_are_not_taken_for_one() {
    let Twins { repo, mut copy } = twins();
    // Somebody committed them where names that differ in case are two.
    for (name, text) in [("src/Same.rs", "one\n"), ("src/same.rs", "two\n")] {
        repo.write("text", text);
        let content = repo.git(["hash-object", "-w", "text"]);
        repo.git(["update-index", "--add", "--cacheinfo", &format!("100644,{content},{name}")]);
    }
    repo.remove("text");
    let can_tell_apart = !repo.dir.join("SRC").exists();
    match copy.update(&repo.staged()) {
        Ok(_) => assert!(can_tell_apart),
        Err(Error::CannotName { reason, .. }) => {
            assert!(!can_tell_apart && reason == "on this disk, another file has the same name");
        }
        Err(other) => panic!("{other}"),
    }
    // Whatever that left there, the next one is right.
    copy.update(&repo.snapshot()).unwrap();
    assert_eq!(tree(copy.root()), tree(&repo.dir));
}

/// Cargo believes the clock. After somebody sets it back, what changes looks older than what was built from it.
#[test]
fn if_the_clock_goes_back_nothing_is_left_of_what_was_built() {
    let mut twins = twins();
    twins.update();
    let places = [twins.copy.root().join("target"), twins.copy.target("stock")];
    let build = || {
        for target in &places {
            fs::create_dir_all(target.join("debug")).unwrap();
            fs::write(target.join("debug/built"), "").unwrap();
        }
    };
    let left = || places.each_ref().map(|it| it.join("debug/built").exists());
    let mut left_after = |ahead: u64| {
        build();
        let memory = twins.copy.root().with_file_name("memory");
        let time = SystemTime::now() + Duration::from_secs(ahead);
        fs::File::options().write(true).open(memory).unwrap().set_modified(time).unwrap();
        let updated = twins.copy.update(&twins.repo.snapshot()).unwrap();
        (left(), updated.written.len())
    };
    assert_eq!(left_after(0), ([true; 2], 0));
    assert_eq!(left_after(5), ([true; 2], 0), "if another computer keeps the files, its clock is not exactly ours");
    assert_eq!(left_after(3600), ([false; 2], 7));
    // Once is enough.
    build();
    twins.copy.update(&twins.repo.snapshot()).unwrap();
    assert_eq!(left(), [true; 2]);
    // Somebody sets the clock forward and builds, though nothing changed. Later that has to be known.
    let memory = twins.copy.root().with_file_name("memory");
    let time = || fs::metadata(&memory).unwrap().modified().unwrap();
    let before = time();
    thread::sleep(Duration::from_millis(20));
    assert_eq!(twins.copy.update(&twins.repo.snapshot()).unwrap(), Updated::default());
    assert!(time() > before);
    // If nobody knows what was in the copy, nobody knows from what it was built.
    twins.update_and_break(Vec::clear);
    twins.copy.update(&twins.repo.snapshot()).unwrap();
    assert_eq!(left(), [false; 2]);
}

/// Another compiler may have made what is there, or an engine that only answers fast. In the copy, Cargo builds in the
/// same place, and it would believe that it is its own.
#[test]
fn where_cargo_builds_nothing_is_copied_and_nothing_is_touched() {
    for rule in ["target\n", ""] {
        let mut twins = twins();
        let repo = &twins.repo;
        repo.write(".gitignore", &format!("{rule}/ignored\n"));
        repo.write("crates/leaf/Cargo.toml", "[package]\nname = \"leaf\"\n");
        repo.write("ignored/leaf/Cargo.toml", "[package]\nname = \"leaf\"\n");
        repo.write("ignored/target/no crate", "");
        let snapshot = repo.snapshot();
        let name = snapshot.id();
        let expected = tree(&repo.dir);
        // Somebody made these directories before Cargo did, so nothing says that they are caches.
        let places = ["target", "crates/leaf/target", "ignored/leaf/target"];
        places.iter().for_each(|it| repo.write(&format!("{it}/debug/theirs"), "theirs\n"));
        assert_eq!(repo.snapshot().id(), name);
        let left_out = if rule.is_empty() { &["crates/leaf/target", "target"][..] } else { &[] };
        assert_eq!(repo.snapshot().left_out(), paths(left_out));
        twins.copy.update(&twins.repo.snapshot()).unwrap();
        assert_eq!(tree(twins.copy.root()), expected);

        twins.write_in_copy("target/debug/ours", "ours\n");
        let with_ours = tree(twins.copy.root());
        let mut check = || {
            let snapshot = twins.repo.snapshot();
            assert_eq!(snapshot.id(), name);
            assert_eq!(twins.copy.update(&snapshot).unwrap(), Updated::default());
            assert_eq!(tree(twins.copy.root()), with_ours);
        };
        check();
        // Many people have it on another disk.
        fs::remove_dir_all(twins.repo.dir.join("target")).unwrap();
        fs::create_dir(twins.repo.beside("elsewhere")).unwrap();
        for to in ["../elsewhere", "/nowhere/at/all", "ignored/leaf", "nowhere"] {
            twins.repo.link("target", to);
            check();
            twins.repo.remove("target");
        }
        // What is committed counts, and still nothing else that is there.
        twins.repo.write("target/debug/theirs", "theirs\n");
        twins.repo.write("target/.gitkeep", "");
        twins.repo.git(["add", "-f", "target/.gitkeep"]);
        assert_eq!(twins.repo.snapshot().difference(&snapshot), paths(&["target/.gitkeep"]));
        let left_out = if rule.is_empty() { &["crates/leaf/target", "target/debug"][..] } else { &[] };
        assert_eq!(twins.repo.snapshot().left_out(), paths(left_out));
        for written in [&["target/.gitkeep"][..], &[]] {
            assert_eq!(twins.copy.update(&twins.repo.snapshot()).unwrap(), updated(written, &[]));
        }
        assert!(twins.copy.root().join("target/debug/ours").exists());
        assert!(!twins.copy.root().join("target/debug/theirs").exists());
    }
}

#[test]
fn nothing_is_written_twice_however_its_accents_are_written() {
    let repo = Repo::new();
    repo.write(".gitignore", "/data\n");
    repo.write("data/cancio\u{301}n/an\u{303}o.txt", "ignored\n");
    repo.write("src/cancio\u{301}n.rs", "counted\n");
    let mut copy = Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap();
    assert_eq!(copy.update(&repo.snapshot()).unwrap().written.len(), 3);
    assert_eq!(copy.update(&repo.snapshot()).unwrap(), Updated::default());
    assert_eq!(fs::read_to_string(copy.root().join("data/cancio\u{301}n/an\u{303}o.txt")).unwrap(), "ignored\n");
}

/// What the program that will be killed runs. It is not a test.
#[test]
#[ignore = "only another test runs it"]
fn what_the_killed_program_runs() {
    let (Some(home), Some(dir)) = (std::env::var_os("CHISPA_TEST_HOME"), std::env::var_os("CHISPA_TEST_DIR")) else {
        return;
    };
    let worktree = Worktree::find(Path::new(&dir)).unwrap();
    let mut copy = Shadow::open(Path::new(&home), &worktree).unwrap();
    let snapshot = worktree.snapshot().unwrap();
    println!("\nready");
    copy.update(&snapshot).unwrap();
    println!("\ndone");
}

#[test]
fn an_update_can_be_killed_at_any_moment() {
    let repo = Repo::new();
    repo.write(".gitignore", "*.log\n");
    let home = repo.beside("copies");
    let mut dice = Dice(3);
    let program = |repo: &Repo| {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "tests::shadow::what_the_killed_program_runs", "--ignored", "--nocapture"]);
        command.env_clear().envs(repo.environment.clone()).env("CHISPA_TEST_HOME", &home);
        command.env("CHISPA_TEST_DIR", &repo.dir).stdout(Stdio::piped()).stderr(Stdio::null());
        command
    };
    // What a build saw, and when.
    let mut last: Option<(Tree, SystemTime)> = None;
    let (mut in_the_middle, mut patience) = (0, Duration::from_millis(100));
    for round in 0..rounds(25) {
        for _ in 0..2 {
            for _ in 0..dice.roll(150) {
                let path = format!("{}/{}.{}", dice.roll(9), dice.roll(40), dice.pick(&["rs", "log"]));
                if dice.once_in(3) {
                    _ = fs::remove_file(repo.dir.join(&path));
                } else {
                    repo.write(&path, &format!("{}\n", dice.roll(4)));
                }
            }
            let mut child = program(&repo).spawn().unwrap();
            let mut said = BufReader::new(child.stdout.take().unwrap()).lines();
            assert!(said.any(|it| it.unwrap() == "ready"));
            let start = Instant::now();
            if round == 0 {
                assert!(said.any(|it| it.unwrap() == "done"));
                patience = start.elapsed();
            } else {
                thread::sleep(patience.mul_f64(dice.roll(1000) as f64 / 1000.0));
            }
            child.kill().unwrap();
            child.wait().unwrap();
            let left = fs::read_dir(&home).unwrap().next().unwrap().unwrap().path();
            in_the_middle += usize::from(left.join("pending").exists());
        }
        let mut copy = Shadow::open(&home, &repo.worktree()).unwrap();
        copy.update(&repo.snapshot()).unwrap();
        let now = tree(copy.root());
        assert_eq!(now, tree(&repo.dir), "round {round}");
        if let Some((before, moment)) = last {
            for (path, file) in now.iter().filter(|(path, file)| before.get(*path) != Some(file)) {
                let time = fs::symlink_metadata(copy.root().join(path)).unwrap().modified().unwrap();
                assert!(time > moment, "round {round}: a build would not notice that {path:?} is {file:?} now");
            }
        }
        thread::sleep(Duration::from_millis(2));
        last = Some((now, SystemTime::now()));
        thread::sleep(Duration::from_millis(2));
    }
    assert!(in_the_middle > 0, "it was never killed in the middle");
}
