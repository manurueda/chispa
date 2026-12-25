//! Libraries that do not have inside what they show, as Cargo makes all of them from 1.103 on.
//!
//! Then the library only has a stub, with the hash of the crate. What others see is in the `.rmeta`, and whoever is
//! linked gets both files. An earlier Cargo does the same if a nightly is told so, and ours takes the stable one for a
//! nightly.

use std::process::Command;

use chispa_cache::RELINK_VARIABLE;

use super::relink::remembered;
use crate::desk::{ALL, Compiled, Desk, Worktree, is_before, package};

/// Tells Cargo to leave the metadata out of the libraries.
fn apart(cargo: &mut Command) -> &mut Command {
    cargo.env("RUSTC_BOOTSTRAP", "1").env("CARGO_UNSTABLE_EMBED_METADATA", "false")
}

#[track_caller]
fn build(worktree: &Worktree, args: &str) -> Compiled {
    let built = worktree.run(apart(&mut worktree.cargo(args)));
    assert!(built.success, "{}", built.said);
    built.compiled
}

/// The same for whoever only wants a quick answer.
#[track_caller]
fn quick(worktree: &Worktree) -> Compiled {
    let built = worktree.run(apart(&mut worktree.cargo("build -p tool")).env(RELINK_VARIABLE, remembered(worktree)));
    assert!(built.success, "{}", built.said);
    built.compiled
}

/// Without this, the rest could pass and say nothing.
#[test]
fn a_program_gets_two_files_of_each_library() {
    if is_before(100) {
        return;
    }
    let desk = Desk::new();
    let one = desk.worktree("one");
    let starts = one.starts(apart(&mut one.cargo("build -p tool")), ["leaf", "mac", "tool"]);
    let [leaf, mac, tool] = starts.map(|it| it.words.join(" ".as_ref()).into_string().unwrap());
    assert!(leaf.contains("embed-metadata=no") && !mac.contains("embed-metadata=no"), "{leaf}\n{mac}");
    for ending in [".rlib", ".rmeta"] {
        let is_one = |it: &str| it.starts_with("leaf=") && it.ends_with(ending);
        assert!(tool.split_whitespace().any(is_one), "{ending} is not in {tool}");
    }
}

#[test]
fn a_second_worktree_gets_libraries_and_programs() {
    if is_before(100) {
        return;
    }
    let desk = Desk::new();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    assert_eq!(build(&one, "build"), ALL);
    let again = build(&two, "build");
    assert_eq!(again, ["app", "here"]);
    // Wherever we are: these have no macros, and their directory is not inside.
    assert!(!again.has("leaf") && !again.has("generated"), "{again:?}");
    for worktree in [&one, &two] {
        assert_eq!(build(worktree, "build"), [""; 0], "nothing changed, so Cargo asks for nothing");
        worktree.output("app");
        worktree.output("tool");
    }
}

/// `tool` names only `mid`, and it has in it what it takes from the metadata of `leaf`: a constant, a generic function
/// and an inlined one.
#[test]
fn what_a_library_shows_counts_for_whoever_does_not_name_it() {
    if is_before(100) {
        return;
    }
    let desk = Desk::with(&[
        ("tool/Cargo.toml", &package("tool", "[dependencies]\nmid = { path = '../mid' }")),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{} {}\", mid::next(2), mid::twice(3u8));\n}\n"),
        (
            "mid/src/lib.rs",
            "pub use leaf::twice;\n\n#[inline]\npub fn next(x: u64) -> u64 {\n    leaf::add(x, leaf::STEP)\n}\n",
        ),
        (
            "leaf/src/lib.rs",
            "pub const STEP: u64 = 1;\n\n#[inline]\npub fn add(a: u64, b: u64) -> u64 {\n    a + b\n}\n\n\
             pub fn twice<T: Copy + Into<u64>>(it: T) -> u64 {\n    it.into() * 2\n}\n\n\
             pub fn largest(xs: &[u64]) -> Option<u64> {\n    xs.iter().copied().max()\n}\n\n\
             pub fn this_file() -> &'static str {\n    file!()\n}\n",
        ),
    ]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    build(&one, "build");
    build(&two, "build");
    assert_eq!(two.output("tool"), "3 6\n");
    for (from, to, says) in
        [("u64 = 1", "u64 = 5", "7 6\n"), ("into() * 2", "into() * 4", "7 12\n"), ("a + b", "a + b + 1", "8 12\n")]
    {
        // Whoever comes second finds what the first one has made.
        for worktree in [&two, &one] {
            worktree.edit("leaf/src/lib.rs", from, to);
            build(worktree, "build");
            assert_eq!(worktree.output("tool"), says, "{to}");
        }
    }
}

/// What others have already seen is in two files then, and rustc refuses one with the hash of another version.
#[test]
fn an_edit_that_others_do_not_see_changes_nothing_for_them() {
    if is_before(100) {
        return;
    }
    let desk = Desk::new();
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    quick(&one);
    for (from, to, says) in [("add(b)", "add(b + 40)", "43 "), ("add(b + 40)", "add(b + 50)", "53 ")] {
        one.edit("leaf/src/lib.rs", from, to);
        assert_eq!(quick(&one), ["leaf"]);
        assert!(one.output("tool").starts_with(says));
    }
    two.edit("leaf/src/lib.rs", "add(b)", "add(b + 50)");
    assert_eq!(quick(&two), [""; 0]);
    assert!(two.output("tool").starts_with("53 "));
    // One that they see, and back to what rustc makes.
    one.edit("leaf/src/lib.rs", "pub fn add(", "#[inline]\npub fn add(");
    assert_eq!(quick(&one), ["leaf", "mid", "tool"]);
    one.edit("leaf/src/lib.rs", "b + 50", "b + 60");
    build(&one, "build -p tool");
    assert!(one.output("tool").starts_with("63 "));
}

/// The compiler makes all of them at once, and only the one for Rust has a stub.
#[test]
fn a_library_for_other_languages_too_is_shared() {
    if is_before(100) {
        return;
    }
    let desk = Desk::with(&[
        ("Cargo.toml", "[workspace]\nmembers = ['leaf', 'both', 'tool']\nresolver = '2'\n"),
        (
            "both/Cargo.toml",
            &package(
                "both",
                "[lib]\ncrate-type = ['staticlib', 'cdylib', 'rlib']\n\n[dependencies]\nleaf = { path = '../leaf' }",
            ),
        ),
        ("both/src/lib.rs", "#[no_mangle]\npub extern \"C\" fn asked() -> u64 {\n    leaf::add(40, 1)\n}\n"),
        ("tool/Cargo.toml", &package("tool", "[dependencies]\nboth = { path = '../both' }")),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{}\", both::asked());\n}\n"),
    ]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    assert_eq!(build(&one, "build"), ["both", "leaf", "tool"]);
    assert_eq!(build(&two, "build"), [""; 0]);
    assert_eq!(two.output("tool"), "41\n");
    two.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 1)");
    build(&two, "build");
    assert_eq!(two.output("tool"), "42\n");
}
