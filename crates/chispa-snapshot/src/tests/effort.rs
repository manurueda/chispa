//! How much work it takes to name something, in processes and in files that are read. Those do not depend on how busy
//! the machine is.

use std::sync::atomic::Ordering;

use rustix::fs::CWD;

use super::*;
use crate::stat::Stat;

/// A repository with a hundred files, of which one is a manifest.
fn hundred() -> Repo {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\n");
    for number in 1..100 {
        repo.write(&format!("src/{}/{number}.rs", number % 7), &format!("// {number}\n"));
    }
    repo.commit();
    repo
}

fn worktree(repo: &Repo) -> Worktree {
    let mut worktree = repo.worktree();
    // Before 2.42, Git does not say where its own attributes are, and then we have to ask it each time.
    worktree.settings.attribute_files.get_or_insert_default();
    worktree
}

/// The processes that were started and the files that were read, since the last time that somebody asked.
fn effort(worktree: &Worktree) -> (usize, usize) {
    (worktree.git.started.swap(0, Ordering::Relaxed), worktree.read.swap(0, Ordering::Relaxed))
}

#[test]
fn only_what_changed_is_read() {
    let repo = hundred();
    let worktree = worktree(&repo);
    assert_eq!(effort(&worktree), (3, 0));
    worktree.snapshot().unwrap();
    assert_eq!(effort(&worktree), (0, 1), "the manifest");
    worktree.staged().unwrap();
    assert_eq!(effort(&worktree), (0, 1), "the manifest");
    repo.write("src/1/1.rs", "// edited\n");
    repo.write("src/1/new.rs", "// new\n");
    let snapshot = worktree.snapshot().unwrap();
    assert_eq!(effort(&worktree), (0, 3));
    snapshot.changed_since().unwrap();
    assert_eq!(effort(&worktree), (0, 0));
    snapshot.look_again().unwrap();
    assert_eq!(effort(&worktree), (0, 0), "not even the manifest");
}

#[test]
fn what_cargo_finds_by_another_name_is_read_once_more() {
    let repo = hundred();
    repo.write(".cargo/config.toml", "include = [\"../src/1/1.rs\"]\n");
    repo.link("src/link", "1/1.rs");
    let worktree = worktree(&repo);
    worktree.snapshot().unwrap();
    // The manifest, the configuration, the link, and what is included.
    assert_eq!(effort(&worktree), (3, 4));
}

#[test]
fn with_a_memory_nothing_is_read_twice() {
    let repo = hundred();
    repo.write(".gitattributes", "* text=auto\n*.png binary\n");
    repo.write("logo.png", "\0");
    repo.commit();
    let without = worktree(&repo);
    let remembering = || worktree(&repo).remembering(repo.beside("names"));
    let effort_of = |worktree: &Worktree| {
        effort(worktree);
        let name = worktree.snapshot().unwrap().id();
        let effort = effort(worktree);
        assert_eq!(name, without.snapshot().unwrap().id());
        effort
    };
    // Git may have changed the ends of the lines on the way, and it says of which files.
    assert_eq!(effort_of(&without), (1, 101));
    assert_eq!(effort_of(&without), (1, 101));
    assert_eq!(effort_of(&remembering()), (1, 101));
    assert_eq!(effort_of(&remembering()), (0, 1), "the manifest");
    repo.write("src/1/1.rs", "// edited\n");
    repo.write("src/1/new.rs", "// new\n");
    assert_eq!(effort_of(&remembering()), (0, 3));
    assert_eq!(effort_of(&remembering()), (0, 1));
    repo.git(["stash", "-q", "-u"]);
    // Whether somebody has to ask Git depends on how fast it was.
    assert_eq!(effort_of(&remembering()).1, 2, "one that Git wrote again");
    assert_eq!(effort_of(&remembering()), (0, 1));

    let staged = |worktree: &Worktree| {
        effort(worktree);
        (worktree.staged().unwrap().id(), effort(worktree).1)
    };
    repo.write(".gitattributes", "* text eol=crlf\n");
    // In the same instant, Git could not vouch for this one.
    Stat::at(CWD, repo.dir.join(".gitattributes").as_os_str().as_encoded_bytes()).unwrap().unwrap().settle();
    repo.git(["add", "-A"]);
    let (name, read) = staged(&without);
    assert_eq!(read, 102, "the picture is a text now");
    remembering().snapshot().unwrap();
    assert_eq!(staged(&remembering()), (name, 1));
}

/// Git's index says most of what there is to know, and the memory has only the rest.
#[test]
fn what_somebody_has_edited_is_read_once() {
    let repo = hundred();
    repo.write("src/1/1.rs", "// edited\n");
    Stat::at(CWD, repo.dir.join("src/1/1.rs").as_os_str().as_encoded_bytes()).unwrap().unwrap().settle();
    let worktree = worktree(&repo).remembering(repo.beside("names"));
    effort(&worktree);
    let look = || {
        worktree.snapshot().unwrap();
        effort(&worktree)
    };
    assert_eq!([(); 4].map(|()| look()), [(0, 2), (0, 1), (0, 1), (0, 1)]);
}

#[test]
fn a_memory_that_is_lost_or_wrong_only_costs_time() {
    let repo = hundred();
    repo.write("src/new.rs", "// new\n");
    let names = repo.beside("names");
    let name = repo.snapshot().id();
    let check = |expected: (usize, usize)| {
        let worktree = worktree(&repo).remembering(names.clone());
        effort(&worktree);
        assert_eq!(worktree.snapshot().unwrap().id(), name);
        assert_eq!(effort(&worktree), expected);
    };
    check((0, 2));
    check((0, 1));
    let mut text = fs::read(&names).unwrap();
    *text.last_mut().unwrap() ^= 1;
    fs::write(&names, text).unwrap();
    check((0, 2));
    check((0, 1));
    fs::remove_file(&names).unwrap();
    fs::create_dir(&names).unwrap();
    check((0, 2));
    check((0, 2));
    // It can be the memory of another repository, and there other files have the same paths.
    fs::remove_dir(&names).unwrap();
    let other = Repo::new();
    other.write("src/new.rs", "// old\n");
    other.worktree().remembering(names.clone()).snapshot().unwrap();
    check((0, 2));
}

#[test]
fn a_submodule_is_remembered_too() {
    let repo = super::staging::with_submodule();
    repo.write(".gitattributes", "* text=auto\n");
    repo.write("vendor/library/.gitattributes", "* text=auto\n");
    repo.write("vendor/library/new.rs", "new\n");
    let remembering = || worktree(&repo).remembering(repo.beside("names"));
    let first = remembering().snapshot().unwrap();
    let worktree = remembering();
    let second = worktree.snapshot().unwrap();
    assert_eq!((first.id(), repo.snapshot().id()), (second.id(), second.id()));
    // Three to find the submodule, and none to ask which files Git changes.
    assert_eq!(effort(&worktree), (6, 0));
}
