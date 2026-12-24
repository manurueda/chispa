//! Worktrees that are only there to be reviewed. The macros and the build scripts of somebody else run in them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::desk::{ALL, Desk, Worktree, files};

/// What a folder of a worktree is called.
const NAME: &str = "0123456789abcdef0123456789abcdef";

/// The file that puts a worktree under review, which is where Git keeps what is only about that one.
fn mark(worktree: &Worktree) -> PathBuf {
    let git = worktree.read(".git");
    Path::new(git.trim_end().strip_prefix("gitdir: ").unwrap()).join("chispa-review")
}

/// Puts a worktree under review, as `chispa review` does.
pub fn review(worktree: &Worktree) {
    fs::write(mark(worktree), NAME).unwrap();
}

/// A desk where `generated` uses something that Cargo has downloaded. Cargo compiles that where it is, so our directory
/// says nothing about who wants it.
fn with_a_download() -> Desk {
    let package =
        |name: &str, more: &str| format!("[package]\nname = '{name}'\nversion = '1.0.0'\nedition = '2021'\n\n{more}\n");
    let downloads = "[source.crates-io]\nreplace-with = 'downloads'\n\n\
         [source.downloads]\ndirectory = 'cargo-home/registry/src/index'\n";
    Desk::with(&[
        ("../cargo-home/config.toml", downloads),
        ("../cargo-home/registry/src/index/dep-1.0.0/Cargo.toml", &package("dep", "")),
        ("../cargo-home/registry/src/index/dep-1.0.0/.cargo-checksum.json", "{\"files\":{}}"),
        ("../cargo-home/registry/src/index/dep-1.0.0/src/lib.rs", "pub const TWO: u8 = 2;\n"),
        ("generated/Cargo.toml", &package("generated", "[dependencies]\ndep = '1'")),
        ("generated/src/lib.rs", "pub const TABLE: [u8; 2] = [1, dep::TWO];\n"),
    ])
}

#[test]
fn what_is_compiled_under_review_is_for_nobody_else() {
    let desk = with_a_download();
    let [theirs, ours] = ["theirs", "ours"].map(|it| desk.worktree(it));
    review(&theirs);
    let all = ["build_script_build", "dep", "generated", "leaf", "mac", "mid", "tool"];
    assert_eq!(theirs.build("build -p tool"), all);
    let others = ["store/records", "store/blobs"].map(|it| files(desk.path("cache").join(it)));
    assert!(others.iter().all(Vec::is_empty), "nothing of it is where the others look: {others:?}");
    assert_eq!(ours.build("build -p tool"), all);
    ours.output("tool");

    for worktree in [&theirs, &ours] {
        worktree.edit("leaf/src/parser.rs", ".max()", ".min()");
        assert_eq!(worktree.build("build -p tool"), ["leaf", "mid", "tool"], "an edit is not for the others either");
    }
}

#[test]
fn it_takes_what_the_others_have_and_what_it_had() {
    let desk = Desk::new();
    let [theirs, ours] = ["theirs", "ours"].map(|it| desk.worktree(it));
    review(&theirs);
    assert_eq!(ours.build("build"), ALL);
    assert_eq!(theirs.build("build"), ["app", "here"], "the same as any other worktree");
    theirs.output("app");
    fs::remove_dir_all(theirs.path.join("target")).unwrap();
    assert_eq!(theirs.build("build"), [""; 0]);
}

/// Then only the shell can say where somebody is.
#[test]
fn it_does_not_matter_where_it_is_built() {
    let desk = with_a_download();
    let [theirs, ours] = ["theirs", "ours"].map(|it| desk.worktree(it));
    review(&theirs);
    let build = |worktree: &Worktree, target: &str| {
        let mut cargo = worktree.cargo("build -p generated");
        let built = worktree.run(cargo.env("CARGO_TARGET_DIR", desk.path(target)).env("PWD", &worktree.path));
        assert!(built.success, "{}", built.said);
        built.compiled
    };
    let all = ["build_script_build", "dep", "generated"];
    assert_eq!(build(&theirs, "far/theirs"), all);
    assert_eq!(build(&ours, "far/ours"), all);
}

/// Somebody has written something else there, so we do not know whose cache it is.
#[test]
fn who_cannot_tell_keeps_nothing() {
    let desk = Desk::new();
    let theirs = desk.worktree("theirs");
    for damaged in ["", "../../store", "0123456789ABCDEF0123456789abcdef"] {
        fs::write(mark(&theirs), damaged).unwrap();
        assert_eq!(theirs.build("build -p leaf"), ["leaf"], "{damaged:?}");
        assert!(!desk.path("cache/store").exists() && !desk.path("cache/review").exists(), "{damaged:?}");
        fs::remove_dir_all(theirs.path.join("target")).unwrap();
    }
}

/// `docs/architecture/untrusted-code.md` says so. If this does not work any more, that has to say something else.
#[test]
fn a_build_script_that_looks_for_the_cache_of_the_others_still_finds_it() {
    let desk = Desk::new();
    let planted = desk.path("cache/store/planted");
    desk.write("generated/build.rs", &format!("fn main() {{ std::fs::write({planted:?}, \"\").unwrap(); }}"));
    desk.write("generated/src/lib.rs", "pub const TABLE: [u8; 2] = [1, 2];\n");
    desk.worktree("ours").build("build -p leaf");
    desk.commit();
    let theirs = desk.worktree("theirs");
    review(&theirs);
    theirs.build("build -p generated");
    assert!(planted.exists());
}

/// There is one limit for all of them together, whoever has stored too much.
#[test]
fn whoever_makes_room_does_it_in_all_of_them() {
    let desk = Desk::new();
    let to_delete = [desk.path("cache"), desk.path("cache/review").join(NAME)].map(|it| it.join("cleared-1"));
    to_delete.iter().for_each(|it| fs::create_dir_all(it).unwrap());
    let mut make_room = Command::new(env!("CARGO_BIN_EXE_chispa-rustc"));
    make_room.arg("--make-room").current_dir("/").env("CHISPA_CACHE_DIR", desk.path("cache"));
    assert!(make_room.status().unwrap().success());
    assert_eq!(to_delete.map(|it| it.exists()), [false; 2]);
}
