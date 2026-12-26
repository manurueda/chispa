//! Another user of the same machine can neither read nor change what we keep, whatever habits people have with their
//! permissions. And what is for others does not say what things are called here.

mod common;

use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use common::{Desk, Said};

/// Elsewhere nobody can look at what tests do, so nobody knows what they look for in the network either.
const WATCHES_TESTS: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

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
    command.env("CHISPA_RECORD", desk.home.path().join("session.jsonl"));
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

/// Then every command is plain Cargo, and this is where people look for the reason.
#[test]
fn the_doctor_says_that_our_directories_cannot_be_used() {
    let (desk, [state, cache]) = desk(0o777);
    let complains_of = |dir: &Path| {
        let Said { code, out, err } = desk.chispa(&["doctor"]);
        assert!(code == Some(1) && out.contains("PROBLEM  Every command is plain Cargo"), "{out}{err}");
        assert!(out.contains(dir.to_str().unwrap()), "{out}{err}");
    };
    complains_of(&state);
    fs::set_permissions(&state, Permissions::from_mode(0o700)).unwrap();
    complains_of(&cache);
    // A home where nobody can write, as one on a disk that is only for reading.
    fs::set_permissions(&cache, Permissions::from_mode(0o500)).unwrap();
    complains_of(&cache);
    fs::set_permissions(&cache, Permissions::from_mode(0o700)).unwrap();
    let out = desk.chispa(&["doctor"]).out;
    assert!(!out.contains("plain Cargo"), "{out}");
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

/// Everything that a person has given a name has the same one here.
#[test]
fn what_is_for_somebody_else_has_no_names() {
    let desk = Desk::new();
    let project = &desk.project;
    project.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\", \"plain\", \"quokka\"]\nresolver = \"3\"\n");
    project.write("quokka/Cargo.toml", "[package]\nname = \"quokka\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    project.write(
        "quokka/src/lib.rs",
        "pub mod quokka;\n\npub const KEY: Option<&str> = option_env!(\"QUOKKA_KEY\");\n\n#[test]\nfn is_nowhere() {\n    \
         assert!(std::net::ToSocketAddrs::to_socket_addrs(\"quokka.invalid:80\").is_err());\n}\n",
    );
    project.write("quokka/src/quokka.rs", "pub fn one() -> u8 {\n    1\n}\n");
    let run = |program: &str, wrapper: &str, key: &str, args: &[&str]| {
        let mut command = desk.command(program);
        command.args(args).env("CHISPA_HOME", desk.home.path().join("quokka-home"));
        let output = command.env("RUSTC_WRAPPER", wrapper).env("QUOKKA_KEY", key).output().unwrap();
        let [out, err] = [output.stdout, output.stderr].map(|it| String::from_utf8(it).unwrap());
        assert!(output.status.success(), "{program} {args:?}: {out}{err}");
        out
    };
    // Each time there is another reason to compile it.
    run("cargo", "chispa", "one", &["build", "--offline"]);
    run("cargo", "chispa", "two", &["build", "--offline"]);
    project.write("quokka/src/quokka.rs", "pub fn one() -> u8 {\n    2 - 1\n}\n");
    run("cargo", "chispa", "two", &["build", "--offline"]);
    run("chispa", "chispa", "two", &["test", "--engine", "quick"]);
    run("chispa", "chispa", "two", &["wait"]);

    let wrapper = desk.home.path().join("bin/quokka-wrapper").display().to_string();
    desk.add_program("quokka-wrapper", "#!/bin/sh\nexec \"$@\"\n");
    let cache = |args: &[&str]| run("chispa", &wrapper, "two", &[&["cache"], args].concat());
    let all = cache(&["--json"]);
    let host = if WATCHES_TESTS { "quokka.invalid" } else { "" };
    for name in ["quokka-home/cache", "bin/quokka-wrapper", "quokka/src/quokka.rs", "variable QUOKKA_KEY", host] {
        assert!(all.contains(name), "if {name} came out, nobody would notice it here: {all}");
    }
    for args in [&["--no-names"][..], &["--no-names", "--json"]] {
        let said = cache(args);
        assert!(!said.to_lowercase().contains("quokka"), "{said}");
        let is_there =
            ["Rust 1.", "the variable … changed", "nobody had compiled this yet"].map(|it| said.contains(it));
        assert_eq!(is_there, [true; 3], "{said}");
    }
}
