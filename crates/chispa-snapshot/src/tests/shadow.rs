//! Copies of a worktree where nobody types.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use chispa_vandal::Dice;

use super::random::rounds;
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
pub(super) type Tree = BTreeMap<PathBuf, (u32, Vec<u8>)>;

pub(super) fn tree(dir: &Path) -> Tree {
    let mut tree = BTreeMap::new();
    let mut directories = vec![dir.to_path_buf()];
    while let Some(at) = directories.pop() {
        let Ok(children) = fs::read_dir(&at) else {
            tree.insert(at.strip_prefix(dir).unwrap().into(), (0, b"closed".to_vec()));
            continue;
        };
        let children: Vec<_> = children.map(|it| it.unwrap().path()).collect();
        if children.is_empty() {
            tree.insert(at.strip_prefix(dir).unwrap().into(), (0, b"nothing".to_vec()));
        }
        for path in children {
            let name = path.strip_prefix(dir).unwrap().to_path_buf();
            // Some folders say what is in them and let nobody look at it.
            let Ok(about) = fs::symlink_metadata(&path) else {
                tree.insert(name, (0, b"closed".to_vec()));
                continue;
            };
            if name == Path::new(".git") {
                continue;
            }
            if about.is_symlink() {
                tree.insert(name, (1, fs::read_link(&path).unwrap().into_os_string().into_encoded_bytes()));
            } else if about.is_file() {
                tree.insert(name, (about.mode() & 0o777, fs::read(&path).unwrap_or_else(|_| b"closed".to_vec())));
            } else {
                directories.push(path);
            }
        }
    }
    tree
}

/// Whether Git says the same in the copy.
fn agree(twins: &Twins) {
    let questions = [&["log", "--format=%H %D"][..], &["status", "--porcelain"], &["diff-index", "HEAD"]];
    let [there, here] = [twins.copy.root(), &twins.repo.dir].map(|dir| questions.map(|it| twins.repo.run(dir, it)));
    assert!(there.iter().all(Result::is_ok), "{there:?}");
    assert_eq!(there, here);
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

/// Somebody commits while we copy it. Then the one that they write can be older than ours.
#[test]
fn an_index_that_somebody_writes_while_we_copy_it_gets_there_the_next_time() {
    let mut twins = twins();
    twins.update();
    twins.repo.write("src/new.rs", "new\n");
    twins.repo.git(["add", "-A"]);
    let index = fs::File::options().write(true).open(twins.repo.dir.join(".git/index")).unwrap();
    index.set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
    twins.update();
    assert_eq!(twins.repo.run(twins.copy.root(), &["ls-files", "src/new.rs"]).unwrap(), "src/new.rs");
    agree(&twins);
}

#[test]
fn an_index_in_two_parts_gets_there_whole() {
    let mut twins = twins();
    twins.repo.git(["update-index", "--split-index"]);
    for name in ["src/one.rs", "src/two.rs"] {
        twins.repo.write(name, "new\n");
        twins.repo.git(["add", "-A"]);
        twins.update();
        agree(&twins);
        twins.repo.commit();
    }
}

/// Then Git finds its lock, and would never write there again.
#[test]
fn a_git_that_was_killed_in_the_copy_is_in_nobodys_way() {
    let mut twins = twins();
    twins.update();
    fs::write(twins.copy.root().join("../worktrees/copy/index.lock"), "").unwrap();
    twins.repo.write("src/lib.rs", "edited\n");
    twins.repo.commit();
    twins.update();
    agree(&twins);
}

#[test]
fn the_programs_that_somebody_has_for_git_do_not_run_in_the_copy() {
    let mut twins = twins();
    let (hook, ran) = (".git/hooks/post-index-change", twins.repo.beside("ran"));
    twins.repo.program(hook, &format!("#!/bin/sh\npwd >> '{}'\nexit 1\n", ran.display()));
    twins.repo.git(["config", "core.fsmonitor", twins.repo.dir.join(hook).to_str().unwrap()]);
    twins.repo.write("src/lib.rs", "edited\n");
    twins.repo.commit();
    twins.update();
    let ran = fs::read_to_string(ran).unwrap();
    assert!(ran.contains(twins.repo.dir.to_str().unwrap()), "it does where somebody works: {ran}");
    assert!(!ran.contains(twins.copy.root().to_str().unwrap()), "{ran}");
}

/// The file `HEAD` says nothing in such a repository.
#[test]
fn a_repository_with_its_branches_in_tables_has_copies_too() {
    let repo = Repo::outside_git();
    if repo.try_git(["init", "-q", "-b", "main", "--ref-format=reftable"]).is_err() {
        return; // This Git is too old.
    }
    repo.write("src/lib.rs", "one\n");
    repo.commit();
    let copy = open(&repo);
    let mut twins = Twins { repo, copy };
    let where_is = |twins: &Twins| {
        let ask = |dir: &Path| twins.repo.run(dir, &["rev-parse", "--symbolic-full-name", "HEAD"]).unwrap();
        assert_eq!(ask(twins.copy.root()), ask(&twins.repo.dir));
        ask(twins.copy.root())
    };
    for (go, expected) in [
        (&["checkout", "-q", "main"][..], "refs/heads/main"),
        (&["checkout", "-q", "-b", "other"], "refs/heads/other"),
        (&["checkout", "-q", "--detach"], "HEAD"),
        (&["checkout", "-q", "main"], "refs/heads/main"),
    ] {
        twins.repo.run(&twins.repo.dir, go).unwrap();
        twins.repo.write("src/lib.rs", &format!("{go:?}\n"));
        twins.repo.commit();
        for _ in 0..2 {
            twins.update();
            agree(&twins);
            assert_eq!(where_is(&twins), expected);
        }
    }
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

/// Cargo follows links. It goes by the date of what one leads to now, or of what it led to when it built.
#[test]
fn what_is_behind_a_link_that_changes_gets_a_new_time_too() {
    let mut twins = twins();
    for path in ["data/old/one", "data/new/two", "data/new-er", "far", "near"] {
        twins.repo.write(path, path);
    }
    twins.repo.link("data/now", "old");
    twins.repo.link("data/new/up", "../../far");
    twins.update();
    let before = twins.times();
    thread::sleep(Duration::from_millis(20));

    // One leads somewhere else, and a file has taken the place of the other.
    for path in ["data/now", "src/link"] {
        twins.repo.remove(path);
    }
    twins.repo.link("data/now", "new");
    twins.repo.write("src/link", "a file\n");
    assert_eq!(twins.update(), updated(&["data/now", "src/link"], &[]));
    let now = twins.times();
    let touched: Vec<_> = now.iter().filter(|it| before[it.0] != *it.1).map(|it| it.0.clone()).collect();
    let behind = ["data/new/two", "data/new/up", "data/now", "data/old/one", "far"];
    assert_eq!(touched, paths(&[&behind[..], &["src/deep/er/other.rs", "src/link"]].concat()));

    assert_eq!(twins.update(), updated(&[], &[]));
    assert_eq!(twins.times(), now, "it changes only once");
}

/// Nobody can say by reading it whether what Git wrote is right, so there its date has to be the one that we gave it.
#[test]
fn what_git_converts_can_be_behind_a_link_that_changes() {
    let mut twins = twins();
    twins.repo.write(".gitattributes", "*.bat text eol=crlf\n");
    twins.repo.write("data/old/run.bat", "old\r\n");
    twins.repo.write("data/new/run.bat", "one\r\n");
    twins.repo.link("data/now", "old");
    twins.repo.git(["add", "-A"]);
    twins.copy.update(&twins.repo.staged()).unwrap();
    let before = twins.time("data/new/run.bat");
    thread::sleep(Duration::from_millis(20));

    twins.repo.write("data/new/run.bat", "two\r\n");
    twins.repo.remove("data/now");
    twins.repo.link("data/now", "new");
    twins.repo.git(["add", "-A"]);
    // Now only Git can write what somebody has added.
    twins.repo.write("data/new/run.bat", "edited\r\n");
    let staged = twins.repo.staged();
    twins.copy.update(&staged).unwrap();
    assert_eq!(fs::read_to_string(twins.copy.root().join("data/now/run.bat")).unwrap(), "two\r\n");
    assert!(twins.time("data/new/run.bat") > before);
    assert_eq!(twins.copy.update(&staged).unwrap(), Updated::default());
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
    // Also where Git ignores it. The next test could pass only because it finds that.
    twins.write_in_copy("src/build.log", "made by a build\n");
    twins.write_in_copy("ignored/made.rs", "made by a build\n");
    fs::create_dir_all(twins.copy.root().join("ignored/empty/dir")).unwrap();
    for pipe in ["ignored/pipe", "left/pipe"] {
        assert!(Command::new("mkfifo").arg(twins.copy.root().join(pipe)).status().unwrap().success());
    }
    let written = ["run.sh", "secret", "src/lib.rs"];
    let removed =
        ["ignored/made.rs", "ignored/pipe", "left/over/file", "left/pipe", "src/bin/extra.rs", "src/build.log"];
    assert_eq!(twins.update(), updated(&written, &removed));
    assert!(twins.time("src/lib.rs") > time);
    assert_eq!(twins.time("src/deep/er/other.rs"), same_again, "it says the same, so it did not change");
}

/// One of them may have made what goes, and Cargo would think that it is still there.
#[test]
fn when_something_goes_that_we_have_not_put_there_the_build_scripts_are_new() {
    let mut twins = twins();
    let package = |build: &str| format!("[package]\nname = \"any\"\nedition = \"2024\"\n{build}");
    for (path, text) in [
        ("named/Cargo.toml", "[project]\nname = \"old\"\nedition = \"2021\"\nbuild = \"make.rs\"\n".into()),
        ("shares/Cargo.toml", package("build = \"../shared/build.rs\"\n")),
        ("usual/Cargo.toml", package("")),
    ] {
        twins.repo.write(path, &text);
    }
    for path in ["named/build.rs", "named/make.rs", "shared/build.rs", "usual/build.rs"] {
        twins.repo.write(path, "fn main() {}\n");
    }
    ["ignored/one", "ignored/two"].iter().for_each(|it| twins.repo.write(it, "ours\n"));
    twins.update();
    let mut last = twins.times();
    let mut touched = |twins: &mut Twins, removed: &[&str]| -> Vec<_> {
        thread::sleep(Duration::from_millis(20));
        assert_eq!(twins.update(), updated(&[], removed));
        let now = twins.times();
        let before = std::mem::replace(&mut last, now.clone());
        now.into_iter().filter(|it| before[&it.0] != it.1).map(|it| it.0).collect()
    };
    twins.repo.remove("ignored/one");
    assert_eq!(touched(&mut twins, &["ignored/one"]), paths(&[]), "no script has made this one");
    twins.write_in_copy("ignored/made.rs", "made by a build\n");
    let scripts = paths(&["named/make.rs", "shared/build.rs", "usual/build.rs"]);
    assert_eq!(touched(&mut twins, &["ignored/made.rs"]), scripts);
    assert_eq!(touched(&mut twins, &[]), paths(&[]), "it changes only once");
    fs::create_dir(twins.copy.root().join("usual/made")).unwrap();
    assert_eq!(touched(&mut twins, &[]), scripts, "a script can look for a folder too");
}

/// In a folder that somebody has given to Cargo there can be something of theirs too, and then the copy has that.
#[test]
fn what_cargo_builds_in_a_folder_with_something_else_stays() {
    let mut twins = twins();
    twins.repo.write("ignored/notes", "mine\n");
    twins.update();
    for path in ["ignored/.rustc_info.json", "ignored/debug/built"] {
        twins.write_in_copy(path, "by Cargo\n");
    }
    twins.repo.write("ignored/notes", "mine too\n");
    let snapshot = twins.repo.snapshot();
    assert_eq!(twins.copy.update(&snapshot).unwrap(), updated(&["ignored/notes"], &[]));
    assert!(twins.copy.root().join("ignored/debug/built").exists());
}

/// Whoever runs next must not find it. But the folder is there since somebody has compiled the test, and it counts on
/// it.
#[test]
fn what_tests_leave_in_the_folders_of_cargo_goes_and_the_folders_stay() {
    let mut twins = twins();
    twins.repo.write("target/tmp/known/file", "of the project\n");
    twins.repo.git(["add", "target"]);
    twins.repo.write("../elsewhere/tmp/file", "of somebody else\n");
    twins.update();
    for path in ["debug/built", "tmp/left", "tmp/more/left", "aarch64-apple-darwin/tmp/deep/left"] {
        twins.write_in_copy(&format!("target/{path}"), "in the copy\n");
    }
    let (target, elsewhere) = (twins.copy.root().join("target"), twins.repo.beside("elsewhere"));
    for closed in ["tmp/more", "aarch64-apple-darwin/tmp"] {
        fs::set_permissions(target.join(closed), Permissions::from_mode(0o500)).unwrap();
    }
    symlink(&elsewhere, target.join("link")).unwrap();
    for it in [&target, &target.join("link"), &target.join("nothing")] {
        twins.copy.empty_tmp(it).unwrap();
    }
    let there: Vec<_> = tree(&target).into_keys().collect();
    assert_eq!(there, paths(&["aarch64-apple-darwin/tmp", "debug/built", "link", "tmp/known/file"]));
    assert!(elsewhere.join("tmp/file").exists());
}

/// A test wants to see what a program says then. If somebody stops it there, nobody gives the permissions back.
#[test]
fn what_a_test_has_closed_in_the_copy_is_opened_again() {
    let mut twins = twins();
    twins.repo.write("data/file", "data\n");
    twins.update();
    let root = twins.copy.root().to_path_buf();
    let close = |path: &str, mode| fs::set_permissions(root.join(path), Permissions::from_mode(mode)).unwrap();
    close("src/lib.rs", 0);
    assert_eq!(twins.update(), updated(&["src/lib.rs"], &[]));
    close("data", 0);
    assert_eq!(twins.update(), Updated::default());
    twins.write_in_copy("data/left", "by a test\n");
    twins.write_in_copy("left/over/file", "by a test\n");
    twins.write_in_copy("ignored/deep/file", "by a test\n");
    close("data", 0o500);
    close("left/over", 0);
    close("ignored/deep", 0);
    assert_eq!(twins.update(), updated(&[], &["data/left", "ignored/deep/file", "left/over/file"]));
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
pub(super) fn seen(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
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

/// A commit is still what it was when somebody makes a directory in the place of one of its files.
#[test]
fn what_would_be_committed_goes_before_what_is_in_its_place_now() {
    let mut twins = twins();
    let (repo, dir) = (&twins.repo, &twins.repo.dir);
    let committed = ["build", "empty", "out/file"];
    committed.iter().for_each(|it| repo.write(it, "committed\n"));
    repo.git(["add", "-A"]);
    repo.write(".git/info/exclude", "/build/\n/out\n");
    repo.remove("build");
    repo.write("build/made", "by a build\n");
    repo.remove("empty");
    fs::create_dir(dir.join("empty")).unwrap();
    fs::remove_dir_all(dir.join("out")).unwrap();
    repo.write("out", "by a build\n");
    twins.copy.update(&repo.staged()).unwrap();
    let said = committed.map(|it| fs::read_to_string(twins.copy.root().join(it)).unwrap());
    assert_eq!(said, ["committed\n"; 3]);
    twins.update();
}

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
    twins.copy.update_what_is_open(&twins.repo.snapshot()).unwrap_err();
    assert!(twins.copy.root().join("new.log").exists());
    // And this one before it removes that file.
    locked(&first, 0o555);
    twins.repo.remove("new.log");
    twins.repo.remove("a/old");
    twins.repo.write("newer.log", "");
    twins.copy.update_what_is_open(&twins.repo.snapshot()).unwrap_err();
    assert!(twins.copy.root().join("new.log").exists());
    locked(&first, 0o755);
    locked(&last, 0o755);
    twins.update();
}

/// A test that goes through all the cases would find one there that is nowhere else, and it says nothing.
#[test]
fn a_folder_with_nothing_in_it_that_git_ignores_goes_away_too() {
    let mut twins = twins();
    let dir = twins.repo.dir.clone();
    let make = |path: &str| fs::create_dir_all(dir.join(path)).unwrap();
    ["ignored/cases/one/said", "ignored/cases/two/said", "ignored/three", "src/four"].into_iter().for_each(make);
    twins.repo.write("ignored/cases/one/asked", "one\n");
    twins.update();
    // One goes away with what was next to it, and something else takes the place of the others.
    fs::remove_dir_all(dir.join("ignored/cases/one")).unwrap();
    twins.repo.write("ignored/cases/two/said/more", "two\n");
    fs::remove_dir(dir.join("ignored/three")).unwrap();
    twins.repo.write("ignored/three", "now it is a file\n");
    twins.update();

    // An update that nobody finishes has made this one.
    let closed = twins.copy.root().join("src");
    let permit = |mode| fs::set_permissions(&closed, Permissions::from_mode(mode)).unwrap();
    ["ignored/five", "src/six"].into_iter().for_each(make);
    permit(0o555);
    twins.copy.update_what_is_open(&twins.repo.snapshot()).unwrap_err();
    assert!(twins.copy.root().join("ignored/five").exists());
    fs::remove_dir(dir.join("ignored/five")).unwrap();
    permit(0o755);
    twins.update();
    assert_eq!(twins.update(), Updated::default());
    fs::remove_dir_all(dir.join("ignored")).unwrap();
    twins.update();
}

/// A test closes a folder to see what a program says then. If somebody stops it there, the next one finds it open
/// again, also if the copy had nothing to do in it.
#[test]
fn no_folder_stays_closed() {
    let mut twins = twins();
    fs::create_dir(twins.repo.dir.join("src/empty")).unwrap();
    twins.update();
    for (folder, mode) in [("", 0o500), ("src", 0o555), ("src/empty", 0o444), ("src/empty", 0o500), ("src/deep", 0)] {
        let folder = twins.copy.root().join(folder);
        fs::set_permissions(&folder, Permissions::from_mode(mode)).unwrap();
        assert_eq!(twins.update(), Updated::default());
        assert_eq!(fs::metadata(&folder).unwrap().mode() & 0o700, 0o700, "{} was {mode:o}", folder.display());
    }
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

/// Stock Rust answers behind, and by then there can be something else around the files that somebody asked about.
#[test]
fn an_older_snapshot_can_have_what_is_around_it_by_now() {
    for take in [Repo::snapshot, Repo::staged] {
        let Twins { repo, mut copy } = twins();
        let dir = |path: &str| repo.dir.join(path);
        ["ignored/goes", "ignored/changes"].iter().for_each(|it| repo.write(it, "before\n"));
        fs::create_dir(dir("was empty")).unwrap();
        let before = take(&repo);
        repo.remove("ignored/goes");
        ["ignored/changes", "comes.log"].iter().for_each(|it| repo.write(it, "after\n"));
        fs::remove_dir(dir("was empty")).unwrap();
        fs::create_dir(dir("is empty")).unwrap();
        repo.mode("secret", 0o644);
        repo.mode("src/lib.rs", 0o600);
        let (after, now) = (before.with_what_is_around().unwrap(), take(&repo));
        let around = |it: &Snapshot| it.look_at_left_out().unwrap().name_without(&BTreeSet::new());
        assert_eq!((after.id(), around(&after)), (now.id(), around(&now)));
        copy.update(&after).unwrap();
        assert_eq!(tree(copy.root()), tree(&repo.dir));

        // Something else is in the place of these files by now, and what counts goes first.
        ["run.sh", "Cargo.toml"].iter().for_each(|it| repo.remove(it));
        repo.write("run.sh/made.log", "after\n");
        fs::create_dir(dir("Cargo.toml")).unwrap();
        copy.update(&before.with_what_is_around().unwrap()).unwrap();
        let said = ["run.sh", "Cargo.toml"].map(|it| fs::read_to_string(copy.root().join(it)).unwrap());
        assert_eq!(said, ["#!/bin/sh\n", "[workspace]\n"]);
    }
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
    // No caches.
    let repo = &twins.repo;
    repo.write("target/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n");
    repo.write("target/debug/huge", "huge\n");
    repo.write("ignored/target/.rustc_info.json", "{}");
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
    assert_eq!(updated, self::updated(&[".env"], &["dist/assets/index.js", "dist/made/by.build"]));
    assert_eq!(twins.time("src/generated.rs"), times[Path::new("src/generated.rs")]);
    assert!(!twins.copy.root().join("dist").exists());
}

/// Tests read what is there, and some ask Git about it.
#[test]
fn another_repository_inside_of_this_one_is_in_the_copy_too() {
    let mut twins = twins();
    let repo = &twins.repo;
    for place in ["ignored/clone", "clone"] {
        repo.git(["clone", "-q", ".", place]);
    }
    // There somebody works on something else.
    repo.git(["worktree", "add", "-q", "--detach", "ignored/tree"]);
    let mut expected = tree(&repo.dir);
    expected.retain(|it, _| !it.starts_with("ignored/tree"));
    assert_eq!(twins.copy.update(&twins.repo.snapshot()).unwrap().missing, paths(&[]));
    assert_eq!(tree(twins.copy.root()), expected);
    agree(&twins);

    // What a test does in it stays in the copy, and the next one finds it as it is in the worktree.
    let before = seen(&twins.repo.dir);
    twins.write_in_copy("clone/src/lib.rs", "a test did this\n");
    let commit = ["commit", "-q", "-a", "-m", "a test did this"];
    twins.repo.git_in(&twins.copy.root().join("clone"), commit);
    assert_ne!(tree(twins.copy.root()), expected);
    twins.copy.update(&twins.repo.snapshot()).unwrap();
    assert_eq!(tree(twins.copy.root()), expected);
    assert_eq!(seen(&twins.repo.dir), before);

    fs::remove_dir_all(twins.repo.dir.join("clone")).unwrap();
    expected.retain(|it, _| !it.starts_with("clone"));
    twins.copy.update(&twins.repo.snapshot()).unwrap();
    assert_eq!(tree(twins.copy.root()), expected);
}

/// With that file, Git takes the folder of the copy for the one where somebody works, and writes there what it sees.
#[test]
fn a_file_that_leads_to_a_repository_elsewhere_is_not_in_the_copy_and_that_is_said() {
    let mut twins = twins();
    let repo = &twins.repo;
    let theirs = repo.beside("theirs");
    repo.write("../theirs/file", "theirs\n");
    repo.git_in(&theirs, ["init", "-q"]);
    repo.git_in(&theirs, ["add", "file"]);
    repo.git_in(&theirs, ["commit", "-q", "-m", "test"]);
    let place = repo.dir.join("ignored/tree");
    repo.git_in(&theirs, ["worktree", "add", "-q", "--detach", place.to_str().unwrap()]);
    repo.write("ignored/above/.git", "gitdir: ../../../theirs/.git\n");
    repo.write("ignored/ours/.git", "gitdir: ../../.git/modules/ours\n");
    fs::create_dir(repo.dir.join("ignored/linked")).unwrap();
    repo.link("ignored/linked/.git", theirs.join(".git").to_str().unwrap());
    // These two lead to what comes along.
    repo.write("ignored/near/.git", "gitdir: ../git/here\n");
    fs::create_dir(repo.dir.join("ignored/next")).unwrap();
    repo.link("ignored/next/.git", "../git/here");
    let updated = twins.copy.update(&twins.repo.snapshot()).unwrap();
    let away = ["ignored/above/.git", "ignored/linked/.git", "ignored/ours/.git", "ignored/tree/.git"];
    assert_eq!(updated.missing, paths(&away));
    let mut expected = tree(&twins.repo.dir);
    expected.retain(|it, _| !updated.missing.contains(it));
    assert_eq!(tree(twins.copy.root()), expected);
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
    repo.write("../theirs/src/lib.rs", "theirs\n");
    repo.git_in(&repo.beside("theirs"), ["init", "-q"]);
    repo.link("theirs.log", "../theirs");
    twins.copy.update(&twins.repo.snapshot()).unwrap();
    let root = twins.copy.root();
    let target = |path: &str| fs::read_link(root.join(path)).unwrap();
    assert_eq!(target("ignored/inside"), Path::new("../src/lib.rs"));
    assert_eq!(target("ignored/whole"), root.join("src/lib.rs"));
    assert_eq!((target("ignored/away"), target("ignored/broken")), ("/bin/sh".into(), "nowhere".into()));
    assert_eq!(target("theirs.log"), repo.beside("theirs"), "nobody copies the work of somebody else");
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

    // What a test leaves there goes like everything else, but not what it has downloaded if that is too much too.
    (0..21).for_each(|it| twins.write_in_copy(&format!("modules/{it}"), "x\n"));
    twins.write_in_copy("data/left", "by a test\n");
    let one_of_them = twins.copy.root().join("modules/0");
    let mut removed = || twins.copy.update(&twins.repo.snapshot()).unwrap().removed;
    assert_eq!(removed(), paths(&["data/left"]));
    fs::remove_file(one_of_them).unwrap();
    assert_eq!(removed().len(), 20, "that is not too much any more");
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
    twins.update();
    // Any other update leaves this alone.
    twins.write_in_copy("target/debug/built", "by Cargo\n");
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
    let mut dice = Dice(chispa_vandal::seed(3));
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
    assert!(in_the_middle > 0 || !chispa_vandal::is_usual(), "it was never killed in the middle");
}
