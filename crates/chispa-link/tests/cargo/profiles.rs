//! What people ask of rustc in a profile or with flags. Each thing changes what it asks of the linker.

use crate::project::{KNOWN, Project};

const MAIN: &str = r#"
fn main() {
    println!("{} {:?}", middle::total(&[3, 4]), low::sorted(vec!["b", "a"]));
    if std::env::args().nth(1).is_some() {
        middle::fail()
    }
}

#[test]
fn it_is_right() {
    assert_eq!(middle::total(&[3, 4]), 7);
}

#[test]
#[should_panic(expected = "middle fails")]
fn it_fails() {
    middle::fail()
}
"#;

const MIDDLE: &str = "pub fn total(items: &[u64]) -> u64 { low::sorted(items.to_vec()).iter().sum() }\n\
    pub fn fail() -> ! { low::call(&mut || panic!(\"middle fails\")); unreachable!() }\n";

const LOW: &str = "use std::collections::BTreeSet;\n\n\
    pub fn sorted<T: Ord>(items: Vec<T>) -> Vec<T> {\n    \
    items.into_iter().collect::<BTreeSet<_>>().into_iter().collect()\n}\n\n\
    pub fn call(f: &mut dyn FnMut()) { f() }\n";

/// Builds a program and its tests, and says why it was linked as rustc asks if it was.
#[track_caller]
fn reason(profile: &str, flags: &str) -> Option<String> {
    let mut project = Project::new(
        "app,middle",
        &[
            ("Cargo.toml", &format!("[profile.dev]\n{profile}\n")),
            ("app/Cargo.toml", "[dependencies]\nlow.path = '../low'\nmiddle.path = '../middle'\n"),
            ("app/src/main.rs", MAIN),
            ("middle/Cargo.toml", "[dependencies]\nlow.path = '../low'\n"),
            ("middle/src/lib.rs", MIDDLE),
            ("low/Cargo.toml", ""),
            ("low/src/lib.rs", LOW),
        ],
    );
    project.flags = flags.into();
    let program = project.build("run --quiet -p app");
    let said = project.compare(|linker| project.cargo(linker, "run --quiet -p app -- fail"));
    assert!(!said.status.success() && said.errors.contains("middle fails"), "{said:?}");
    let tests = project.build("test --quiet -p app -- --test-threads=1");
    assert_eq!(program.reason("app"), tests.reason("app"));
    program.reason("app").map(str::to_owned)
}

#[test]
fn optimized_code_can_be_shared() {
    assert_eq!(reason("opt-level = 3", "").is_none(), KNOWN);
}

#[test]
fn a_program_that_ends_at_the_first_panic_can_be_shared() {
    assert_eq!(reason("panic = 'abort'", "").is_none(), KNOWN);
}

#[test]
fn a_program_without_names_can_be_shared() {
    assert_eq!(reason("strip = true\ndebug = 0", "").is_none(), KNOWN);
}

#[test]
fn a_program_without_debug_information_can_be_shared() {
    assert_eq!(reason("debug = 0", "-Clink-arg=-Wl,-S").is_none(), KNOWN);
}

#[test]
fn a_program_with_its_debug_information_apart_can_be_shared() {
    assert_eq!(reason("split-debuginfo = 'packed'", "").is_none(), KNOWN);
}

#[test]
fn what_we_do_not_know_is_linked_as_rustc_asks() {
    for (profile, flags, expected) in [
        ("lto = 'thin'", "", "the standard library"),
        ("", "-Cprefer-dynamic", ".dylib"),
        ("", "-Cinstrument-coverage", "__LLVM_COV"),
    ] {
        let reason = reason(profile, flags).unwrap();
        assert!(!KNOWN || reason.contains(expected), "{reason}");
    }
}
