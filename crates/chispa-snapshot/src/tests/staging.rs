//! What a commit would contain, compared with what is on disk.

use std::collections::BTreeSet;
use std::thread;
use std::time::{Duration, SystemTime};

use super::*;
use crate::Shadow;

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
    assert!(!repo.snapshot().lacks_files());
    let steps: [(&dyn Fn(), &[&str]); 7] = [
        (&|| repo.write("src/lib.rs", "two\n"), &["src/lib.rs"]),
        (&|| repo.write("src/other.rs", "OTHER\n"), &["src/lib.rs", "src/other.rs"]),
        (&|| repo.write("src/lib.rs", "one\n"), &["src/other.rs"]),
        // It has other times by now, and says the same.
        (&|| repo.write("src/other.rs", "other\n"), &[]),
        (&|| repo.mode("src/other.rs", 0o755), &["src/other.rs"]),
        (&|| repo.mode("src/other.rs", 0o644), &[]),
        (&|| repo.remove("src/lib.rs"), &["src/lib.rs"]),
    ];
    for (does, different) in steps {
        does();
        // Whoever adds everything commits what Git had.
        repo.git(["add", "-A"]);
        assert_eq!(repo.git(["status", "--porcelain"]), "");
        assert_eq!(gap(&repo), paths(different));
        assert_eq!((repo.snapshot().lacks_files(), repo.staged().lacks_files()), (!different.is_empty(), false));
    }

    // A file with the same bytes as a link is another thing.
    let repo = small();
    repo.link("latest", "run.sh");
    repo.commit();
    repo.git(["update-index", "--skip-worktree", "latest"]);
    assert!(!repo.snapshot().lacks_files());
    repo.remove("latest");
    repo.write("latest", "run.sh");
    assert!(repo.snapshot().lacks_files());
}

/// The files that Git leaves out of a worktree.
fn absent(of: &Snapshot) -> Vec<PathBuf> {
    of.absent().map(Path::to_owned).collect()
}

/// Whoever gets a commit from there has all of it, and so has the copy of it.
#[test]
fn a_sparse_worktree_says_what_it_lacks() {
    let repo = small();
    repo.write("docs/book.md", "book\n");
    repo.write("docs/more/page.md", "page\n");
    repo.commit();
    let whole = repo.snapshot();
    let mut copy = Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap();
    let page = copy.root().join("docs/more/page.md");
    for (more, is_sparse) in [("--no-sparse-index", false), ("--sparse-index", true)] {
        repo.git(["sparse-checkout", "set", "--cone", more, "src"]);
        assert!(!repo.dir.join("docs").exists());
        // There a whole directory can be one entry, and the index says that it has such.
        let index = fs::read(repo.dir.join(".git/index")).unwrap();
        assert_eq!(index.windows(4).any(|it| it == b"sdir"), is_sparse);
        let sparse = repo.snapshot();
        assert_eq!(absent(&sparse), paths(&["docs/book.md", "docs/more/page.md"]));
        assert_eq!(whole.difference(&sparse), absent(&sparse));
        assert!(sparse.names().all(|it| !it.0.starts_with("docs")), "nobody builds with them there");
        assert_eq!(sparse.changed_since().unwrap(), paths(&[]));
        for commit in [repo.staged(), repo.worktree().committed().unwrap()] {
            assert_eq!((commit.id(), absent(&commit)), (whole.id(), paths(&[])));
        }
        for (what, says) in [(&sparse, None), (&repo.staged(), Some("page\n"))] {
            copy.update(what).unwrap();
            assert_eq!(fs::read_to_string(&page).ok().as_deref(), says);
        }
        // A change where nobody looks is a change all the same.
        let other = repo.git(["rev-parse", "HEAD:src/lib.rs"]);
        repo.git(["update-index", "--cacheinfo", &format!("100644,{other},docs/book.md")]);
        repo.git(["update-index", "--skip-worktree", "docs/book.md"]);
        assert_eq!(sparse.difference(&repo.snapshot()), paths(&["docs/book.md"]));
        assert_eq!(whole.difference(&repo.staged()), paths(&["docs/book.md"]));
        repo.git(["sparse-checkout", "disable"]);
        repo.git(["reset", "-q", "--hard"]);
        assert_eq!(repo.snapshot().id(), whole.id());
    }
}

/// Git brings what a partial clone lacks when somebody needs it. For us it does not: whoever did not want all of that
/// here would get it with their next commit, and wait for it.
#[test]
fn what_only_a_server_has_is_in_no_copy() {
    let repo = small();
    repo.write(".gitattributes", "*.txt eol=crlf\n");
    repo.write("src/words.txt", "word\n");
    repo.commit();
    repo.git(["config", "uploadpack.allowFilter", "true"]);
    let (clone, from) = (repo.beside("clone"), format!("file://{}", repo.dir.display()));
    repo.git(["clone", "-q", "--filter=blob:none", "--sparse", &from, clone.to_str().unwrap()]);
    let missing = || repo.git_in(&clone, ["rev-list", "--objects", "--all", "--missing=print"]).matches('?').count();
    assert_eq!(missing(), 3);
    let worktree = repo.worktree_at(&clone);
    let mut copy = Shadow::open(&repo.beside("copies"), &worktree).unwrap();
    copy.update(&worktree.snapshot().unwrap()).unwrap();
    // The last one is another on disk than in Git.
    for (file, others) in [("src/lib.rs", 2), ("src/other.rs", 1), ("src/words.txt", 0)] {
        let (path, reason) = match copy.update(&worktree.staged().unwrap()) {
            Err(Error::CannotName { path, reason }) => (path, reason),
            other => panic!("{file}: {other:?}"),
        };
        assert_eq!(path, Path::new(file));
        assert_eq!(reason, "it is in the commit, and Git does not have what it says, as in a partial clone");
        assert_eq!(missing(), others + 1, "nobody has asked the server");
        repo.git_in(&clone, ["cat-file", "-p", &format!("HEAD:{file}")]);
    }
    copy.update(&worktree.staged().unwrap()).unwrap();
    assert_eq!(fs::read_to_string(copy.root().join("src/words.txt")).unwrap(), "word\r\n");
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

/// It does not write a file again when its rules change, and it goes on saying that nothing is different.
#[test]
fn what_git_has_converted_stays_as_it_is_when_it_would_not_do_it_any_more() {
    let repo = small();
    let look = || repo.worktree().remembering(repo.beside("names")).snapshot().unwrap();
    let before = look();
    let add = || {
        // It vouches for nothing that has changed in the instant when it says so.
        thread::sleep(Duration::from_millis(20));
        repo.git(["add", "-A"]);
    };
    repo.git(["config", "core.autocrlf", "input"]);
    repo.write("src/lib.rs", "one\r\n");
    // Many a Git only looks at whole seconds, and reads again what is from the same one as its index.
    let file = fs::File::options().write(true).open(repo.dir.join("src/lib.rs")).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
    add();
    assert_eq!(before.difference(&look()), paths(&["src/lib.rs"]));
    repo.git(["config", "core.autocrlf", "false"]);
    repo.write("src/other.rs", "another\n");
    add();
    assert_eq!(repo.git(["diff", "--cached", "--name-only"]), "src/other.rs");
    for time in ["first", "second"] {
        assert_eq!(before.difference(&look()), paths(&["src/lib.rs", "src/other.rs"]), "the {time} time");
    }
}

/// Git takes the carriage returns away on the way to a commit, and does not put them back.
#[test]
fn a_copy_of_what_would_be_committed_does_not_have_what_is_only_on_disk() {
    let by_configuration = |repo: &Repo| drop(repo.git(["config", "core.autocrlf", "input"]));
    let by_attributes = |repo: &Repo| repo.write(".gitattributes", "*.rs text\n");
    // As many write it who have nothing to do on the way back.
    let by_filter = |repo: &Repo| {
        repo.write(".gitattributes", "*.rs filter=strip\n");
        repo.git(["config", "filter.strip.clean", "tr -d '\\r'"]);
        repo.git(["config", "filter.strip.smudge", "cat"]);
    };
    for change_rules in [&by_configuration as &dyn Fn(&Repo), &by_attributes, &by_filter] {
        let repo = small();
        change_rules(&repo);
        repo.write("src/lib.rs", "one\r\n");
        // It vouches for nothing that has changed in the instant when it says so.
        thread::sleep(Duration::from_millis(20));
        repo.git(["add", "-A"]);
        let look = || repo.worktree().remembering(repo.beside("names"));
        let mut copy = Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap();
        let mut says = |of: Snapshot| {
            copy.update(&of).unwrap();
            fs::read_to_string(copy.root().join("src/lib.rs")).unwrap()
        };
        for time in ["first", "second"] {
            assert_eq!(says(look().staged().unwrap()), "one\n", "the {time} time");
            assert_eq!(says(look().snapshot().unwrap()), "one\r\n", "the {time} time");
        }
    }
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

/// Some say of every file that somebody can execute it, or of none, and then Git is told to believe none of it.
#[test]
fn a_disk_that_does_not_know_who_can_execute_a_file_does_not_confuse() {
    let repo = small();
    repo.write(".gitignore", "Cargo.lock\n");
    repo.mode("run.sh", 0o755);
    repo.commit();
    repo.write("Cargo.lock", "version = 4\n");
    repo.git(["config", "core.fileMode", "false"]);
    let all = [".gitignore", "Cargo.lock", "src/lib.rs", "src/other.rs", "run.sh"];
    for (mode, content) in [(0o777, "two\n"), (0o644, "six\n")] {
        repo.write("src/lib.rs", content);
        all.iter().for_each(|it| repo.mode(it, mode));
        assert_eq!(repo.snapshot().difference(&repo.staged()), paths(&["src/lib.rs"]), "only what somebody has edited");
        repo.git(["add", "-A"]);
        assert_eq!((gap(&repo), repo.snapshot().lacks_files()), (paths(&[]), false));
        let mut copy = Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap();
        copy.update(&repo.snapshot()).unwrap();
        let can_run = |it: &&&str| fs::metadata(copy.root().join(it)).unwrap().permissions().mode() & 0o100 != 0;
        let by_git: Vec<_> = all.iter().filter(|it| **it != "Cargo.lock").filter(can_run).collect();
        assert_eq!(by_git, [&"run.sh"], "it is as in a commit, whatever the disk says");
    }
}

/// On any other disk that means that a script can run here, and not where somebody gets the commit.
#[test]
fn a_script_that_only_runs_here_does_not_in_a_commit() {
    let repo = small();
    repo.git(["config", "core.fileMode", "false"]);
    assert!(!repo.snapshot().lacks_files());
    repo.write("new.sh", "#!/bin/sh\n");
    repo.mode("new.sh", 0o755);
    assert!(repo.snapshot().lacks_files(), "Git will add it as any other file");
    repo.git(["add", "-A"]);
    repo.mode("run.sh", 0o700);
    assert_eq!(repo.git(["status", "--porcelain"]), "A  new.sh");
    assert_eq!(gap(&repo), paths(&["new.sh", "run.sh"]));
    assert_eq!((repo.snapshot().lacks_files(), repo.staged().lacks_files()), (true, false));
    let mut copy = Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap();
    copy.update(&repo.staged()).unwrap();
    for path in ["new.sh", "run.sh"] {
        assert_eq!(fs::metadata(copy.root().join(path)).unwrap().permissions().mode() & 0o111, 0, "{path}");
    }
    repo.git(["update-index", "--chmod=+x", "new.sh", "run.sh"]);
    assert_eq!((gap(&repo), repo.snapshot().lacks_files()), (paths(&[]), false));
}

/// All that Git does not believe there is who may execute a file.
#[test]
fn a_staged_file_is_a_file_although_there_is_a_link_on_disk() {
    let repo = small();
    repo.git(["config", "core.fileMode", "false"]);
    let staged = repo.staged();
    repo.remove("src/other.rs");
    repo.link("src/other.rs", "lib.rs");
    assert_eq!(repo.staged().difference(&staged), paths(&[]));
}

/// No commit says it, so there it is as on disk. Often Git does not even see that it has changed: in the same second as
/// before, if it was told not to look at that time, or if its index is in several files.
#[test]
fn who_may_do_what_with_a_file_is_the_same_in_a_commit() {
    let settings = [
        ["core.trustctime", "true"],
        ["core.trustctime", "false"],
        ["core.checkStat", "minimal"],
        ["core.splitIndex", "true"],
        ["core.autocrlf", "true"],
    ];
    for [name, value] in settings {
        let repo = small();
        repo.git(["config", name, value]);
        repo.write("key", "secret\n");
        repo.mode("run.sh", 0o755);
        repo.commit();
        repo.mode("key", 0o600);
        repo.mode("run.sh", 0o700);
        let mut copy = Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap();
        let around = |of: &Snapshot| of.look_at_left_out().unwrap().name_without(&BTreeSet::new());
        let mut check = |when: &str| {
            let on_disk = around(&repo.snapshot());
            assert!(on_disk.is_some());
            for commit in [repo.staged(), repo.worktree().committed().unwrap()] {
                assert_eq!(around(&commit), on_disk, "{name}={value}, {when}");
                copy.update(&commit).unwrap();
                let mode = |path: &str| fs::metadata(copy.root().join(path)).unwrap().permissions().mode() & 0o777;
                assert_eq!([mode("key"), mode("run.sh")], [0o600, 0o700], "{name}={value}, {when}");
            }
        };
        check("before Git looks");
        repo.git(["status"]);
        check("after it");
        repo.write("key", "another\n");
        check("with something else on disk");
    }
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

/// Whether a submodule is at the commit that Git has, its folder does not say. So where Git was told not to look at it,
/// nobody can tell.
#[test]
fn what_git_does_not_see_in_a_submodule_is_in_no_commit() {
    let repo = with_submodule();
    let inside = repo.dir.join("vendor/library");
    repo.git_in(&inside, ["update-index", "--assume-unchanged", "lib.rs"]);
    assert!(!repo.snapshot().lacks_files());
    repo.write("vendor/library/lib.rs", "patched\n");
    assert!(repo.snapshot().lacks_files());
    repo.git_in(&inside, ["update-index", "--no-assume-unchanged", "lib.rs"]);
    assert!(!repo.snapshot().lacks_files(), "Git says that there is something to commit");
    repo.git(["update-index", "--assume-unchanged", "vendor/library"]);
    assert!(repo.snapshot().lacks_files());
}

/// Somebody pulls a commit that asks for another version of a submodule, and Git does not bring that one by itself. Or
/// the version is only in the submodule of another worktree, which has its own repository.
#[test]
fn a_commit_that_asks_for_a_version_of_a_submodule_that_is_not_here_says_how_to_bring_it() {
    let repo = with_submodule();
    let missing = "1".repeat(40);
    let index = ["update-index", "--cacheinfo", &format!("160000,{missing},vendor/library")];
    repo.git(index);
    let Err(Error::CannotName { path, reason }) = repo.worktree().staged() else { panic!("nobody can know it") };
    assert_eq!(path, Path::new("vendor/library"));
    assert!(reason.contains(&missing) && reason.contains("git submodule update"), "{reason}");
}

#[test]
fn a_submodule_that_is_not_there_is_mentioned() {
    let repo = with_submodule();
    let clone = repo.beside("clone");
    repo.git(["clone", "-q", ".", clone.to_str().unwrap()]);
    let worktree = repo.worktree_at(&clone);
    let snapshot = worktree.snapshot().unwrap();
    assert!(snapshot.content("vendor/library").is_some());
    // Whoever gets a commit has no more than that either.
    assert_eq!((absent(&snapshot), snapshot.id()), (paths(&[]), worktree.staged().unwrap().id()));
    fs::write(clone.join("vendor/library/copied.rs"), "by hand\n").unwrap();
    assert_eq!(snapshot.changed_since().unwrap(), paths(&["vendor/library/copied.rs"]));
    fs::remove_file(clone.join("vendor/library/copied.rs")).unwrap();
    fs::remove_dir(clone.join("vendor/library")).unwrap();
    assert_eq!(snapshot.changed_since().unwrap(), paths(&["vendor/library"]));
}

#[test]
fn other_repositories_and_caches_are_not_part_of_the_source() {
    let repo = small();
    let before = repo.snapshot();
    repo.git(["worktree", "add", "-q", "--detach", "trees/one"]);
    repo.git(["clone", "-q", ".", "clones/two"]);
    repo.write("target/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n");
    repo.write("target/debug/leaf", "binary\n");
    let after = repo.snapshot();
    assert_eq!(before.difference(&after), paths(&[]));
    let around = after.look_at_left_out().unwrap();
    let is_there = |path: &str| around.has(path);
    assert!(is_there("clones/two/src/lib.rs") && is_there("clones/two/.git/HEAD"));
    assert!(!is_there("trees/one/src/lib.rs") && !is_there("target/debug/leaf"));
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
