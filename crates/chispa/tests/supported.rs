//! What the documents say is supported, next to what the code goes by and what the tests run with.

use chispa_cache::{NEWEST_RUST, OLDEST_RUST};
use chispa_engine::{NEWEST_CARGO, OLDEST_CARGO};
use chispa_snapshot::NEWEST_RUSTUP;

/// The versions in the row about a program: the first one, and the last.
fn versions(program: &str) -> [&'static str; 2] {
    let table = include_str!("../../../docs/supported.md");
    let row = table.lines().find_map(|it| it.strip_prefix(&format!("| `{program}` | ")));
    let cells: Vec<_> = row.unwrap_or_else(|| panic!("there is no row about {program}")).split(" | ").collect();
    [cells[0], cells[1]]
}

#[test]
fn the_documents_have_the_versions_that_the_code_goes_by() {
    let [oldest, newest] = [OLDEST_RUST, NEWEST_RUST].map(|it| format!("1.{it}"));
    assert_eq!(versions("rustc"), [&oldest, &newest]);
    assert_eq!(versions("cargo"), [OLDEST_CARGO, NEWEST_CARGO].map(|it| format!("1.{it}")));
    assert_eq!(versions("rustup")[1], format!("{}.{}", NEWEST_RUSTUP.0, NEWEST_RUSTUP.1));
    let readme = include_str!("../../../README.md");
    assert!(readme.contains(&format!("Rust {oldest} to {newest}")));
}

/// Without that, nobody could say that they are supported.
#[test]
fn the_tests_run_with_the_oldest_and_with_the_newest() {
    let ours = include_str!("../../../rust-toolchain.toml");
    assert!(ours.contains(&format!("\nchannel = \"1.{NEWEST_RUST}.")));
    let every_change = include_str!("../../../.github/workflows/rust.yml");
    assert!(every_change.contains(&format!("CHISPA_OLDER_RUST: 1.{OLDEST_RUST}.")));
}
