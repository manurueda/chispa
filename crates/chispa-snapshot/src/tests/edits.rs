//! Somebody types while something else runs.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use super::random::{Dice, rounds};
use super::*;
use crate::content::{Format, Oid};

const FILES: [&str; 6] = ["src/lib.rs", "src/a/one.rs", "src/a/two.rs", "src/b/three.rs", "README.md", "Cargo.lock"];

fn small() -> Repo {
    let repo = Repo::new();
    for path in FILES {
        repo.write(path, "0000\n");
    }
    repo.write(".gitignore", "Cargo.lock\n*.tmp\n");
    repo.commit();
    repo
}

/// Changes a file in one of the ways that editors and tools do, some of which try to hide it. It always has the
/// same length.
fn edit(repo: &Repo, dice: &mut Dice, path: &str, number: usize) {
    let whole = repo.dir.join(path);
    let content = format!("{:04}\n", number % 10_000);
    let time = fs::metadata(&whole).unwrap().modified().unwrap();
    let keep_time = |file: &fs::File| file.set_modified(time).unwrap();
    match dice.roll(5) {
        0 => fs::write(whole, content).unwrap(),
        1 => {
            // In its place, and then with the time that it had.
            let mut file = fs::File::options().write(true).open(whole).unwrap();
            file.write_all(content.as_bytes()).unwrap();
            keep_time(&file);
        }
        2 => {
            // A new file takes its place, as most editors do.
            let new = whole.with_extension("tmp");
            fs::write(&new, content).unwrap();
            fs::rename(new, whole).unwrap();
        }
        3 => {
            let new = whole.with_extension("tmp");
            fs::write(&new, content).unwrap();
            keep_time(&fs::File::options().write(true).open(&new).unwrap());
            fs::rename(new, whole).unwrap();
        }
        _ => {
            // It goes away, and the new one may get its number.
            fs::remove_file(&whole).unwrap();
            fs::write(&whole, content).unwrap();
            keep_time(&fs::File::options().write(true).open(whole).unwrap());
        }
    }
}

#[test]
fn an_edit_is_always_noticed() {
    let (repo, mut dice) = (small(), Dice(7));
    let worktree = repo.worktree();
    let mut snapshot = worktree.snapshot().unwrap();
    for number in 1..=rounds(3000) {
        assert_eq!(snapshot.changed_since().unwrap(), paths(&[]), "edit {number}");
        let path = dice.pick(&FILES);
        edit(&repo, &mut dice, path, number);
        if dice.once_in(2) {
            // And back to what it said. Whoever read it in between has seen something else.
            edit(&repo, &mut dice, path, number - 1);
        }
        assert_eq!(snapshot.changed_since().unwrap(), paths(&[path]), "edit {number}");
        snapshot = worktree.snapshot().unwrap();
    }
}

#[test]
fn whatever_runs_has_read_the_snapshot_or_we_know_that_it_has_not() {
    let repo = small();
    let worktree = repo.worktree();
    let is_over = AtomicBool::new(false);
    let (mut same, mut moved) = (0, 0);
    thread::scope(|scope| {
        scope.spawn(|| {
            let mut dice = Dice(11);
            for number in 0.. {
                if is_over.load(Ordering::Relaxed) {
                    break;
                }
                let path = dice.pick(&FILES);
                edit(&repo, &mut dice, path, number);
                thread::sleep(Duration::from_micros(dice.pick(&[&0, &100, &1000, &5000]).to_owned()));
            }
        });
        for _ in 0..rounds(3000) {
            let snapshot = match worktree.snapshot() {
                Ok(snapshot) => snapshot,
                Err(error) => panic!("{error}"),
            };
            // Something that takes its time to read everything.
            let read: BTreeMap<_, _> =
                FILES.iter().filter_map(|it| Some((*it, fs::read(repo.dir.join(it)).ok()?))).collect();
            if snapshot.changed_since().unwrap().is_empty() {
                let expected = FILES.iter().filter_map(|it| Some((*it, snapshot.content(it)?)));
                let read = read.iter().map(|(path, content)| (*path, Format::Sha1.name_bytes(content)));
                assert_eq!(read.collect::<Vec<(_, Oid)>>(), {
                    let mut expected: Vec<_> = expected.collect();
                    expected.sort_unstable();
                    expected
                });
                same += 1;
            } else {
                moved += 1;
            }
        }
        is_over.store(true, Ordering::Relaxed);
    });
    assert!(same > 0 && moved > 0, "{same} times the same and {moved} times not");
}

#[test]
fn everything_that_can_happen_to_a_file_is_noticed() {
    let repo = small();
    repo.link("link", "README.md");
    let check = |change: &dyn Fn(), expected: &[&str]| {
        let snapshot = repo.snapshot();
        change();
        assert_eq!(snapshot.changed_since().unwrap(), paths(expected));
    };
    check(&|| repo.write("src/new.rs", ""), &["src/new.rs"]);
    check(&|| repo.write("src/new.tmp", "ignored"), &[]);
    check(&|| repo.remove("src/new.rs"), &["src/new.rs"]);
    check(&|| repo.mode("README.md", 0o755), &["README.md"]);
    check(&|| repo.remove("Cargo.lock"), &["Cargo.lock"]);
    check(
        &|| fs::rename(repo.dir.join("src/a"), repo.dir.join("src/c")).unwrap(),
        &["src/a/one.rs", "src/a/two.rs", "src/c/one.rs", "src/c/two.rs"],
    );
    let again = || {
        repo.remove("link");
        repo.link("link", "README.md");
    };
    check(&again, &["link"]);
    // An ignore file changes what counts.
    check(&|| repo.write("src/.gitignore", "/b\n"), &["src/.gitignore"]);
    check(&|| repo.write("src/.gitignore", "!*.tmp\n"), &["src/.gitignore", "src/new.tmp"]);
    // Of a commit nobody has stats, so its names are compared.
    let staged = repo.staged();
    assert_eq!(staged.changed_since().unwrap(), staged.difference(&repo.snapshot()));
    repo.commit();
    let staged = repo.staged();
    repo.write("README.md", "0000\n");
    assert_eq!(staged.changed_since().unwrap(), paths(&[]));
}

/// Where the clock of files moves in steps, two edits can have the same time, so the first one has to wait.
#[test]
fn an_edit_right_after_a_snapshot_is_noticed() {
    let repo = small();
    let worktree = repo.worktree();
    for number in 1000..1200 {
        repo.write("src/lib.rs", &format!("{number}\n"));
        let snapshot = worktree.snapshot().unwrap();
        repo.write("src/lib.rs", &format!("{}\n", number + 1000));
        assert_eq!(snapshot.changed_since().unwrap(), paths(&["src/lib.rs"]), "{number}");
    }
}
