//! Clippy is rustc with an opinion. The opinion depends on more than the code, and it does not say on what.

use std::fs;

use chispa_cache::{Entry, Journal};

use crate::desk::{Built, Desk, Worktree, is_before, shares_everything, wait_for};

/// Clippy thinks that this should be `is_empty`.
const BLANK: &str = "pub fn is_blank(text: &str) -> bool {\n    text.len() == 0\n}\n";
/// And if somebody asks for it, that this has too many arguments.
const MANY: &str = "pub fn sum(a: u8, b: u8, c: u8) -> u8 {\n    a + b + c\n}\n";
/// All but the two that have their own directory inside.
const TOOL: [&str; 6] = ["build_script_build", "generated", "leaf", "mac", "mid", "tool"];

fn desk() -> Desk {
    Desk::with(&[
        (
            "leaf/src/parser.rs",
            &format!(
                "pub fn largest(xs: &[u64]) -> Option<u64> {{\n    \
        xs.iter().copied().max()\n}}\n\n{BLANK}\n{MANY}"
            ),
        ),
        (
            "leaf/src/lib.rs",
            "mod parser;\npub use parser::*;\n\n\
        pub fn add(a: u64, b: u64) -> u64 {\n    a + b\n}\n\npub fn this_file() -> &'static str {\n    file!()\n}\n",
        ),
    ])
}

#[track_caller]
fn clippy(worktree: &Worktree, lints: &str) -> Built {
    let built = worktree.run(worktree.clippy("-p tool", lints));
    assert!(built.success, "{}", built.said);
    built
}

/// The last time that a crate went through the cache.
fn last(desk: &Desk, what: &str) -> Entry {
    Journal::new(&desk.path("cache")).entries().into_iter().rfind(|it| it.what == what).unwrap()
}

#[test]
fn what_it_says_in_one_worktree_it_says_in_all() {
    let desk = desk();
    let one = clippy(&desk.worktree("one"), "");
    assert_eq!(one.compiled, TOOL);
    let two = clippy(&desk.worktree("two"), "");
    assert_eq!(two.compiled, [""; 0]);
    assert!(two.started == 0 || !shares_everything() || is_before(79), "it does not even start: {two:?}");
    for built in [&one, &two] {
        assert!(built.said.contains("clippy::len_zero"), "{}", built.said);
        assert!(built.said.contains("--> leaf/src/parser.rs:6:5"), "{}", built.said);
        assert_eq!(built.said.matches("len_zero").count(), one.said.matches("len_zero").count());
    }
}

#[test]
fn a_check_is_something_else() {
    let desk = desk();
    clippy(&desk.worktree("one"), "");
    let two = desk.worktree("two");
    let checked = two.run(two.cargo("check -p tool"));
    assert_eq!(checked.compiled, TOOL, "what Clippy made is not what rustc makes");
    assert!(!checked.said.contains("len_zero"), "{}", checked.said);
    assert!(clippy(&two, "").said.contains("len_zero"));
}

#[test]
fn what_does_not_please_it_can_be_an_error() {
    let desk = desk();
    for name in ["one", "two"] {
        let worktree = desk.worktree(name);
        let strict = worktree.run(worktree.clippy("-p tool", "-D warnings"));
        assert!(!strict.success && strict.said.contains("len_zero"), "{}", strict.said);
        worktree.edit("leaf/src/parser.rs", "text.len() == 0", "text.is_empty()");
        let right = worktree.run(worktree.clippy("-p tool", "-D warnings"));
        assert!(right.success, "{}", right.said);
        assert!(name == "one" || right.compiled == [""; 0], "{:?}", right.compiled);
    }
}

/// Each change is made in a worktree of its own. The one without any goes on having what the first one made.
#[test]
fn whatever_changes_its_opinion_counts() {
    let desk = desk();
    clippy(&desk.worktree("first"), "");
    let threshold = "too-many-arguments-threshold = 2\n";
    let look = |name: &str, change: &dyn Fn(&Worktree), lints: &str, variable: Option<(&str, &str)>| {
        let worktree = desk.worktree(name);
        change(&worktree);
        let mut cargo = worktree.clippy("-p tool", lints);
        cargo.envs(variable);
        let built = worktree.run(cargo);
        assert!(built.success, "{name}: {}", built.said);
        built
    };
    let nothing = |_: &Worktree| {};
    let is_new = |built: &Built| built.compiled.has("leaf") && built.said.contains("too_many_arguments");

    for file in ["clippy.toml", ".clippy.toml", "leaf/clippy.toml"] {
        let name = file.replace(['/', '.'], "-");
        let built = look(&format!("with{name}"), &|it| it.write(file, threshold), "", None);
        assert!(is_new(&built), "{file}: {}", built.said);
        let again = look(&format!("again{name}"), &|it| it.write(file, threshold), "", None);
        assert!(again.compiled == [""; 0] && again.said.contains("too_many_arguments"), "{file}: {}", again.said);
        let other = look(&format!("other{name}"), &|it| it.write(file, "too-many-arguments-threshold = 9\n"), "", None);
        assert!(other.compiled.has("leaf") && !other.said.contains("too_many_arguments"), "{file}: {}", other.said);
    }
    let conf = |it: &Worktree| it.write("conf/clippy.toml", threshold);
    assert!(is_new(&look("variable", &conf, "", Some(("CLIPPY_CONF_DIR", "conf")))));

    let pedantic = look("pedantic", &nothing, "-W clippy::must_use_candidate", None);
    assert!(pedantic.compiled.has("leaf") && pedantic.said.contains("must_use"), "{}", pedantic.said);
    let without_links = look("links", &nothing, "", Some(("CLIPPY_DISABLE_DOCS_LINKS", "1")));
    assert!(without_links.compiled.has("leaf") && !without_links.said.contains("https://"), "{}", without_links.said);

    let same = look("same", &nothing, "", None);
    assert_eq!(same.compiled, [""; 0]);
    assert!(!same.said.contains("too_many_arguments") && same.said.contains("https://"), "{}", same.said);
}

/// It looks up to the root of the disk, and what is above a worktree is not in the repository.
#[test]
fn a_configuration_above_the_worktree_counts() {
    let desk = desk();
    clippy(&desk.worktree("some/one"), "");
    fs::create_dir(desk.path("others")).unwrap();
    fs::write(desk.path("others/clippy.toml"), "too-many-arguments-threshold = 2\n").unwrap();
    let two = clippy(&desk.worktree("others/two"), "");
    assert!(two.compiled.has("leaf") && two.said.contains("too_many_arguments"), "{}", two.said);
    assert_eq!(clippy(&desk.worktree("some/three"), "").compiled, [""; 0]);
}

/// The lints about packages run Cargo, which reads much more than what anybody tells us.
#[test]
fn what_it_asks_cargo_is_not_shared() {
    let desk = desk();
    let one = clippy(&desk.worktree("one"), "-W clippy::cargo");
    assert!(one.said.contains("package `leaf` is missing"), "{}", one.said);
    let two = desk.worktree("two");
    two.edit("leaf/Cargo.toml", "edition = '2021'\n", "edition = '2021'\ndescription = 'A leaf.'\n");
    let two = clippy(&two, "-W clippy::cargo");
    assert_eq!(two.compiled, TOOL);
    let why = last(&desk, "mid").unshared.unwrap();
    assert!(why.contains("/cargo") || !shares_everything(), "{why}");
    assert!(!two.said.contains("package `leaf` is missing `package.description`"), "{}", two.said);
}

#[test]
fn only_the_packages_that_somebody_names_have_to_please_it() {
    let desk = desk();
    let one = clippy(&desk.worktree("one"), "--no-deps");
    assert!(!one.said.contains("len_zero"), "{}", one.said);
    let two = desk.worktree("two");
    let named = two.run(two.clippy("-p leaf", "--no-deps"));
    assert!(named.compiled.has("leaf") && named.said.contains("len_zero"), "{}", named.said);
}

#[test]
fn the_first_edit_in_a_new_worktree_starts_from_what_it_remembers_in_another() {
    if is_before(88) {
        return;
    }
    let desk = desk();
    let run = |worktree: &Worktree| {
        let mut cargo = worktree.clippy("-p leaf", "");
        let built = worktree.run(cargo.env("CHISPA_SESSION_COST", "0"));
        assert!(built.success, "{}", built.said);
        built
    };
    run(&desk.worktree("one"));
    let records = desk.path("cache/edits/records");
    wait_for(|| records.exists() && desk.is_written_in("cache/edits/records", "dep-graph.bin"));
    let two = desk.worktree("two");
    two.edit("leaf/src/lib.rs", "a + b", "if b == 0 { return a; } else { return a + b; }");
    let built = run(&two);
    assert!(last(&desk, "leaf").resumed);
    assert!(built.said.contains("needless_return") && built.said.contains("len_zero"), "{}", built.said);
}
