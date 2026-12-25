//! Where Cargo leaves what it builds, and what it says to rustc. No document of Cargo promises any of it, and both
//! `quick` and the shared cache count on it. If one of these fails with a new Cargo, `docs/new-rust.md` says what to
//! do.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use chispa_engine::kit::{LEAF, Project};

/// Everything in `target/debug` of a library and its two test programs, with `*` in the place of what is not the same
/// everywhere.
const LAYOUT: &str = "
.cargo-artifact-lock
.cargo-build-lock
.cargo-lock
build/leaf/*/fingerprint/dep-lib-leaf
build/leaf/*/fingerprint/dep-test-integration-test-outside
build/leaf/*/fingerprint/dep-test-lib-leaf
build/leaf/*/fingerprint/invoked.timestamp
build/leaf/*/fingerprint/lib-leaf
build/leaf/*/fingerprint/lib-leaf.json
build/leaf/*/fingerprint/output-lib-leaf
build/leaf/*/fingerprint/output-test-integration-test-outside
build/leaf/*/fingerprint/output-test-lib-leaf
build/leaf/*/fingerprint/test-integration-test-outside
build/leaf/*/fingerprint/test-integration-test-outside.json
build/leaf/*/fingerprint/test-lib-leaf
build/leaf/*/fingerprint/test-lib-leaf.json
build/leaf/*/out/leaf-*
build/leaf/*/out/leaf-*.d
build/leaf/*/out/libleaf-*.rlib
build/leaf/*/out/libleaf-*.rmeta
build/leaf/*/out/outside-*
build/leaf/*/out/outside-*.d
";

/// On a Mac the object files of a program stay next to it, because nobody else has its debug information.
const LAYOUT_ON_A_MAC: &str = "
build/leaf/*/out/leaf-*.leaf.*-cgu.0.rcgu.o
build/leaf/*/out/outside-*.outside.*-cgu.0.rcgu.o
";

/// The options that rustc gets for them. One that the shared cache does not know takes it away from everybody.
const OPTIONS: &str = "
--check-cfg
--crate-name
--crate-type
--edition
--emit
--error-format
--extern
--force-warn
--json
--out-dir
--test
-Adead_code_pub_in_binary
-C debuginfo
-C embed-bitcode
-C embed-metadata
-C extra-filename
-C metadata
-Z embed-metadata
";

/// The one that says that they stay.
const OPTIONS_ON_A_MAC: &str = "
-C split-debuginfo
";

/// Builds the library and its tests, and gives back what Cargo starts.
fn build(project: &Project) -> String {
    let mut cargo = Command::new("cargo");
    cargo.current_dir(project.root()).args(["test", "--no-run", "--offline", "-p", "leaf", "-v", "--color=never"]);
    // What the machine of the tests says about it is not what we ask.
    let ours = ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER"];
    ours.iter().for_each(|it| _ = cargo.env_remove(it));
    cargo.env("CARGO_TARGET_DIR", project.root().join("target")).env("CARGO_INCREMENTAL", "0");
    let output = cargo.output().unwrap();
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{said}");
    said
}

/// All the files below a directory.
fn files(directory: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for it in fs::read_dir(directory).unwrap() {
        let (path, name) = it.map(|it| (it.path(), it.file_name().into_string().unwrap())).unwrap();
        match path.is_dir() {
            true => found.extend(files(&path).into_iter().map(|it| format!("{name}/{it}"))),
            false => found.push(name),
        }
    }
    found
}

/// The same path without its hashes, which have 16 digits.
fn without_hashes(path: &str) -> String {
    let is_hash = |it: &str| it.len() == 16 && it.bytes().all(|it| it.is_ascii_hexdigit());
    let parts = path.split_inclusive(['/', '-', '.']).map(|part| {
        let word = part.trim_end_matches(['/', '-', '.']);
        if is_hash(word) { part.replace(word, "*") } else { part.to_owned() }
    });
    parts.collect()
}

/// Since 1.102 the file that says when something started has the name of what it is. We look for its ending.
fn with_the_old_name(path: String) -> String {
    match path.rsplit_once('/') {
        Some((folder, name)) if name.ends_with(".timestamp") => format!("{folder}/invoked.timestamp"),
        _ => path,
    }
}

/// The names of the options in what Cargo starts, without their values.
fn options(said: &str) -> BTreeSet<String> {
    let commands = said.lines().filter(|it| it.trim_start().starts_with("Running `"));
    let mut found = BTreeSet::new();
    for command in commands {
        let words: Vec<_> = command.trim_end_matches('`').split(' ').collect();
        for (at, word) in words.iter().enumerate().filter(|it| it.1.starts_with('-')) {
            let name = word.split('=').next().unwrap();
            let kind = words.get(at + 1).filter(|_| ["-C", "-Z"].contains(word)).and_then(|it| it.split('=').next());
            found.insert(kind.map_or(name.to_owned(), |it| format!("{name} {it}")));
        }
    }
    found
}

/// The lines of a list, with those that are only for a Mac if this is one.
fn known(everywhere: &str, on_a_mac: &str) -> BTreeSet<String> {
    let too = if cfg!(target_os = "macos") { on_a_mac } else { "" };
    everywhere.lines().chain(too.lines()).filter(|it| !it.is_empty()).map(str::to_owned).collect()
}

#[test]
fn cargo_leaves_everything_where_we_look_for_it() {
    let project = Project::new().unwrap();
    build(&project);
    let known = known(LAYOUT, LAYOUT_ON_A_MAC);
    let files = files(&project.root().join("target/debug"));
    let now: BTreeSet<_> = files.iter().map(|it| with_the_old_name(without_hashes(it))).collect();
    let new = now.difference(&known).map(|it| format!("new:  {it}\n"));
    let gone = known.difference(&now).map(|it| format!("gone: {it}\n"));
    let changes: String = new.chain(gone).collect();
    assert!(changes.is_empty(), "the build directory has changed:\n{changes}");
}

#[test]
fn cargo_gives_rustc_only_what_we_know() {
    let said = options(&build(&Project::new().unwrap()));
    // One less does no harm, and an older Cargo has not all of them.
    let new: Vec<_> = said.difference(&known(OPTIONS, OPTIONS_ON_A_MAC)).cloned().collect();
    assert!(new.is_empty(), "Cargo gives rustc something new: {new:?}");
}

/// The cache keeps things of its own next to the directory of what rustc leaves, which Cargo empties since 1.102.
/// Without them everything is right, and slower.
#[test]
fn cargo_leaves_alone_what_is_ours() {
    let project = Project::new().unwrap();
    build(&project);
    let homes: Vec<_> = fs::read_dir(project.root().join("target/debug/build/leaf")).unwrap().collect();
    let homes = homes.into_iter().map(|it| it.unwrap().path().join("out"));
    // Cargo has one more, where rustc leaves nothing.
    let ours: Vec<_> = homes.filter(|it| !files(it).is_empty()).map(|it| it.with_file_name("chispa")).collect();
    for it in &ours {
        fs::create_dir(it).and_then(|()| fs::write(it.join("ours"), "")).unwrap();
    }
    project.write("leaf/src/lib.rs", &format!("{LEAF}\n"));
    let said = build(&project);
    assert_eq!(said.matches("Running `").count(), ours.len(), "it had to compile all of them again: {said}");
    let gone: Vec<_> = ours.iter().filter(|it| !it.join("ours").exists()).collect();
    assert!(gone.is_empty(), "Cargo has emptied {gone:?}");
}
