//! Files that are not what they seem. Whatever is there, looking ends, and nothing outside is touched.

use std::fmt::Debug;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use super::staging::with_submodule;
use super::*;
use crate::{Environment, Key, Shadow};

/// Makes a pipe. Whoever opens it to read waits until somebody writes, and nobody does.
fn pipe(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
}

/// Fails if something never ends.
#[track_caller]
fn ends<T: Debug + Send + 'static>(what: impl FnOnce() -> T + Send + 'static) -> T {
    let (say, hear) = channel();
    thread::spawn(move || say.send(what()));
    hear.recv_timeout(Duration::from_secs(60)).expect("it never ends")
}

#[test]
fn nobody_waits_for_a_file_that_never_ends() {
    let repo = Repo::new();
    repo.write("file", "text\n");
    repo.commit();
    let id = repo.snapshot().id();
    let never = [repo.beside("pipe"), "/dev/zero".into()];
    pipe(&never[0]);
    for never in never {
        for name in [".gitattributes", ".gitignore", "Cargo.toml", "src/lib.rs"] {
            // What Git has to say of these depends on the others.
            repo.write("file", "text\n");
            fs::create_dir_all(repo.dir.join("src")).unwrap();
            repo.link(name, never.to_str().unwrap());
            let worktree = repo.worktree();
            let said = ends(move || worktree.snapshot());
            assert!(matches!(said, Err(Error::Outside { .. })), "{name}: {said:?}");
            repo.remove(name);
        }
    }
    // One in the place of a source does not count for Git.
    pipe(&repo.dir.join("src/lib.rs"));
    let worktree = repo.worktree();
    assert_eq!(ends(move || worktree.snapshot().map(|it| it.id())).unwrap(), id);
}

#[test]
fn nobody_waits_for_what_a_link_that_git_ignores_leads_to() {
    let repo = Repo::new();
    repo.write(".gitignore", "/ignored\n");
    repo.write("ignored/file", "text\n");
    pipe(&repo.beside("pipe"));
    // Somebody has it once on the disk, for all the worktrees.
    fs::File::create(repo.beside("huge")).unwrap().set_len(1 << 40).unwrap();
    for never in ["../../pipe", "/dev/zero", "../../huge"] {
        repo.link("ignored/link", never);
        let snapshot = repo.snapshot();
        let left_out = ends(move || snapshot.look_at_left_out()).unwrap();
        assert!(left_out.has("ignored/link") && left_out.has("ignored/file"), "{never}");
        repo.remove("ignored/link");
    }
}

/// It may be of another user, or of a program that runs as one.
#[test]
fn a_directory_that_we_may_not_read_is_an_error_only_if_it_counts() {
    let repo = Repo::new();
    repo.write(".gitignore", "/ignored\n");
    for name in ["tracked", "new", "ignored"] {
        repo.write(&format!("{name}/file"), "text\n");
    }
    repo.git(["add", ".gitignore", "tracked"]);
    let closed = |name: &str| {
        repo.mode(name, 0);
        let said = repo.worktree().snapshot().and_then(|it| {
            let has_new = it.names().any(|it| it.0 == Path::new("new/file"));
            Ok((has_new, it.look_at_left_out()?.has("ignored/file")))
        });
        repo.mode(name, 0o755);
        said.map_err(|error| error.to_string())
    };
    assert_eq!(closed("new"), Ok((false, true)));
    assert_eq!(closed("ignored"), Ok((true, false)));
    assert!(closed("tracked").unwrap_err().contains("tracked/: Permission denied"));
}

#[test]
fn a_configuration_of_cargo_that_never_ends_is_an_error() {
    let repo = Repo::new();
    pipe(&repo.beside("pipe"));
    for never in [&*repo.beside("pipe").to_string_lossy(), "/dev/zero"] {
        for (file, text) in [("config.toml", None), ("more.toml", Some("include = ['more.toml']\n"))] {
            let folder = repo.dir.join(".cargo");
            _ = fs::remove_dir_all(&folder);
            if let Some(text) = text {
                repo.write(".cargo/config.toml", text);
            }
            fs::create_dir_all(&folder).unwrap();
            repo.link(&format!(".cargo/{file}"), never);
            let (dir, key) = (repo.dir.clone(), Key::open(&repo.beside("state")).unwrap());
            let said = ends(move || Environment::observe(&dir, &key).map(|it| it.id())).unwrap_err().to_string();
            assert!(said.contains(file), "{said}");
        }
    }
}

/// Git lists a commit like this one, and it never writes one on disk.
#[test]
fn a_commit_cannot_have_anything_written_outside_of_a_copy() {
    let repo = with_submodule();
    let below = repo.dir.join("vendor/library");
    let content = repo.git_in(&below, ["rev-parse", "HEAD:lib.rs"]);
    let mut copy = Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap();
    for names in [&[".."; 3][..], &["."], &[".git"], &[".Git"]] {
        let start = format!("100644 blob {content}\tescaped\n");
        let tree = |listing: &str| repo.talk(&below, &["mktree"], listing).unwrap();
        let top = names.iter().fold(tree(&start), |it, name| tree(&format!("040000 tree {it}\t{name}\n")));
        let commit = repo.git_in(&below, ["commit-tree", "-m", "test", &top]);
        repo.git(["update-index", "--cacheinfo", &format!("160000,{commit},vendor/library")]);
        let said = repo.worktree().staged().and_then(|it| copy.update(&it));
        assert!(!copy.root().with_file_name("escaped").exists(), "it is next to the copy");
        assert!(matches!(said, Err(Error::CannotName { .. })), "{names:?}: {said:?}");
    }
}
