//! What a commit would contain, compared with what is on disk.

use super::*;

fn small() -> Repo {
    let repo = Repo::new();
    repo.write("src/lib.rs", "one\n");
    repo.write("src/other.rs", "other\n");
    repo.write("run.sh", "#!/bin/sh\n");
    repo.commit();
    repo
}

/// What is on disk and would not be in the commit, or the other way around.
fn gap(repo: &Repo) -> Vec<PathBuf> {
    let (staged, disk) = (repo.staged(), repo.snapshot());
    let gap = staged.difference(&disk);
    assert_eq!(gap, disk.difference(&staged));
    assert_eq!(gap.is_empty(), staged.id() == disk.id());
    gap
}

#[test]
fn a_commit_of_everything_has_the_name_of_what_is_on_disk() {
    let repo = Repo::new();
    assert_eq!(gap(&repo), paths(&[]));
    repo.write("src/lib.rs", "one\n");
    repo.write("run.sh", "#!/bin/sh\n");
    repo.mode("run.sh", 0o755);
    repo.link("latest", "src/lib.rs");
    repo.git(["add", "-A"]);
    assert_eq!(gap(&repo), paths(&[]));
    repo.commit();
    assert_eq!(gap(&repo), paths(&[]));
}

#[test]
fn what_was_not_staged_makes_another_name() {
    let repo = small();
    repo.write("src/lib.rs", "two\n");
    assert_eq!(gap(&repo), paths(&["src/lib.rs"]));
    repo.git(["add", "-A"]);
    assert_eq!(gap(&repo), paths(&[]));
    repo.write("src/lib.rs", "six\n");
    assert_eq!(gap(&repo), paths(&["src/lib.rs"]), "staged only in part");
    repo.write("src/lib.rs", "two\n");
    repo.write("src/forgotten.rs", "new\n");
    assert_eq!(gap(&repo), paths(&["src/forgotten.rs"]));
    repo.remove("src/other.rs");
    repo.mode("run.sh", 0o755);
    assert_eq!(gap(&repo), paths(&["run.sh", "src/forgotten.rs", "src/other.rs"]));
}

#[test]
fn a_file_that_will_be_added_some_day_is_not_in_the_commit() {
    let repo = small();
    repo.write("src/later.rs", "later\n");
    repo.write("src/empty.rs", "");
    repo.git(["add", "-N", "src/later.rs", "src/empty.rs"]);
    assert_eq!(gap(&repo), paths(&["src/empty.rs", "src/later.rs"]));
    repo.git(["add", "src/empty.rs"]);
    assert_eq!(gap(&repo), paths(&["src/later.rs"]));
}

#[test]
fn an_ignored_lock_file_is_on_disk_and_in_no_commit_and_that_is_fine() {
    let repo = small();
    repo.write(".gitignore", "Cargo.lock\n/.cargo\n");
    repo.commit();
    let before = repo.staged();
    repo.write("Cargo.lock", "version = 4\n");
    repo.write(".cargo/config.toml", "[build]\n");
    repo.write(".cargo/registry/index", "somebody keeps Cargo's home here\n");
    assert_eq!(gap(&repo), paths(&[]));
    assert_eq!(before.difference(&repo.staged()), paths(&[".cargo/config.toml", "Cargo.lock"]));
}

#[test]
fn a_merge_in_conflict_is_on_disk_but_is_no_commit_yet() {
    let repo = small();
    repo.git(["checkout", "-q", "-b", "other"]);
    repo.write("src/lib.rs", "theirs\n");
    repo.commit();
    repo.git(["checkout", "-q", "main"]);
    repo.write("src/lib.rs", "ours\n");
    repo.commit();
    let before = repo.snapshot();
    assert!(repo.try_git(["merge", "-q", "other"]).is_err());
    assert_eq!(before.difference(&repo.snapshot()), paths(&["src/lib.rs"]));
    let (path, reason) = cannot_name(repo.worktree().staged());
    assert_eq!((&path[..], &reason[..]), ("src/lib.rs", "a merge left it in conflict"));
    repo.write("src/lib.rs", "both\n");
    repo.git(["add", "-A"]);
    assert_eq!(gap(&repo), paths(&[]));
}

#[test]
fn files_that_git_was_told_not_to_look_at_are_looked_at() {
    let repo = small();
    repo.git(["update-index", "--assume-unchanged", "src/lib.rs"]);
    repo.git(["update-index", "--skip-worktree", "src/other.rs"]);
    assert_eq!(gap(&repo), paths(&[]));
    repo.write("src/lib.rs", "two\n");
    repo.write("src/other.rs", "OTHER\n");
    assert_eq!(repo.git(["status", "--porcelain"]), "");
    assert_eq!(gap(&repo), paths(&["src/lib.rs", "src/other.rs"]));
}

#[test]
fn a_sparse_worktree_says_what_it_lacks() {
    let repo = small();
    repo.write("docs/book.md", "book\n");
    repo.write("docs/more/page.md", "page\n");
    repo.commit();
    let whole = repo.snapshot();
    for more in ["--no-sparse-index", "--sparse-index"] {
        repo.git(["sparse-checkout", "set", "--cone", more, "src"]);
        assert!(!repo.dir.join("docs").exists());
        let sparse = repo.snapshot();
        assert_eq!(gap(&repo), paths(&[]));
        assert_eq!(sparse.absent(), paths(&["docs/book.md", "docs/more/page.md"]));
        assert_eq!(whole.difference(&sparse), sparse.absent());
        assert_eq!(sparse.changed_since().unwrap(), paths(&[]));
        // A change where nobody looks is a change all the same.
        let page = repo.git(["rev-parse", "HEAD:src/lib.rs"]);
        repo.git(["update-index", "--cacheinfo", &format!("100644,{page},docs/book.md")]);
        repo.git(["update-index", "--skip-worktree", "docs/book.md"]);
        assert_eq!(sparse.difference(&repo.staged()), paths(&["docs/book.md"]));
        repo.git(["sparse-checkout", "disable"]);
        repo.git(["reset", "-q", "--hard"]);
        assert_eq!(repo.snapshot().id(), whole.id());
    }
}

#[test]
fn an_index_in_several_files_says_the_same() {
    let repo = small();
    repo.write("src/lib.rs", "two\n");
    let before = repo.snapshot();
    repo.git(["update-index", "--split-index"]);
    repo.git(["add", "src/lib.rs"]);
    assert_eq!(repo.snapshot().id(), before.id());
    assert_eq!(gap(&repo), paths(&[]));
}

#[test]
fn the_bytes_on_disk_count_even_if_git_would_store_others() {
    let repo = small();
    repo.write(".gitattributes", "*.rs text=auto\n");
    repo.commit();
    let before = repo.snapshot();
    assert_eq!(gap(&repo), paths(&[]));
    repo.write("src/lib.rs", "one\r\n");
    repo.git(["add", "-A"]);
    assert_eq!(repo.git(["status", "--porcelain"]), "");
    assert_eq!(before.difference(&repo.snapshot()), paths(&["src/lib.rs"]));
    assert_eq!(gap(&repo), paths(&["src/lib.rs"]));
}

/// Most Macs do not mind capital letters, and then Git finds its own files by any name that is the same to them.
#[test]
fn what_git_obeys_is_read_however_its_name_is_written() {
    let repo = small();
    repo.write("src/.GitAttributes", "*.rs text=auto\n");
    repo.write("src/.GitIgnore", "*.log\n");
    repo.commit();
    repo.write("src/lib.rs", "one\r\n");
    repo.write("src/some.log", "");
    repo.git(["add", "-A"]);
    let (stored, is_ignored) = (repo.git(["ls-files", "--eol", "src/lib.rs"]), repo.git(["ls-files", "src/some.log"]));
    assert_eq!(
        (stored.starts_with("i/lf"), is_ignored.is_empty()),
        (cfg!(target_os = "macos"), cfg!(target_os = "macos"))
    );
    assert_eq!(gap(&repo), paths(if stored.starts_with("i/lf") { &["src/lib.rs"] } else { &[] }));
}

#[test]
fn the_same_goes_for_the_configuration_of_the_user() {
    let repo = small();
    repo.git(["config", "core.autocrlf", "input"]);
    assert_eq!(gap(&repo), paths(&[]));
    repo.write("src/lib.rs", "one\r\n");
    repo.git(["add", "-A"]);
    assert_eq!(gap(&repo), paths(&["src/lib.rs"]));
    // Git does not mind capital letters in what these say.
    repo.git(["config", "core.autocrlf", "false"]);
    repo.git(["config", "core.eol", "CRLF"]);
    repo.write(".gitattributes", "*.rs text\n");
    repo.commit();
    assert_eq!(gap(&repo), paths(&[]));
}

/// Git goes to the top before it looks for them, wherever somebody starts it.
#[test]
fn the_files_that_a_configuration_names_are_looked_for_from_the_top() {
    let repo = small();
    repo.write("conf/ignore", "*.log\n");
    repo.write("conf/attributes", "*.rs text\n");
    repo.git(["config", "core.excludesfile", "conf/ignore"]);
    repo.git(["config", "core.attributesfile", "conf/attributes"]);
    repo.write("src/some.log", "");
    repo.write("src/lib.rs", "one\r\n");
    repo.git(["add", "-A"]);
    assert_eq!(repo.git(["ls-files", "src/some.log"]), "");
    assert!(repo.git(["ls-files", "--eol", "src/lib.rs"]).starts_with("i/lf"));
    assert_eq!(gap(&repo), paths(&["src/lib.rs"]));
    // This is how somebody says that there is none.
    repo.git(["config", "core.excludesfile", ""]);
    assert_eq!(gap(&repo), paths(&["src/lib.rs", "src/some.log"]));
}

#[test]
fn a_file_that_git_converts_is_compared_as_it_is_on_disk() {
    let repo = small();
    repo.write(".gitattributes", "*.bat text eol=crlf\n*.big filter=upper\n");
    repo.git(["config", "filter.upper.clean", "tr a-z A-Z"]);
    repo.git(["config", "filter.upper.smudge", "tr A-Z a-z"]);
    repo.write("run.bat", "echo\r\n");
    repo.write("some.big", "large\n");
    repo.write("plain.txt", "text\n");
    repo.commit();
    assert_eq!(repo.git(["show", "HEAD:some.big"]), "LARGE");
    assert_eq!(gap(&repo), paths(&[]));
    let clone = repo.beside("clone");
    repo.git(["clone", "-q", ".", clone.to_str().unwrap()]);
    repo.git_in(&clone, ["config", "filter.upper.smudge", "tr A-Z a-z"]);
    repo.git_in(&clone, ["checkout", "-q", "HEAD~0", "--", "."]);
    fs::remove_file(clone.join("some.big")).unwrap();
    repo.git_in(&clone, ["checkout", "-q", "--", "some.big"]);
    assert_eq!(repo.worktree_at(&clone).snapshot().unwrap().id(), repo.snapshot().id());

    repo.write("some.big", "other\n");
    repo.write("run.bat", "exit\r\n");
    assert_eq!(gap(&repo), paths(&["run.bat", "some.big"]));
    repo.git(["add", "-A"]);
    assert_eq!(gap(&repo), paths(&[]));
}

#[test]
fn a_disk_without_executable_files_does_not_confuse() {
    let repo = small();
    repo.git(["config", "core.fileMode", "false"]);
    for path in ["src/lib.rs", "src/other.rs", "run.sh"] {
        repo.mode(path, 0o777);
    }
    assert_eq!(gap(&repo), paths(&[]));
}

#[test]
fn links_are_named_and_never_followed() {
    let repo = small();
    repo.write(".gitignore", "/ignored\n");
    repo.write("ignored/file", "ignored\n");
    repo.link("there", "ignored");
    repo.link("broken", "nowhere");
    let before = repo.snapshot();
    repo.write("ignored/file", "changed\n");
    assert_eq!(repo.snapshot().id(), before.id());
    assert_eq!(before.changed_since().unwrap(), paths(&[]));
    repo.git(["add", "-A"]);
    assert_eq!(gap(&repo), paths(&[]));
    // A directory of Git's becomes a link to somewhere else.
    fs::rename(repo.dir.join("src"), repo.dir.join("ignored/src")).unwrap();
    repo.link("src", "ignored/src");
    assert_eq!(gap(&repo), paths(&["src", "src/lib.rs", "src/other.rs"]));
}

pub(super) fn with_submodule() -> Repo {
    let repo = small();
    let library = repo.beside("library");
    fs::create_dir(&library).unwrap();
    repo.git_in(&library, ["init", "-q", "-b", "main"]);
    fs::write(library.join("lib.rs"), "library\n").unwrap();
    fs::write(library.join(".gitignore"), "ignored\nCargo.lock\n").unwrap();
    repo.git_in(&library, ["add", "-A"]);
    repo.git_in(&library, ["commit", "-q", "-m", "test"]);
    repo.git(["submodule", "-q", "add", library.to_str().unwrap(), "vendor/library"]);
    repo.write("vendor/library.txt", "sorts before the files of the submodule\n");
    repo.commit();
    repo
}

#[test]
fn the_files_of_a_submodule_count_like_the_rest() {
    let repo = with_submodule();
    assert_eq!(gap(&repo), paths(&[]));
    let clean = repo.snapshot();
    repo.write("vendor/library/lib.rs", "patched\n");
    repo.write("vendor/library/new.rs", "new\n");
    repo.write("vendor/library/ignored", "ignored\n");
    let dirty = paths(&["vendor/library/lib.rs", "vendor/library/new.rs"]);
    assert_eq!(clean.changed_since().unwrap(), dirty);
    assert_eq!(gap(&repo), dirty);
    let inside = repo.dir.join("vendor/library");
    repo.git_in(&inside, ["add", "-A"]);
    repo.git_in(&inside, ["commit", "-q", "-m", "test"]);
    assert_eq!(gap(&repo), dirty, "the submodule has another commit than the one that is staged");
    repo.git(["add", "-A"]);
    assert_eq!(gap(&repo), paths(&[]));

    // Vendored or in a submodule, the same files are the same files.
    let before = repo.snapshot();
    fs::remove_file(inside.join(".git")).unwrap();
    repo.git(["rm", "-q", "-f", "--cached", "vendor/library"]);
    assert_eq!(before.difference(&repo.snapshot()), paths(&[]));
}

#[test]
fn a_submodule_that_is_not_there_is_mentioned() {
    let repo = with_submodule();
    let clone = repo.beside("clone");
    repo.git(["clone", "-q", ".", clone.to_str().unwrap()]);
    let worktree = repo.worktree_at(&clone);
    let snapshot = worktree.snapshot().unwrap();
    assert_eq!(snapshot.absent(), paths(&["vendor/library"]));
    assert_eq!(snapshot.id(), worktree.staged().unwrap().id());
    fs::write(clone.join("vendor/library/copied.rs"), "by hand\n").unwrap();
    assert_eq!(snapshot.changed_since().unwrap(), paths(&["vendor/library/copied.rs"]));
    fs::remove_file(clone.join("vendor/library/copied.rs")).unwrap();
    fs::remove_dir(clone.join("vendor/library")).unwrap();
    assert_eq!(snapshot.changed_since().unwrap(), paths(&["vendor/library"]));
}

#[test]
fn other_repositories_and_caches_are_left_out_and_mentioned() {
    let repo = small();
    let before = repo.snapshot();
    repo.git(["worktree", "add", "-q", "--detach", "trees/one"]);
    repo.git(["clone", "-q", ".", "clones/two"]);
    repo.write("target/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n");
    repo.write("target/debug/leaf", "binary\n");
    let after = repo.snapshot();
    assert_eq!(before.difference(&after), paths(&[]));
    assert_eq!(after.left_out(), paths(&["clones/two", "target", "trees/one"]));
    // One whose repository is gone is only a directory, for Git too.
    fs::remove_dir_all(repo.dir.join("clones/two/.git")).unwrap();
    repo.git(["worktree", "remove", "--force", "trees/one"]);
    repo.write("trees/one/.git", "gitdir: /nowhere/at/all\n");
    repo.write("trees/one/file", "left behind\n");
    let found = after.difference(&repo.snapshot());
    assert_eq!(
        found,
        paths(&["clones/two/run.sh", "clones/two/src/lib.rs", "clones/two/src/other.rs", "trees/one/file"])
    );
    assert_eq!(repo.git(["ls-files", "--others"]).lines().filter(|it| !it.starts_with("target")).count(), 4);
}

#[test]
fn a_change_in_the_same_instant_as_the_index_is_noticed() {
    let repo = small();
    let worktree = repo.worktree();
    for round in 0..100 {
        repo.write("src/lib.rs", &format!("{round:04}a\n"));
        repo.git(["update-index", "src/lib.rs"]);
        repo.write("src/lib.rs", &format!("{round:04}b\n"));
        let expected = crate::content::Format::Sha1.name_bytes(format!("{round:04}b\n").as_bytes());
        assert_eq!(worktree.snapshot().unwrap().content("src/lib.rs"), Some(expected), "round {round}");
    }
}

#[test]
fn looking_changes_nothing_in_the_repository() {
    let repo = small();
    repo.write(".gitattributes", "*.rs text=auto\n");
    repo.write("src/lib.rs", "two\n");
    let index = repo.dir.join(".git/index");
    let seen = || {
        let about = fs::symlink_metadata(&index).unwrap();
        (fs::read(&index).unwrap(), about.modified().unwrap(), std::os::unix::fs::MetadataExt::ino(&about))
    };
    let files = || {
        let mut files = Vec::from_iter(walk(&repo.dir.join(".git")));
        files.sort();
        files
    };
    // As if another Git was at work, or had been killed.
    fs::write(repo.dir.join(".git/index.lock"), "").unwrap();
    let before = (seen(), files());
    let snapshot = repo.snapshot();
    snapshot.changed_since().unwrap();
    repo.staged();
    assert_eq!((seen(), files()), before);
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let children = fs::read_dir(dir).unwrap().map(|it| it.unwrap());
    let below = |it: fs::DirEntry| if it.file_type().unwrap().is_dir() { walk(&it.path()) } else { vec![it.path()] };
    children.flat_map(below).collect()
}
