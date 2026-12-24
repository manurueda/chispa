//! Another user of the same machine can neither read nor change what we keep, whatever habits people have with their
//! permissions.

mod common;

use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use common::{Desk, Said};

/// A desk where somebody has already made our directories, with these permissions.
fn desk(mode: u32) -> (Desk, [PathBuf; 2]) {
    let desk = Desk::new();
    let ours = ["state", "cache"].map(|it| desk.home.path().join("chispa").join(it));
    for dir in &ours {
        fs::create_dir_all(dir).unwrap();
        fs::set_permissions(dir, Permissions::from_mode(mode)).unwrap();
    }
    (desk, ours)
}

/// A person whose new files are for everybody, unless whoever makes them says something else.
fn careless(desk: &Desk, dir: &Path, args: &[&str]) -> Said {
    let mut command = desk.command("sh");
    command.args(["-c", r#"umask 000 && exec chispa "$@""#, "sh"]).args(args).current_dir(dir);
    let output = command.output().unwrap();
    let text = |it: Vec<u8>| String::from_utf8(it).unwrap();
    Said { code: output.status.code(), out: text(output.stdout), err: text(output.stderr) }
}

/// Everything below a directory that somebody else could open or change, if they can get there.
fn open_to_others(top: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(top).unwrap() {
        // What works behind may be deleting something.
        let Ok((path, about)) = entry.and_then(|it| Ok((it.path(), it.path().symlink_metadata()?))) else { continue };
        // A link has the permissions of where it leads. And beyond a closed directory there is nobody.
        if !about.is_symlink() && about.mode() & 0o077 != 0 {
            found.push(format!("{:o} {}", about.mode() & 0o777, path.display()));
            if about.is_dir() {
                found.extend(open_to_others(&path));
            }
        }
    }
    found
}

#[test]
fn nobody_else_can_open_what_we_keep() {
    let (desk, ours) = desk(0o755);
    let here = desk.project.root();
    let theirs = desk.home.path().join("theirs");
    assert!(desk.git(&["worktree", "add", "-q", theirs.to_str().unwrap()]).status.success());
    for (dir, args) in [
        (here, &["test"][..]),
        (here, &["ahead"]),
        (here, &["test"]),
        (here, &["wait"]),
        (here, &["clippy"]),
        (here, &["guard"]),
        (here, &["reserve", "true"]),
        (&theirs, &["review"]),
        (&theirs, &["test"]),
        (&theirs, &["wait"]),
    ] {
        let said = careless(&desk, dir, args);
        assert_eq!(said.code, Some(0), "{args:?}: {}", said.err);
    }
    // An engine that was wrong leaves a report, and whoever goes past the guard leaves a trace.
    desk.breaks();
    assert!(desk.commit("broken").status.success());
    assert_eq!(careless(&desk, here, &["_committed"]).code, Some(0));
    assert_eq!(careless(&desk, here, &["test", "--engine", "liar"]).code, Some(0));
    assert_eq!(careless(&desk, here, &["wait"]).code, Some(101));
    for left in ["reports", "unconfirmed"] {
        assert!(fs::read_dir(ours[0].join(left)).unwrap().count() > 0, "{left}");
    }

    let temporary = desk.home.path().join("tmp");
    assert!(fs::read_dir(&temporary).unwrap().count() > 0);
    let found: Vec<_> = ours.iter().chain([&temporary]).flat_map(|it| open_to_others(it)).collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Whoever can write there could leave a program for us to run, or an answer that nobody gave.
#[test]
fn what_others_can_change_is_not_used() {
    let (desk, [state, cache]) = desk(0o777);
    let said = desk.chispa(&["test"]);
    assert_eq!(said.code, Some(0), "{}", said.err);
    assert!(said.err.contains(state.to_str().unwrap()) && said.err.contains("other users"), "{}", said.err);
    fs::set_permissions(&state, Permissions::from_mode(0o700)).unwrap();
    let said = desk.chispa(&["test"]);
    assert_eq!(said.code, Some(0), "{}", said.err);
    assert!(said.err.contains(cache.to_str().unwrap()) && said.err.contains("other users"), "{}", said.err);
    let build = desk.command("cargo").args(["build", "--offline"]).env("RUSTC_WRAPPER", "chispa").output().unwrap();
    assert!(build.status.success());
    for dir in [&state, &cache] {
        assert_eq!(fs::read_dir(dir).unwrap().count(), 0, "there is something in {}", dir.display());
    }
    // Who uses the cache with plain Cargo finds out here.
    let said = desk.chispa(&["cache"]);
    assert!(said.code == Some(2) && said.err.contains("other users"), "{}{}", said.out, said.err);
    let said = desk.chispa(&["reserve", "--", "sh", "-c", "exit 7"]);
    assert!(said.code == Some(7) && said.err.contains("other users"), "{}", said.err);
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 0, "a file there can be a link to one of ours");
}
