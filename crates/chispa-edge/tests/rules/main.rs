//! Each rule, with the smallest edit that shows it.

mod bodies;
mod code;
mod files;
mod imports;
mod macros;
mod names;
mod places;
mod types;
mod version;

use chispa_edge::{Compile, Edge, File, Summary, edge};

/// What an edit leaves as it was.
#[derive(Debug, PartialEq)]
enum Same {
    /// rustc does not have to start.
    Code,
    /// It has to, but only for this crate.
    Interface,
    Nothing,
}

const LIBRARY: Compile<'static> = Compile {
    is_test: false,
    has_macros: false,
    shows_everything: false,
    externs: &["cfg_if", "linked"],
    is_stable: false,
};

/// The digests of a crate, given the name of each file and what it holds.
fn digests(files: &[(&str, &str)], compile: &Compile<'_>) -> Edge {
    let summaries: Vec<_> = files.iter().map(|(_, text)| Summary::of(text.as_bytes())).collect();
    let files: Vec<_> = files.iter().zip(&summaries).map(|((name, _), summary)| File { name, summary }).collect();
    edge(&files, compile).unwrap()
}

fn compare(before: &Edge, after: &Edge) -> Same {
    assert!(before.placed != after.placed || before.code == after.code, "it is in the same place and is not the same");
    match (before.code == after.code, before.interface == after.interface) {
        (true, true) => Same::Code,
        (true, false) => panic!("the code is the same and others see something else"),
        (false, true) => Same::Interface,
        (false, false) => Same::Nothing,
    }
}

/// Compares two versions of a library of one file.
fn edit(before: &str, after: &str) -> Same {
    let digests = |text| digests(&[("src/lib.rs", text)], &LIBRARY);
    compare(&digests(before), &digests(after))
}

/// Checks several versions of the same text, where each edit changes `1` to `2`.
fn check(expected: Same, texts: &[&str]) {
    for text in texts {
        assert!(text.contains('1') && !text.contains('2'), "{text}");
        assert_eq!(edit(text, &text.replace('1', "2")), expected, "{text}");
    }
}
