//! What the documents say is supported, next to what the code goes by and what the tests run with.

use chispa_cache::{NEWEST_RUST, OLDEST_RUST};
use chispa_engine::{NEWEST_CARGO, OLDEST_CARGO};
use chispa_snapshot::NEWEST_RUSTUP;

/// What the row about a program begins with: the first version, the last one, and when somebody looked at that.
fn row(program: &str) -> [&'static str; 3] {
    let table = include_str!("../../../docs/supported.md");
    let row = table.lines().find_map(|it| it.strip_prefix(&format!("| `{program}` | ")));
    let cells: Vec<_> = row.unwrap_or_else(|| panic!("there is no row about {program}")).split(" | ").collect();
    [cells[0], cells[1], cells[2]]
}

fn versions(program: &str) -> [&'static str; 2] {
    let [oldest, newest, _] = row(program);
    [oldest, newest]
}

/// Whoever raises our numbers has written down what they found, and when.
#[test]
fn the_dates_are_those_of_what_somebody_found() {
    for (program, newest) in [("rustc", NEWEST_RUST), ("cargo", NEWEST_CARGO)] {
        let found = include_str!("../../../docs/new-rust.md");
        let read = found.split_once(&format!("\n### 1.{newest}\n\nRead on ")).map(|it| it.1);
        let date = row(program)[2];
        assert!(read.is_some_and(|it| it.starts_with(&format!("{date},"))), "{program}: nobody read it on {date}");
    }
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

/// What we say of the compilers of others is about the releases that we have tried, and no others.
#[test]
fn the_page_about_the_engines_has_the_releases_that_the_script_brings() {
    let page = include_str!("../../../docs/engines.md");
    let script = include_str!("../../../scripts/engine.sh");
    for (engine, before, after) in
        [("Ohm", "/ohm-", "/"), ("Forge", " --version v", "\n"), ("rustc with Cranelift", "day=", "\n")]
    {
        let brought = script.split_once(before).and_then(|it| it.1.split_once(after)).map(|it| it.0);
        let row = page.lines().find(|it| it.starts_with(&format!("| [**{engine}**]("))).unwrap();
        let release = row.split(" | ").nth(1).unwrap();
        assert!(brought.is_some_and(|it| release.contains(it)), "{engine}: {release}, and the script has {brought:?}");
    }
}

/// Without that, nobody could say that they are supported.
#[test]
fn the_tests_run_with_the_oldest_and_with_the_newest() {
    let ours = include_str!("../../../rust-toolchain.toml");
    let every_change = include_str!("../../../.github/workflows/tests.yml");
    let is_ours = |minor: u32| ours.contains(&format!("\nchannel = \"1.{minor}."));
    let takes_its_place = |minor: u32| every_change.contains(&format!(" rust: 1.{minor}."));
    for minor in [OLDEST_CARGO, NEWEST_CARGO, NEWEST_RUST] {
        assert!(is_ours(minor) || takes_its_place(minor), "nobody runs all the tests with 1.{minor}");
    }
    // With an older Cargo nothing of `quick` works, and what is left are the tests of the cache.
    assert!(every_change.contains(&format!("older: 1.{OLDEST_RUST}.")));
    let every_night = include_str!("../../../.github/workflows/referee.yml");
    assert!(every_night.contains(&format!("NEWEST_RUST: 1.{NEWEST_RUST}.")), "the referee hunts with another one");
}
