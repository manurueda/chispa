//! What an edit changes, and what it leaves as it was. rustc says what is in the object files.

use crate::kit::Desk;

/// A program where each test reaches something in another way. An optimizer does not know what comes out of a
/// `black_box`, so it cannot do the work of a test and leave nothing of what the test reaches.
const PROGRAM: &str = r#"
use std::fmt::Display;
use std::hint::black_box;

fn plain() -> u32 { black_box(1) }
fn given() -> u32 { black_box(2) }
fn call(it: fn() -> u32) -> u32 { it() }

trait Shape { fn area(&self) -> u32; }
struct Square(u32);
impl Shape for Square { fn area(&self) -> u32 { self.0 * self.0 } }
struct Circle(u32);
impl Shape for Circle { fn area(&self) -> u32 { self.0 * self.0 * 3 } }
fn largest(all: &[Box<dyn Shape>]) -> u32 { all.iter().map(|it| it.area()).max().unwrap() }

fn shown<T: Display>(it: T) -> String { format!("<{it}>") }

static TABLE: [u32; 4] = [10, 20, 30, 40];
fn at(place: usize) -> u32 { TABLE[place] }

struct Bye;
impl Drop for Bye { fn drop(&mut self) { black_box(5_u8); } }
fn fails() { let _bye = Bye; panic!("no"); }

mod tests {
    use super::*;

    #[test] fn calls() { assert_eq!(plain(), 1); }
    #[test] fn gives() { assert_eq!(call(given), 2); }
    #[test] fn looks_in_a_table_of_functions() { assert_eq!(largest(&[Box::new(Square(black_box(2)))]), 4); }
    #[test] fn is_generic() { assert_eq!(shown(black_box(7_u32)), "<7>"); }
    #[test] fn reads() { assert_eq!(at(black_box(1)), 20); }
    #[test] #[should_panic(expected = "no")] fn panics() { fails(); }
    #[test] fn reaches_nothing() {}
}
"#;

/// Each edit, and the tests that it changes.
const EDITS: [(&str, &str, &str); 12] = [
    ("black_box(1) }", "black_box(1) | black_box(0) }", "tests::calls"),
    ("black_box(2) }", "black_box(2) | black_box(0) }", "tests::gives"),
    ("self.0 * self.0 }", "self.0 + self.0 }", "tests::looks_in_a_table_of_functions"),
    // Nobody makes a circle.
    ("self.0 * self.0 * 3", "self.0 * self.0 * 4", ""),
    ("\"<{it}>\"", "\"[{it}]\"", "tests::is_generic"),
    ("30, 40]", "30, 41]", "tests::reads"),
    ("black_box(5_u8)", "black_box(6_u8)", "tests::panics"),
    ("panic!(\"no\")", "panic!(\"not\")", "tests::panics"),
    ("expected = \"no\"", "expected = \"n\"", "tests::panics"),
    ("#[test] fn reaches_nothing() {}", "#[test] #[ignore] fn reaches_nothing() {}", "tests::reaches_nothing"),
    ("#[test] fn reaches_nothing() {}", "", ""),
    (
        "#[test] fn reaches_nothing() {}",
        "#[test] fn reaches_nothing() {} #[test] fn a() {} #[test] fn z() {}",
        "tests::a tests::z",
    ),
];

/// Checks that something changes nothing, however it is compiled.
fn changes_nothing(source: &str) {
    for desk in [Desk::new(&[]), Desk::incremental(), Desk::new(&["-Copt-level=3"])] {
        let passed = desk.groups(PROGRAM).unwrap();
        assert_eq!(desk.changed(&passed, source), "");
    }
}

#[test]
fn an_edit_changes_only_the_tests_that_can_reach_it() {
    // What is optimized can be anywhere, and then more tests change.
    for desk in [Desk::new(&[]), Desk::incremental()] {
        let passed = desk.groups(PROGRAM).unwrap();
        assert_eq!(passed.len(), 7, "each test is alone: {passed:?}");
        for (before, after, tests) in EDITS {
            assert!(PROGRAM.contains(before), "{before}");
            assert_eq!(desk.changed(&passed, &PROGRAM.replace(before, after)), tests, "{before} -> {after}");
        }
    }
}

#[test]
fn an_edit_always_changes_the_tests_that_reach_it() {
    for flag in ["-Copt-level=3", "-Copt-level=0"] {
        let desk = Desk::new(&[flag]);
        let passed = desk.groups(PROGRAM).unwrap();
        for (before, after, tests) in EDITS {
            let changed = desk.changed(&passed, &PROGRAM.replace(before, after));
            let missing: Vec<_> = tests.split_whitespace().filter(|it| !changed.contains(it)).collect();
            assert!(missing.is_empty(), "{flag}: {before} -> {after} does not change {missing:?}, only {changed}");
        }
    }
}

#[test]
fn the_same_source_changes_nothing() {
    changes_nothing(PROGRAM);
}

#[test]
fn a_comment_that_moves_no_line_changes_nothing() {
    changes_nothing(&PROGRAM.replace("black_box(1) }", "black_box(1) } // One."));
}
