//! What a name depends on, and what it does not.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, SystemTime};

use super::staging::with_submodule;
use super::*;
use crate::ignored::{MOST, Size};
use crate::{LeftOut, Shadow};

fn small() -> Repo {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[package]\nname = \"leaf\"\n");
    repo.write("src/lib.rs", "pub fn one() -> u8 { 1 }\n");
    repo.write("src/parser/mod.rs", "// parser\n");
    repo.write("run.sh", "#!/bin/sh\n");
    repo.mode("run.sh", 0o755);
    repo.link("latest", "src/lib.rs");
    repo
}

/// With another name nobody finds what they have confirmed, and everything is confirmed again after an update. Whoever
/// has to change it says so in the changelog.
#[test]
fn it_is_the_same_in_every_version() {
    let name = "39453424383054c7bb6e28833ea0f16557066a24a5a2bc928cbb0ff58ce9127c";
    assert_eq!(small().snapshot().id().to_string(), name);
}

#[test]
fn it_does_not_matter_what_git_knows_about_the_files() {
    let repo = small();
    let untracked = repo.snapshot();
    repo.git(["add", "-A"]);
    let staged = repo.snapshot();
    repo.commit();
    let committed = repo.snapshot();
    assert_eq!(untracked.id(), staged.id());
    assert_eq!(untracked.id(), committed.id());
    assert_eq!(untracked.difference(&committed), paths(&[]));
}

#[test]
fn another_worktree_and_another_clone_have_the_same_name() {
    let repo = small();
    repo.commit();
    let here = repo.snapshot().id();
    let (tree, clone) = (repo.beside("tree"), repo.beside("clone"));
    repo.git(["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
    repo.git(["clone", "-q", ".", clone.to_str().unwrap()]);
    assert_eq!(repo.worktree_at(&tree).snapshot().unwrap().id(), here);
    assert_eq!(repo.worktree_at(&clone).snapshot().unwrap().id(), here);

    let moved = repo.beside("moved");
    repo.git(["worktree", "move", tree.to_str().unwrap(), moved.to_str().unwrap()]);
    assert_eq!(repo.worktree_at(&moved).snapshot().unwrap().id(), here);
    fs::rename(&clone, &tree).unwrap();
    assert_eq!(repo.worktree_at(&tree).snapshot().unwrap().id(), here);
}

#[test]
fn everything_that_a_compiler_could_see_changes_the_name() {
    let repo = small();
    repo.commit();
    let mut names = vec![repo.snapshot()];
    let mut change = |what: &str, change: &dyn Fn(), expected: &[&str]| {
        change();
        let now = repo.snapshot();
        assert!(names.iter().all(|before| before.id() != now.id()), "{what} does not change the name");
        assert_eq!(names.last().unwrap().difference(&now), paths(expected), "{what}");
        names.push(now);
    };
    change("a byte", &|| repo.write("src/lib.rs", "pub fn one() -> u8 { 2 }\n"), &["src/lib.rs"]);
    change("the executable bit", &|| repo.mode("run.sh", 0o644), &["run.sh"]);
    change("a new file", &|| repo.write("src/parser.rs", ""), &["src/parser.rs"]);
    change("a deleted file", &|| repo.remove("src/parser/mod.rs"), &["src/parser/mod.rs"]);
    let rename = || fs::rename(repo.dir.join("src/parser.rs"), repo.dir.join("src/scanner.rs")).unwrap();
    change("a path", &rename, &["src/parser.rs", "src/scanner.rs"]);
    let relink = || {
        repo.remove("latest");
        repo.link("latest", "src/scanner.rs");
    };
    change("where a link points", &relink, &["latest"]);
    let unlink = || {
        repo.remove("latest");
        repo.write("latest", "src/scanner.rs");
    };
    change("a file with the text of a link", &unlink, &["latest"]);
}

#[test]
fn what_nobody_could_see_does_not() {
    let repo = small();
    repo.write(".gitignore", "target\n*.log\n");
    repo.commit();
    let before = repo.snapshot().id();
    repo.write("target/debug/leaf", "binary");
    repo.write("src/noise.log", "ignored");
    fs::create_dir(repo.dir.join("empty")).unwrap();
    repo.mode("src/lib.rs", 0o600);
    let old = fs::File::options().write(true).open(repo.dir.join("src/lib.rs")).unwrap();
    old.set_modified(std::time::UNIX_EPOCH).unwrap();
    repo.git(["commit", "-q", "--allow-empty", "-m", "another commit"]);
    assert_eq!(repo.snapshot().id(), before);
}

#[test]
fn it_works_from_any_directory_and_says_where_the_top_is() {
    let repo = small();
    let inside = repo.worktree_at(&repo.dir.join("src/parser"));
    assert_eq!(inside.root(), repo.dir);
    assert_eq!(inside.snapshot().unwrap().id(), repo.snapshot().id());
}

#[test]
fn a_name_never_depends_on_how_a_path_is_written() {
    let repo = Repo::new();
    for name in ["a b", "-n", "new\nline", "quo\"te", "back\\slash", "tab\t", "ünïcode", "$(x)", "a", "a-b", "a.b"] {
        repo.write(name, name);
    }
    repo.write("a.d/b", "between a.b and ab");
    let untracked = repo.snapshot();
    repo.commit();
    assert_eq!(repo.snapshot().id(), untracked.id());
    assert_eq!(repo.staged().id(), untracked.id());
}

#[test]
fn two_files_cannot_pass_for_one() {
    let (one, two) = (Repo::new(), Repo::new());
    one.write("ab", "c");
    two.write("a", "bc");
    assert_ne!(one.snapshot().id(), two.snapshot().id());
    assert_ne!(Repo::new().snapshot().id(), one.snapshot().id());
}

/// Most Macs do not mind capital letters, and then Cargo finds its files with any name that is the same to them.
#[test]
fn what_cargo_obeys_counts_however_its_name_is_written() {
    let repo = Repo::new();
    repo.write(".gitignore", "/.cargo\n/.Cargo\n/cargo.lock\n/RUST-TOOLCHAIN.toml\n");
    repo.write("cargo.toml", "[workspace]\n");
    repo.write("Target/debug/leaf", "");
    let all = [".Cargo/Config.toml", ".Cargo/more.TOML", "RUST-TOOLCHAIN.toml", "cargo.lock"];
    let before = repo.snapshot();
    assert_eq!(before.names().map(|it| it.0).collect::<Vec<_>>(), paths(&[".gitignore", "cargo.toml"]));
    all.iter().for_each(|it| repo.write(it, ""));
    assert_eq!(before.difference(&repo.snapshot()), paths(&all));
}

#[test]
fn the_lock_file_counts_even_if_ignored_and_other_ignored_files_do_not() {
    let repo = small();
    repo.write(".gitignore", "Cargo.lock\n.env*\ntarget\n");
    repo.write("tools/gen/Cargo.toml", "[workspace]\n");
    repo.commit();
    let without = repo.snapshot();
    repo.write("Cargo.lock", "version = 4\n");
    let with = repo.snapshot();
    assert_eq!(without.difference(&with), paths(&["Cargo.lock"]));
    repo.write("tools/gen/Cargo.lock", "version = 4\n");
    assert_eq!(with.difference(&repo.snapshot()), paths(&["tools/gen/Cargo.lock"]));

    let before = repo.snapshot().id();
    repo.write(".env", "TOKEN=secret\n");
    repo.write("src/.env.local", "TOKEN=secret\n");
    repo.write("target/.env", "not a source\n");
    assert_eq!(repo.snapshot().id(), before);
}

#[test]
fn what_git_ignores_has_a_name_of_its_own() {
    let around = |repo: &Repo| repo.snapshot().look_at_left_out().unwrap().name_without(&BTreeSet::new());
    let [one, two] = [(); 2].map(|()| {
        let repo = small();
        repo.write(".gitignore", ".env\n/data\n/target\n.DS_Store\n");
        repo.commit();
        repo.write("target/debug/leaf", "binary");
        repo.write(".DS_Store", "noise");
        repo
    });
    assert_eq!(around(&one), None);
    let mut names = vec![None];
    let changes: [(&str, &str); 5] =
        [(".env", "PORT=1"), (".env", "PORT=2"), ("data/a", "bc"), ("data/ab", "c"), ("src/.env", "PORT=1")];
    for (path, text) in changes {
        one.write(path, text);
        assert!(!names.contains(&around(&one)), "{path} {text}");
        names.push(around(&one));
        two.write(path, text);
        assert_eq!(around(&two), around(&one), "the same in another worktree, at another time");
    }
    fs::remove_file(one.dir.join("data/ab")).unwrap();
    assert!(!names.contains(&around(&one)));
    one.write("target/debug/leaf", "another binary");
    let now = around(&one);
    one.write(".DS_Store", "more noise");
    assert_eq!(around(&one), now);
}

#[test]
fn what_git_ignores_can_be_told_apart() {
    let repo = small();
    repo.write(".gitignore", "/data\n");
    repo.write("data/a", "1");
    repo.write("data/b", "1");
    let look = || repo.snapshot().look_at_left_out().unwrap();
    let (before, some) = (look(), |paths: &[&str]| paths.iter().map(|it| (*it).to_owned()).collect::<BTreeSet<_>>());
    assert_eq!(look().changed_since(&before), some(&[]));
    repo.write("data/a", "2");
    repo.write("data/\u{e9}", "new");
    repo.write("data/b", "1");
    let changed = look().changed_since(&before);
    assert_eq!(changed, some(&["data/a", r"data/\xc3\xa9"]), "the other one is new, with the same in it");
    assert_eq!(look().name_without(&changed), before.name_without(&some(&["data/a"])));
    assert_eq!(look().name_without(&some(&["data/a", "data/b", r"data/\xc3\xa9"])), None);
    fs::remove_file(repo.dir.join("data/b")).unwrap();
    assert!(look().changed_since(&before).contains("data/b"));
}

/// What is not as it was around the files, for whoever looks before and after this.
fn changed(repo: &Repo, what: impl FnOnce()) -> Vec<String> {
    changed_up_to(repo, MOST, what)
}

fn changed_up_to(repo: &Repo, most: Size, what: impl FnOnce()) -> Vec<String> {
    let look = || repo.snapshot().look_at_left_out_up_to(most).unwrap();
    let name = |it: &LeftOut| it.name_without(&BTreeSet::new());
    let before = look();
    what();
    let now = look();
    let changed: Vec<_> = now.changed_since(&before).into_iter().collect();
    assert_eq!(name(&now) == name(&before), changed.is_empty(), "{changed:?}");
    changed
}

/// Somebody has the data once on the disk, and a link to it in a folder of each worktree.
#[test]
fn what_changes_behind_a_link_is_seen_however_much_there_is() {
    let repo = small();
    repo.write(".gitignore", "/data\n");
    repo.write("../shared/one", "1");
    repo.write("../shared/deep/down/two", "2");
    repo.write("data/own", "own\n");
    repo.link("data/one", "../../shared/one");
    repo.link("data/all", "../../shared");
    repo.link("data/broken", "nowhere");
    assert_eq!(changed(&repo, || ()), [""; 0]);
    assert_eq!(changed(&repo, || repo.write("../shared/one", "2")), ["data/all/one", "data/one"]);
    assert_eq!(changed(&repo, || repo.write("../shared/deep/down/two", "3")), ["data/all/deep/down/two"]);
    // Nobody reads so many, and then size and time have to do.
    (0..1001).for_each(|it| repo.write(&format!("data/many/{it}"), ""));
    assert_eq!(changed(&repo, || ()), [""; 0]);
    assert_eq!(changed(&repo, || repo.write("../shared/one", "three")), ["data/all/one", "data/one"]);
    assert_eq!(changed(&repo, || repo.write("../shared/two", "")), ["data/all/two"]);
}

/// Somebody has cloned there what the tests need. Git says at most that it is there, and never what is in it.
#[test]
fn what_changes_in_another_repository_inside_of_this_one_is_seen() {
    let repo = small();
    repo.write(".gitignore", "/data\n");
    let places = ["data/theirs", "vendor/theirs", "../shared/theirs"];
    for place in places {
        repo.write(&format!("{place}/words"), "hello");
        repo.git(["init", "-q", place]);
    }
    repo.link("data/shared", "../../shared");
    let id = repo.snapshot().id();
    for place in places {
        let name = place.replace("..", "data");
        let write = || repo.write(&format!("{place}/words"), "later");
        assert_eq!(changed(&repo, write), [format!("{name}/words")]);
        let another_branch = || _ = repo.git_in(&repo.dir.join(place), ["symbolic-ref", "HEAD", "refs/heads/other"]);
        assert_eq!(changed(&repo, another_branch), [format!("{name}/.git/HEAD")]);
    }
    assert_eq!(repo.snapshot().id(), id);
    assert!(!repo.snapshot().look_at_left_out().unwrap().has_more());
}

/// Agents have theirs there, and write in them all the time.
#[test]
fn another_worktree_inside_of_this_one_does_not_count() {
    let repo = small();
    repo.write(".gitignore", "/data\n");
    repo.commit();
    for place in ["data/tree", "tree"] {
        repo.git(["worktree", "add", "-q", "--detach", place]);
        assert_eq!(changed(&repo, || repo.write(&format!("{place}/src/lib.rs"), "later")), [""; 0], "{place}");
    }
}

/// Git leaves it there, and its repository is in the one of this worktree.
#[test]
fn a_submodule_that_the_branch_does_not_have_any_more_counts_as_another_repository() {
    let repo = with_submodule();
    repo.git(["rm", "-q", "-f", "--cached", "vendor/library"]);
    assert_eq!(changed(&repo, || repo.write("vendor/library/lib.rs", "later\n")), ["vendor/library/lib.rs"]);
}

/// Somebody downloads a program and may not execute it, or a program says that others can read its key. They mend that
/// and ask again.
#[test]
fn who_may_do_what_with_a_file_counts_too() {
    let repo = small();
    repo.write(".gitignore", "/data\n");
    repo.write("key", "secret\n");
    ["data/tool", "../shared/tool"].iter().for_each(|it| repo.write(it, "#!/bin/sh\n"));
    ["key", "data/tool", "../shared/tool"].iter().for_each(|it| repo.mode(it, 0o644));
    repo.link("data/shared", "../../shared/tool");
    let id = repo.snapshot().id();
    let mode = |path: &str, mode| changed(&repo, || repo.mode(path, mode));
    assert_eq!(mode("data/tool", 0o755), ["data/tool"]);
    assert_eq!(mode("../shared/tool", 0o755), ["data/shared"]);
    assert_eq!(mode("key", 0o600), ["key"]);
    assert_eq!(mode("key", 0o400), ["key"]);
    // Nobody reads so many, and then size and time have to do.
    (0..1001).for_each(|it| repo.write(&format!("data/many/{it}"), ""));
    assert_eq!(mode("data/tool", 0o700), ["data/tool"]);
    assert_eq!(mode("../shared/tool", 0o700), ["data/shared"]);
    // Git does not know it, so it is not in the name of the source.
    assert_eq!(repo.snapshot().id(), id);
    assert_eq!(mode("key", 0o664), ["key"]);
    assert_eq!(mode("key", 0o644), [""; 0], "it only depends on who has made the worktree");
}

/// Some links lead back to where somebody has come from.
#[test]
fn nobody_goes_round_in_circles_behind_the_links() {
    let repo = small();
    repo.write(".gitignore", "/data\n");
    ["../shared/a/file", "../shared/b/file", "../shared/c", "data/own"].iter().for_each(|it| repo.write(it, "1"));
    repo.link("data/a", "../../shared/a");
    repo.link("../shared/a/itself", ".");
    repo.link("../shared/a/next", "../b");
    repo.link("../shared/b/back", "../a");
    assert_eq!(changed(&repo, || ()), [""; 0]);
    assert_eq!(changed(&repo, || repo.write("../shared/b/file", "2")), ["data/a/next/file"]);
    repo.link("../shared/b/up", "..");
    assert!(changed(&repo, || repo.write("../shared/c", "2")).contains(&"data/a/next/up/c".into()));
    assert!(!repo.snapshot().look_at_left_out().unwrap().has_more());
}

/// What is there has a place of its own, and what Cargo builds is something else each time.
#[test]
fn a_link_that_stays_in_the_worktree_says_only_where_it_leads() {
    let [one, two] = [(); 2].map(|()| {
        let repo = small();
        repo.write(".gitignore", "/target\n/bin\n/data\n/programs\n");
        repo.write("target/debug/leaf", "one");
        repo.write("data/own", "own\n");
        repo.link("bin", "target/debug");
        repo.link("programs", repo.dir.join("target/debug").to_str().unwrap());
        repo.link("data/leaf", "../target/debug/leaf");
        repo
    });
    assert_eq!(changed(&one, || one.write("target/debug/leaf", "another")), [""; 0]);
    let [one, two] = [one, two].map(|it| (it.snapshot().look_at_left_out().unwrap(), it));
    assert_eq!(one.0.name_without(&BTreeSet::new()), two.0.name_without(&BTreeSet::new()));
    let elsewhere = || {
        two.1.remove("bin");
        two.1.link("bin", "target/release");
    };
    assert_eq!(changed(&two.1, elsewhere), ["bin"]);
}

/// A program of a few gigabytes has no place in the copy, and somebody makes another one in the same place.
#[test]
fn what_is_too_large_for_the_copy_counts_file_by_file() {
    let repo = small();
    repo.write(".gitignore", "/data\n/more\n");
    repo.write("data/deep/down/large", &"x".repeat(5000));
    repo.write("more/file", "1");
    let most = Size { files: 20, bytes: 1000 };
    let write = || repo.write("data/deep/down/large", &"y".repeat(5000));
    assert_eq!(changed_up_to(&repo, most, write), ["data/deep/down/large"]);
    assert_eq!(changed_up_to(&repo, most, || repo.write("more/file", "2")), ["more/file"]);
    assert!(!repo.snapshot().look_at_left_out_up_to(most).unwrap().has_more());
}

/// Then the same name does not say that everything is as it was.
#[test]
fn it_says_whether_there_is_more_than_somebody_looks_at() {
    let repo = small();
    repo.write(".gitignore", "/data\n/link\n");
    repo.write("data/own", "own\n");
    let theirs = repo.beside("theirs");
    fs::create_dir(&theirs).unwrap();
    repo.git_in(&theirs, ["init", "-q"]);
    (0..15).for_each(|it| repo.write(&format!("../shared/{it}/file"), ""));
    let has_more = |files| repo.snapshot().look_at_left_out_up_to(Size { files, ..MOST }).unwrap().has_more();
    assert!(!has_more(20));
    let beside = |it: &str| repo.beside(it).to_str().unwrap().to_owned();
    // The work of somebody else, and the folder where this worktree is, with whatever there is next to it.
    for (to, expected) in [(beside("theirs"), true), (beside(""), true), (beside("shared"), false)] {
        for link in ["link", "data/link"] {
            repo.link(link, &to);
            assert_eq!(has_more(20), expected, "{link} to {to}");
            assert!(has_more(10), "{link} to {to}");
            repo.remove(link);
        }
    }
    (0..15).for_each(|it| repo.write(&format!("data/{it}"), ""));
    assert!(has_more(10) && !has_more(20));
}

/// With `members = ["crates/*"]` it is a crate without a manifest, and Cargo builds nothing.
#[test]
fn a_folder_with_nothing_in_it_does_not_come_or_go_unseen() {
    let repo = small();
    let id = repo.snapshot().id();
    let new = repo.dir.join("crates/new");
    assert_eq!(changed(&repo, || fs::create_dir_all(&new).unwrap()), ["crates/new"]);
    assert_eq!(repo.snapshot().id(), id);
    assert_eq!(changed(&repo, || ()), [""; 0]);
    assert_eq!(changed(&repo, || fs::remove_dir(&new).unwrap()), ["crates", "crates/new"]);
    assert_eq!(changed(&repo, || fs::create_dir(repo.dir.join(".idea")).unwrap()), [""; 0]);
}

/// What these files say decides what belongs to the source. Whoever went on without them would give it another name.
#[test]
fn what_we_cannot_look_at_now_is_an_error_and_no_other_name() {
    for path in ["src/.gitignore", "src/parser/.git"] {
        let repo = small();
        repo.close(path);
        let said = repo.worktree().snapshot().map(|it| it.id()).unwrap_err().to_string();
        assert!(said.contains(repo.dir.join("src").to_str().unwrap()), "{path}: {said}");
    }
}

/// If it cannot open a file with attributes, Git says so and ends well.
#[test]
fn what_git_cannot_look_at_now_is_an_error_too() {
    const WARNING: &str = "warning: unable to access '.gitattributes': Too many open files in system";
    let mut repo = small();
    repo.write(".gitattributes", "*.rs text\n");
    repo.commit();
    let id = repo.snapshot().id();
    let path = std::env::var("PATH").unwrap();
    repo.set("PATH", Path::new(&format!("{}:{path}", repo.beside("bin").display())));
    let look = |also: &str| {
        let real = "PATH=${PATH#*:}\nexport PATH\ngit \"$@\" || exit";
        repo.program("../bin/git", &format!("#!/bin/sh\n{real}\ncase \"$*\" in ls-files*) {also};; esac\n"));
        repo.worktree().snapshot().map(|it| it.id()).map_err(|error| error.to_string())
    };
    assert_eq!(look(":").unwrap(), id);
    assert_eq!(look(&format!("echo \"{WARNING}\" >&2")).unwrap_err(), WARNING);
}

#[test]
fn one_look_tells_what_has_changed_and_how_all_is_that_git_ignores() {
    let repo = small();
    repo.write(".gitignore", "/data\n*.log\n");
    repo.write("data/a", "1");
    let taken = [repo.snapshot(), repo.worktree().staged().unwrap()];
    let same = |snapshot: &Snapshot| {
        let (moved, left_out) = snapshot.look_again().unwrap();
        assert_eq!(moved, snapshot.changed_since().unwrap());
        assert_eq!(left_out.changed_since(&repo.snapshot().look_at_left_out().unwrap()), BTreeSet::new());
        (moved, ["data/b", "test.log", "empty"].map(|it| left_out.has(it)))
    };
    assert_eq!(same(&taken[0]), (paths(&[]), [false; 3]));
    repo.write("data/b", "new");
    repo.write("test.log", "new");
    repo.write("src/new.rs", "new\n");
    fs::create_dir(repo.dir.join("empty")).unwrap();
    for snapshot in &taken {
        let (moved, has_new) = same(snapshot);
        assert!(moved.contains(&"src/new.rs".into()) && !moved.contains(&"data/b".into()), "{moved:?}");
        assert_eq!(has_new, [true; 3]);
    }
}

#[test]
fn a_directory_without_a_repository_is_an_error() {
    let place = Repo::outside_git();
    let nowhere = Worktree::find_with(&place.asked([]), &place.dir);
    assert!(nowhere.unwrap_err().to_string().contains("not a git repository"));
    let repo = Repo::new();
    let inside_git = Worktree::find_with(&repo.asked([]), &repo.dir.join(".git"));
    assert!(inside_git.unwrap_err().to_string().contains("work tree"));
    assert!(Worktree::find_with(&repo.asked([]), Path::new("/nowhere/at/all")).is_err());
}

#[test]
fn every_worktree_of_a_repository_says_which_one_it_is() {
    let repo = Repo::new();
    repo.write("src/lib.rs", "one\n");
    repo.commit();
    let linked = repo.beside("linked");
    repo.git(["worktree", "add", "-q", linked.to_str().unwrap()]);
    assert_eq!(repo.worktree().repository(), repo.dir.join(".git"));
    assert_eq!(repo.worktree_at(&linked).repository(), repo.dir.join(".git"));
    assert_eq!(repo.worktree_at(&linked).root(), linked);
    let hook = [("GIT_DIR", &*repo.dir.join(".git/worktrees/linked"))];
    assert_eq!(Worktree::find_with(&repo.asked(hook), &linked).unwrap().repository(), repo.dir.join(".git"));
}

#[test]
fn it_says_what_may_be_older_than_it_is_here() {
    let repo = Repo::new();
    repo.write("src/moved.rs", "moved\n");
    repo.write("src/usual.rs", "usual\n");
    assert_eq!(repo.snapshot().older().count(), 0);
    thread::sleep(Duration::from_millis(20));
    fs::rename(repo.dir.join("src/moved.rs"), repo.dir.join("src/lib.rs")).unwrap();
    repo.link("src/link.rs", "usual.rs");
    assert_eq!(repo.snapshot().older().collect::<Vec<_>>(), paths(&["src/lib.rs", "src/link.rs"]));
}

#[test]
fn what_git_ignores_may_be_older_too() {
    let repo = Repo::new();
    repo.write(".gitignore", "/data\n/linked\n.env\n.DS_Store\n");
    for file in ["data/usual", "folder/deep/one", "one", "two", "../shared/three"] {
        repo.write(file, file);
    }
    repo.link("data/link", "usual");
    repo.link("linked", "../shared");
    let older = || repo.snapshot().older_ignored().unwrap();
    assert_eq!(older(), paths(&["data/link", "linked/three", "linked"]), "they can lead to something from any time");
    thread::sleep(Duration::from_millis(20));
    for (from, to) in [("folder", "data/moved"), ("one", ".env"), ("two", ".DS_Store")] {
        fs::rename(repo.dir.join(from), repo.dir.join(to)).unwrap();
    }
    assert_eq!(older(), paths(&[".env", "data/link", "data/moved/deep/one", "linked/three", "linked"]));
    // Somebody moves a clone to here.
    for (name, words) in [("clone", "clone/words"), ("second", "second/words")] {
        let clone = Repo::new();
        clone.write("words", "from before\n");
        thread::sleep(Duration::from_millis(20));
        fs::rename(&clone.dir, repo.dir.join(name)).unwrap();
        assert!(older().contains(&words.into()), "Git says nothing of what is in there");
    }
    assert!(older().contains(&"clone/words".into()));
    assert_eq!(repo.snapshot().older().count(), 0, "none of them is a source");
}

#[test]
fn what_is_in_a_directory_that_somebody_moved_may_be_older_too() {
    let repo = Repo::new();
    for file in ["copy/deep/one.rs", "copy/two.rs", "other/three.rs", "four.rs"] {
        repo.write(file, file);
    }
    assert_eq!(repo.snapshot().older().count(), 0);
    thread::sleep(Duration::from_millis(20));
    fs::rename(repo.dir.join("copy"), repo.dir.join("src")).unwrap();
    assert_eq!(repo.snapshot().older().collect::<Vec<_>>(), paths(&["src/deep/one.rs", "src/two.rs"]));
}

#[test]
fn it_says_what_was_modified_after_a_moment() {
    let repo = Repo::new();
    repo.write("src/old.rs", "old\n");
    repo.write("src/moved.rs", "moved\n");
    repo.write("src/gone.rs", "gone\n");
    repo.write(".gitignore", "*.log\n");
    repo.commit();
    thread::sleep(Duration::from_millis(20));
    let moment = SystemTime::now();
    assert_eq!(repo.snapshot().changed_after(moment), paths(&[]));
    thread::sleep(Duration::from_millis(20));
    repo.write("src/new.rs", "new\n");
    repo.write("ignored.log", "log\n");
    repo.remove("src/gone.rs");
    // It has the old time, and yet nobody had seen it here.
    fs::rename(repo.dir.join("src/moved.rs"), repo.dir.join("src/lib.rs")).unwrap();
    assert_eq!(repo.snapshot().changed_after(moment), paths(&["src/lib.rs", "src/new.rs"]));
    // Of what is only in the index, nobody knows when it changed.
    repo.git(["add", "-A"]);
    repo.write("src/old.rs", "newer\n");
    assert_eq!(repo.staged().changed_after(moment), paths(&["src/lib.rs", "src/new.rs", "src/old.rs"]));
}

/// A Mac finds a file however its accents are written, and many programs write them in two parts. Git always
/// writes them in one.
#[test]
#[cfg(target_os = "macos")]
fn accents_are_written_as_git_does() {
    let repo = Repo::new();
    let in_two_parts = "cancio\u{301}n/an\u{303}o.rs";
    repo.write(in_two_parts, "one\n");
    repo.write("cancio\u{301}n/.gitignore", "\u{f1}.log\n");
    repo.write("cancio\u{301}n/n\u{303}.log", "ignored\n");
    let untracked = repo.snapshot();
    assert!(untracked.content("canci\u{f3}n/a\u{f1}o.rs").is_some() && untracked.files.len() == 2);
    repo.commit();
    let committed = repo.snapshot();
    assert_eq!(committed.difference(&repo.staged()), paths(&[]));
    assert_eq!(committed.id(), untracked.id());
    repo.write(in_two_parts, "two\n");
    assert_eq!(committed.changed_since().unwrap(), paths(&["canci\u{f3}n/a\u{f1}o.rs"]));
}

#[test]
fn a_path_that_is_not_text_is_a_path() {
    let repo = small();
    repo.commit();
    let before = repo.staged();
    let path = OsStr::from_bytes(b"src/caf\xe9.rs");
    let content = repo.git(["rev-parse", "HEAD:src/lib.rs"]);
    let entry = [format!("100644,{content},").as_bytes(), path.as_bytes()].concat();
    let command =
        ["update-index", "--add", "--cacheinfo"].map(OsStr::new).into_iter().chain([OsStr::from_bytes(&entry)]);
    repo.asked([]).ask(&repo.dir, command).unwrap();
    let staged = repo.staged();
    assert_eq!(before.difference(&staged), [PathBuf::from(path)]);
    // Not every disk can have such a file.
    if fs::copy(repo.dir.join("src/lib.rs"), repo.dir.join(path)).is_ok() {
        assert_eq!(repo.snapshot().id(), staged.id());
    } else {
        assert_eq!(repo.snapshot().id(), before.id());
    }
}

#[test]
fn a_repository_with_longer_names_for_contents_is_the_same_to_us() {
    let repo = Repo::with_format("sha256");
    repo.write("Cargo.toml", "[workspace]\n");
    repo.write("src/lib.rs", "one\n");
    repo.link("latest", "src/lib.rs");
    let untracked = repo.snapshot();
    repo.commit();
    let worktree = repo.worktree();
    let (snapshot, staged) = (worktree.snapshot().unwrap(), worktree.staged().unwrap());
    assert_eq!((snapshot.id(), staged.id()), (untracked.id(), untracked.id()));
    assert_eq!(worktree.read.load(Ordering::Relaxed), 4, "the manifest and the link, twice");
    repo.write("src/lib.rs", "two\n");
    assert_eq!(snapshot.changed_since().unwrap(), paths(&["src/lib.rs"]));
    // Only Git has the first one now.
    let mut copy = Shadow::open(&repo.beside("copies"), &worktree).unwrap();
    copy.update(&snapshot).unwrap();
    assert_eq!(fs::read_to_string(copy.root().join("src/lib.rs")).unwrap(), "one\n");
}
