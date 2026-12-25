//! With rustup between Cargo and the compiler, as whoever has installed it with Homebrew, and as in some editors.

use std::env;
use std::fs;
use std::os::unix::fs::symlink;
use std::process::Command;

use crate::desk::{ALL, Desk, shares_everything};

/// What counts of rustup here: it says that somebody has started it, and starts the program that has its name.
const RUSTUP: &str = "#!/bin/sh\necho \"$0 $*\" >> \"$RUSTUP_HOME/started\"\n\
    case $RUSTUP_TOOLCHAIN in /*) toolchain=$RUSTUP_TOOLCHAIN ;; *) toolchain=$RUSTUP_HOME/toolchains/$RUSTUP_TOOLCHAIN ;; esac\n\
    exec \"$toolchain/bin/${0##*/}\" \"$@\"\n";

/// Installs it as Homebrew does: `rustc` is a script that starts rustup.
fn install(desk: &Desk) {
    desk.program("homebrew/libexec/bin/rustup", RUSTUP);
    let rustc = desk.path("homebrew/libexec/bin/rustc");
    symlink("rustup", &rustc).unwrap();
    let (settings, rustc) = (desk.path("homebrew/settings.toml"), rustc.display());
    let settings = settings.display();
    let script =
        format!("#!/bin/bash\nRUSTUP_OVERRIDE_UNIX_FALLBACK_SETTINGS=\"{settings}\" exec \"{rustc}\"  \"$@\"\n");
    desk.program("homebrew/bin/rustc", &script);
    fs::create_dir_all(desk.path("rustup/toolchains")).unwrap();
    symlink(desk.path("toolchain"), desk.path("rustup/toolchains/mine")).unwrap();
}

/// Has Cargo look for its compiler where Homebrew puts it.
fn use_homebrew<'a>(desk: &Desk, cargo: &'a mut Command) -> &'a mut Command {
    use_rustup(desk, "homebrew/bin", cargo)
}

/// Has Cargo look for its compiler in a folder where `rustc` is rustup, or starts it.
fn use_rustup<'a>(desk: &Desk, folder: &str, cargo: &'a mut Command) -> &'a mut Command {
    let path = env::var_os("PATH").unwrap();
    let path = [desk.path(folder)].into_iter().chain(env::split_paths(&path));
    cargo.env("PATH", env::join_paths(path).unwrap()).env("RUSTC", "rustc").env("RUSTUP_HOME", desk.path("rustup"))
}

#[test]
fn whoever_has_rustup_from_homebrew_uses_what_the_others_have_compiled() {
    let desk = Desk::new();
    install(&desk);
    let [one, two, three] = ["one", "two", "three"].map(|it| desk.worktree(it));
    assert_eq!(one.build("build"), ALL, "here Cargo names the compiler itself");
    let build = two.run(use_homebrew(&desk, &mut two.cargo("build")).env("RUSTUP_TOOLCHAIN", "mine"));
    assert!(build.success, "{}", build.said);
    assert_eq!(build.compiled, ["app", "here"]);
    assert!(!build.compiled.has("leaf"), "on Linux too");
    two.output("tool");
    let clippy = two.run(use_homebrew(&desk, &mut two.clippy("", "")).env("RUSTUP_TOOLCHAIN", "mine"));
    assert!(clippy.success, "{}", clippy.said);
    if shares_everything() {
        assert!(!desk.path("rustup/started").exists(), "nobody has started rustup");
    }

    // Only rustup can say which toolchain that is, so it is as if we were not here.
    let build = three.run(use_homebrew(&desk, &mut three.cargo("build")).env("RUSTUP_TOOLCHAIN", "./mine"));
    assert!(build.success, "{}", build.said);
    assert!(build.compiled.has("leaf"));
    assert!(desk.path("rustup/started").exists());
}

/// The rust-analyzer that comes with VS Code says to Cargo which toolchain it wants, by its path. With a path Cargo
/// does not look behind rustup, and all that we get is the word `rustc`.
#[test]
fn an_editor_that_names_the_toolchain_by_its_path_uses_what_a_terminal_has_compiled() {
    const CHECK: &str = "check --workspace --message-format=json --keep-going --all-targets";
    let desk = Desk::new();
    install(&desk);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    one.build("check --workspace --all-targets");
    let mut cargo = two.cargo(CHECK);
    let editor =
        two.run(use_rustup(&desk, "homebrew/libexec/bin", &mut cargo).env("RUSTUP_TOOLCHAIN", desk.path("toolchain")));
    assert!(editor.success, "{}", editor.said);
    assert!(!editor.compiled.has("leaf"), "{:?}", editor.compiled);
    if shares_everything() {
        assert!(!editor.compiled.has("mid"), "{:?}", editor.compiled);
        assert!(!desk.path("rustup/started").exists(), "nobody has started rustup");
    }
}
