//! What is odd in a worktree: the answer about it is right, or Cargo gives it by itself.

mod common;

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::Path;

use chispa_engine::kit::LEAF;
use common::Desk;

const ASK: &[&str] = &["test", "--workspace"];

fn link(desk: &Desk, to: impl AsRef<Path>, at: &str) {
    symlink(to, desk.project.root().join(at)).unwrap();
}

/// Moves a file or a directory away, and leaves a link to it.
fn move_behind_a_link(desk: &Desk, path: &str, to: &str, link_to: &str) {
    let root = desk.project.root();
    fs::create_dir_all(root.join(to).parent().unwrap()).unwrap();
    fs::rename(root.join(path), root.join(to)).unwrap();
    link(desk, link_to, path);
}

#[test]
fn what_is_odd_changes_no_answer() {
    let desk = Desk::new();
    let root = desk.project.root();
    link(&desk, "itself", "leaf/itself");
    link(&desk, "nowhere", "leaf/tests/nowhere");
    link(&desk, "../..", "leaf/src/above");
    for name in ["it's \"odd\"", "two\nlines", "-p", "ca\u{f1}on", "can\u{303}a", "$(touch here)", " ", "a\\b: c"] {
        desk.project.write(&format!("leaf/data/{name}"), "1");
    }
    assert!(desk.command("mkfifo").arg("leaf/data/pipe").status().unwrap().success());
    let _socket = UnixListener::bind(root.join("leaf/s")).unwrap();
    move_behind_a_link(&desk, "leaf/Cargo.toml", "manifests/leaf", "../manifests/leaf");
    move_behind_a_link(&desk, "leaf/src/lib.rs", "shared/leaf.rs", "../../shared/leaf.rs");
    move_behind_a_link(&desk, "plain/src", "shared/plain", "../shared/plain");

    let says = |code: i32, confirmed: &str, why: &str| {
        let said = desk.chispa(ASK);
        assert_eq!(said.code, Some(code), "{why}: {}{}", said.out, said.err);
        let said = desk.chispa(&["wait"]);
        assert!(said.out.contains(confirmed), "{why}: {}{}", said.out, said.err);
    };
    says(0, "CONFIRMED  passed", "it is right");
    desk.project.write("shared/leaf.rs", &LEAF.replace("a + b", "a"));
    says(101, "CONFIRMED  failed", "what a link leads to is wrong");
    desk.project.write("shared/leaf.rs", LEAF);
    says(0, "CONFIRMED  passed", "it is right again");
    let manifest = fs::read_to_string(root.join("manifests/leaf")).unwrap();
    desk.project.write("manifests/leaf", "this is no manifest");
    says(101, "CANNOT TELL", "nor is it one behind a link");
    desk.project.write("manifests/leaf", &manifest);
    says(0, "CONFIRMED  passed", "it is the manifest again");
    assert!(!root.join("here").exists());
}

#[test]
fn where_we_cannot_see_everything_cargo_works_alone() {
    let desk = Desk::new();
    let elsewhere = tempfile::tempdir().unwrap();
    let source = elsewhere.path().join("leaf.rs");
    fs::write(&source, LEAF).unwrap();
    let is_alone = |code: i32, why: &str| {
        let said = desk.chispa(ASK);
        assert_eq!(said.code, Some(code), "{}{}", said.out, said.err);
        assert!(said.out.is_empty() || !said.out.contains("PROVISIONAL"), "{}{}", said.out, said.err);
        assert!(said.err.contains(why), "{}{}", said.out, said.err);
    };
    desk.project.write("leaf/data/case", "1");
    assert!(desk.commit("a case").status.success());
    let locked = |mode| fs::set_permissions(desk.project.root().join("leaf/data"), Permissions::from_mode(mode));
    locked(0).unwrap();
    is_alone(0, "leaf/data");
    locked(0o755).unwrap();

    fs::remove_file(desk.project.root().join("leaf/src/lib.rs")).unwrap();
    link(&desk, &source, "leaf/src/lib.rs");
    is_alone(0, "outside the worktree");
    fs::write(&source, LEAF.replace("a + b", "a")).unwrap();
    is_alone(101, "outside the worktree");
}
