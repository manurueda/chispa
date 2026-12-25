//! What the directories above a worktree say about builds in it.

use super::*;
use crate::Shadow;

/// A repository, and a home for copies that has no directory in common with it.
struct Apart {
    repo: Repo,
    home: TempDir,
}

impl Apart {
    fn new() -> Self {
        let repo = Repo::new();
        repo.write("Cargo.toml", "[workspace]\n");
        repo.write("tools/link.sh", "#!/bin/sh\n");
        // Otherwise both would be in the directory for temporary files, which is above both.
        Self { repo, home: TempDir::new().unwrap() }
    }

    /// Updates the copy, and says what is next to it for whoever builds there.
    fn update(&self) -> Result<Vec<(String, String)>, String> {
        let mut copy = Shadow::open(&self.home.path().join("copies"), &self.repo.worktree()).unwrap();
        copy.update(&self.repo.snapshot()).map_err(|error| error.to_string())?;
        let next_to_it = copy.root().parent().unwrap();
        let read = |name: &str| Some((name.to_owned(), fs::read_to_string(next_to_it.join(name)).ok()?));
        Ok(crate::above::NAMES.iter().filter_map(|it| read(it)).collect())
    }
}

fn file(name: &str, content: &str) -> Vec<(String, String)> {
    vec![(name.into(), content.into())]
}

const FLAGS: &str = "[build]\nrustflags = [\"--cfg\", \"above\"]\n";

#[test]
fn the_configuration_of_cargo_from_above_comes_along() {
    let apart = Apart::new();
    assert_eq!(apart.update(), Ok(vec![]));
    let repo = &apart.repo;
    repo.write("../.cargo/config.toml", FLAGS);
    assert_eq!(apart.update(), Ok(file(".cargo/config.toml", FLAGS)));
    // Cargo reads the one without an extension if there are both.
    repo.write("../.cargo/config", "[build]\n");
    assert_eq!(apart.update(), Ok(file(".cargo/config", "[build]\n")));
    fs::remove_dir_all(repo.beside(".cargo")).unwrap();
    assert_eq!(apart.update(), Ok(vec![]));
}

#[test]
fn what_would_mean_something_else_in_the_copy_is_refused() {
    let apart = Apart::new();
    let repo = &apart.repo;
    let above = repo.beside(".cargo/config.toml").display().to_string();
    let refused = Err(format!("Cargo.toml needs {above}, which is outside the worktree"));
    let linker = "[target.aarch64-apple-darwin]\nlinker = \"tools/link.sh\"\n";
    for text in [linker, "paths = [\"vendor\"]\n", "[target.'cfg(unix)']\nrunner = [\"tools/link.sh\", \"-v\"]\n"] {
        repo.write("../.cargo/config.toml", text);
        assert_eq!(apart.update(), refused, "{text}");
    }
    // In a worktree inside of its own repository both say the same, and the nearest one decides.
    repo.write("../.cargo/config.toml", linker);
    repo.write(".cargo/config.toml", linker);
    assert_eq!(apart.update(), Ok(file(".cargo/config.toml", linker)));
    repo.write(".cargo/config.toml", "[build]\n");
    assert_eq!(apart.update(), refused);
}

#[test]
fn the_toolchain_from_above_comes_along() {
    let apart = Apart::new();
    let repo = &apart.repo;
    let toolchain = "[toolchain]\nchannel = \"1.93.1\"\n";
    repo.write("../rust-toolchain.toml", toolchain);
    assert_eq!(apart.update(), Ok(file("rust-toolchain.toml", toolchain)));
    repo.write("../rust-toolchain", "nightly\n");
    assert_eq!(apart.update(), Ok(file("rust-toolchain", "nightly\n")));
    // The nearest one decides, and that one is in the copy already.
    repo.write("rust-toolchain.toml", toolchain);
    assert_eq!(apart.update(), Ok(vec![]));
}

#[test]
fn a_toolchain_chosen_with_rustup_for_a_directory_comes_along() {
    let mut apart = Apart::new();
    let rustup = apart.repo.beside("rustup");
    apart.repo.set("RUSTUP_HOME", &rustup);
    let choose = |repo: &Repo, dir: &Path| {
        let line = format!("version = \"12\"\n[overrides]\n{:?} = \"nightly-2026-12-01\"\n", dir.display().to_string());
        repo.write("../rustup/settings.toml", &line);
    };
    let chosen = file("rust-toolchain.toml", "[toolchain]\nchannel = \"nightly-2026-12-01\"\n");
    let repo = &apart.repo;
    choose(repo, &repo.dir);
    assert_eq!(apart.update(), Ok(chosen.clone()));
    choose(repo, repo.dir.parent().unwrap());
    assert_eq!(apart.update(), Ok(chosen));
    choose(repo, &repo.beside("other"));
    assert_eq!(apart.update(), Ok(vec![]));
    // The file of the repository would win in the copy, and it does not here.
    repo.write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.93.1\"\n");
    choose(repo, repo.dir.parent().unwrap());
    assert_eq!(apart.update(), Ok(vec![]));
    choose(repo, &repo.dir);
    let settings = rustup.join("settings.toml").display().to_string();
    let expected = Err(format!("rust-toolchain.toml needs {settings}, which is outside the worktree"));
    assert_eq!(apart.update(), expected);
    // On most Macs rustup finds this one too, and elsewhere it is not a toolchain file.
    repo.remove("rust-toolchain.toml");
    repo.write("RUST-TOOLCHAIN.toml", "[toolchain]\nchannel = \"1.93.1\"\n");
    let is_found = repo.dir.join("rust-toolchain.toml").exists();
    assert_eq!(apart.update().is_err(), is_found);
}

/// Somebody has a worktree inside of another one, where Git ignores what they have for their tests.
#[test]
fn what_clippy_and_the_tests_find_above_comes_along() {
    let apart = Apart::new();
    let repo = &apart.repo;
    repo.write("../.env", "LEVEL=1\n");
    assert_eq!(apart.update(), Ok(file(".env", "LEVEL=1\n")));
    repo.write("../clippy.toml", "msrv = '1.78'\n");
    repo.write("../.clippy.toml", "msrv = '1.80'\n");
    // Clippy says that it does not look at the other one.
    let both = [file(".clippy.toml", "msrv = '1.80'\n"), file(".env", "LEVEL=1\n")].concat();
    assert_eq!(apart.update(), Ok(both));
    ["../.clippy.toml", "../.env"].iter().for_each(|it| repo.remove(it));
    // Some have programs in a folder with that name, and whoever wants variables passes it by.
    fs::create_dir(repo.beside(".env")).unwrap();
    assert_eq!(apart.update(), Ok(file("clippy.toml", "msrv = '1.78'\n")));
}

#[test]
fn what_is_above_both_is_there_already() {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\n");
    repo.write("../.cargo/config.toml", "paths = [\"vendor\"]\n");
    repo.write("../rust-toolchain", "nightly\n");
    repo.write("../.env", "LEVEL=1\n");
    let mut copy = Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap();
    copy.update(&repo.snapshot()).unwrap();
    let next_to_it = |name: &str| copy.root().parent().unwrap().join(name);
    assert_eq!([".cargo", ".env"].map(|it| next_to_it(it).exists()), [false; 2]);
}

#[test]
fn the_configuration_in_the_home_of_cargo_applies_everywhere() {
    let mut apart = Apart::new();
    let home = apart.repo.beside(".cargo");
    apart.repo.write("../.cargo/config.toml", "paths = [\"vendor\"]\n");
    apart.repo.set("CARGO_HOME", &home);
    assert_eq!(apart.update(), Ok(vec![]));
}
