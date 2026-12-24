//! What a worktree gets from the others.

use std::collections::BTreeSet;
use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_cache::{Journal, Outcome};

use crate::desk::{ALL, Desk, Worktree, files, is_before, shares_everything};

#[test]
fn a_second_worktree_compiles_only_what_has_its_directory_inside() {
    let desk = Desk::new();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    assert_eq!(one.build("build"), ALL);
    assert_eq!(two.build("build"), ["app", "here"]);
    for worktree in [&one, &two] {
        assert_eq!(worktree.build("build"), [""; 0], "nothing changed, so Cargo asks for nothing");
        let output = worktree.output("app");
        assert!(output.contains(&format!("dir={}", worktree.path.join("here").display())), "{output}");
        assert!(output.contains("file=leaf/src/lib.rs"), "{output}");
        worktree.output("tool");
    }
}

/// `make` makes the worktrees.
#[cfg(target_os = "macos")]
fn check_a_program_has_its_debug_information(make: impl for<'a> Fn(&'a Desk, &str) -> Worktree<'a>) {
    let main = "fn main() {\n    fail();\n}\n\nfn fail() {\n    leaf::add(u64::MAX, 1);\n}\n";
    let desk = Desk::with(&[("tool/src/main.rs", main)]);
    let (one, two) = (make(&desk, "one"), make(&desk, "two"));
    one.build("build -p tool");
    assert_eq!(two.build("build -p tool"), [""; 0]);
    fs::remove_dir_all(one.path.join("target").canonicalize().unwrap()).unwrap();
    fs::remove_dir_all(&one.path).unwrap();
    let mut program = Command::new(two.path.join("target/debug/tool"));
    // `cargo test` runs programs in the directory of their package, so relative paths would not do.
    let output = program.env("RUST_BACKTRACE", "1").current_dir(two.path.join("leaf")).output().unwrap();
    let said = String::from_utf8(output.stderr).unwrap();
    // The message before it also says where it was, without any debug information.
    let (_, backtrace) = said.split_once("stack backtrace:").unwrap();
    for place in ["leaf/src/lib.rs:5", "tool/src/main.rs:6", "tool/src/main.rs:2"] {
        assert!(backtrace.contains(place), "{place} is not in {said}");
    }
}

#[test]
#[cfg(target_os = "macos")]
fn a_program_has_its_debug_information_in_its_own_worktree() {
    check_a_program_has_its_debug_information(Desk::worktree);
}

/// The compiler gives the linker the paths without links of some of the libraries.
#[test]
#[cfg(target_os = "macos")]
fn a_program_has_its_debug_information_behind_a_link_too() {
    check_a_program_has_its_debug_information(Desk::worktree_with_a_link);
}

#[test]
fn it_does_not_matter_where_the_target_directory_is() {
    // The usual one, one next to the sources, one of its own for everybody, one of many inside, and one behind a link.
    let places = [
        ("usual", "usual/target"),
        ("beside/source", "beside/target"),
        ("far", "all/of/them"),
        ("in", "in/out/2"),
        ("linked", "link/target"),
    ];
    for first in 0..places.len() {
        let desk = Desk::new();
        fs::create_dir(desk.path("disk")).unwrap();
        symlink("disk", desk.path("link")).unwrap();
        for (at, (sources, target)) in places.iter().cycle().skip(first).take(places.len()).enumerate() {
            let (worktree, target) = (desk.worktree(sources), desk.path(target));
            let mut cargo = worktree.cargo("build -p tool");
            let built = worktree.run(cargo.env("CARGO_TARGET_DIR", &target));
            assert!(built.success, "{}", built.said);
            let expected: &[&str] = &["build_script_build", "generated", "leaf", "mac", "mid", "tool"];
            assert_eq!(built.compiled, if at == 0 { expected } else { &[] }, "{sources} after {}", places[first].0);
            let output = Command::new(target.join("debug/tool")).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&output.stdout), "3 [1, 2] leaf/src/lib.rs\n");
        }
    }
}

#[test]
fn a_worktree_can_have_any_name() {
    let desk = Desk::new();
    assert_eq!(desk.worktree("a name").build("build"), ALL);
    for name in ["it's #2, ñ=1", "$HOME", "a\\b", "[c]*"] {
        let worktree = desk.worktree(name);
        assert_eq!(worktree.build("build"), ["app", "here"], "{name}");
        worktree.output("app");
        assert_eq!(worktree.build("build"), [""; 0], "{name}");
        worktree.edit("leaf/src/parser.rs", ".max()", ".min()");
        worktree.build("build");
        assert!(worktree.output("app").contains("Some(1)"), "{name}");
    }
}

#[test]
fn a_check_is_shared_like_a_build() {
    let desk = Desk::new();
    desk.worktree("one").build("check --all-targets");
    let two = desk.worktree("two");
    assert_eq!(two.build("check --all-targets"), ["app", "app", "here", "here"]);
    two.edit("mid/src/lib.rs", "x: u64", "x: u8");
    let built = two.run(two.cargo("check"));
    assert!(!built.success && built.said.contains("E0308"), "{}", built.said);
}

#[test]
fn what_one_worktree_edits_the_others_get() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    one.build("build -p tool");
    let edit = |worktree: &Worktree| worktree.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    edit(&one);
    assert_eq!(one.build("build -p tool"), ["leaf", "mid", "tool"]);
    let two = desk.worktree("two");
    edit(&two);
    // Programs are large and linked at every edit, so only the first one of a worktree is kept.
    assert_eq!(two.build("build -p tool"), ["tool"]);
    assert_eq!(desk.worktree("three").build("build -p tool"), [""; 0], "what there was is still there");
    two.output("tool");
}

#[test]
fn a_new_worktree_does_not_even_start_the_compiler() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    assert!(one.run(one.cargo("build -p tool")).started > 6, "Cargo also asks some questions");
    let two = desk.worktree("two");
    let built = two.run(two.cargo("build -p tool"));
    assert!(built.success, "{}", built.said);
    // Until 1.78 Cargo starts it without us, to ask for its version.
    assert!(built.started == 0 || !shares_everything() || is_before(79), "{built:?}");
    fs::write(desk.path("toolchain/lib/librustc_driver.dylib"), "1.100.2").unwrap();
    let three = desk.worktree("three");
    assert!(three.run(three.cargo("build -p tool")).started > 6, "another compiler has other answers");
}

#[test]
fn a_source_that_only_looks_newer_costs_nothing() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    one.build("build -p tool");
    // Cargo deletes the other half of a library, the code, before it asks for it again.
    let is_metadata = |it: &PathBuf| it.to_string_lossy().contains("/libleaf-") && it.extension().unwrap() == "rmeta";
    let metadata = files(one.path.join("target/debug")).into_iter().find(is_metadata).unwrap();
    let inode = || fs::metadata(&metadata).unwrap().ino();
    let before = inode();
    // As after going to another branch and back.
    for file in ["leaf/src/lib.rs", "mid/src/lib.rs"] {
        one.write(file, &one.read(file));
    }
    assert_eq!(one.build("build -p tool"), [""; 0]);
    assert_eq!(inode(), before, "it is the same file, and not even a copy was made");
    assert_eq!(one.run(one.cargo("build -p tool")).said.matches("Compiling").count(), 0, "Cargo is satisfied");
}

#[test]
fn with_a_rust_that_nobody_here_knows_everybody_compiles_everything() {
    let desk = Desk::new();
    // The same compiler, which says that it is from years later.
    let (real, later) = (Path::new(env!("CARGO")).with_file_name("rustc"), desk.path("later/rustc"));
    let real = real.display();
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = -vV ] || exec '{real}' \"$@\"\n'{real}' -vV | sed 's/^release: .*/release: 1.999.0/'\n"
    );
    fs::create_dir(desk.path("later")).unwrap();
    fs::write(&later, script).unwrap();
    fs::set_permissions(&later, Permissions::from_mode(0o755)).unwrap();
    for worktree in [desk.worktree("one"), desk.worktree("two")] {
        let mut cargo = worktree.cargo("build -p tool");
        let built = worktree.run(cargo.env("REAL_RUSTC", &later));
        assert!(built.success, "{}", built.said);
        assert_eq!(built.compiled, ["build_script_build", "generated", "leaf", "mac", "mid", "tool"]);
        worktree.output("tool");
    }
    let entries = Journal::new(&desk.path("cache")).entries();
    assert_eq!(entries.len(), 12);
    for entry in entries {
        assert_eq!(entry.outcome, Outcome::Alone);
        assert_eq!(entry.unshared.as_deref(), Some("this is Rust 1.999, and we know those from 1.78 to 1.100"));
    }
}

#[test]
fn a_compiler_that_is_only_a_name_is_looked_for_in_the_path() {
    let desk = Desk::new();
    let build = |name: &str| {
        let worktree = desk.worktree(name);
        let mut cargo = worktree.cargo("build -p mid");
        // It is what Cargo has when nobody installed it with rustup.
        let tools = [desk.path("toolchain/bin")].into_iter();
        let path =
            std::env::join_paths(tools.chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
        worktree.run(cargo.env("RUSTC", "rustc").env("PATH", path)).compiled
    };
    assert_eq!(build("one"), ["leaf", "mac", "mid"]);
    assert_eq!(build("two"), [""; 0]);
}

#[test]
fn a_test_without_the_harness_is_shared_like_any_other() {
    let manifest = "[package]\nname = 'leaf'\nversion = '0.1.0'\nedition = '2021'\n\n\
        [[test]]\nname = 'own'\nharness = false\n";
    let test = "fn main() {\n    assert!(cfg!(test) && leaf::add(1, 1) == 2);\n    println!(\"it works\");\n}\n";
    let desk = Desk::with(&[("leaf/Cargo.toml", manifest), ("leaf/tests/own.rs", test)]);
    assert_eq!(desk.worktree("one").build("test -p leaf"), ["leaf", "leaf", "own"]);
    let two = desk.worktree("two");
    assert_eq!(two.build("test -p leaf"), [""; 0]);
    let output = two.cargo("test -p leaf --test own").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "it works\n");
}

#[test]
fn edits_do_not_take_the_place_of_what_everybody_uses() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    one.build("build -p tool");
    let shared = || files(desk.path("cache/store")).into_iter().collect::<BTreeSet<_>>();
    let before = shared();
    for n in 0..4 {
        one.edit("leaf/src/parser.rs", "xs.iter()", &format!("xs.iter().skip({n})"));
        assert_eq!(one.build("build -p tool"), ["leaf", "mid", "tool"]);
    }
    assert_eq!(shared(), before, "they have a place of their own");
    // Whoever edits a large crate all day does not pay for all the times before.
    for file in files(desk.path("cache")).into_iter().filter(|it| it.iter().any(|it| it == "records")) {
        let lines = fs::read_to_string(&file).unwrap().lines().count();
        assert_eq!(lines, 1, "{}", file.display());
    }
}

#[test]
fn the_journal_says_what_it_costs_to_compile_what_is_not_shared() {
    let desk = Desk::with(&[("mid/src/lib.rs", "pub fn next(x: u64) -> u64 {\n    leaf::missing(x)\n}\n")]);
    let one = desk.worktree("one");
    let built = one.run(one.cargo("build -p mid").env("RUSTFLAGS", "-Cremark=none"));
    assert!(!built.success && built.said.contains("missing"), "{}", built.said);
    let entries = Journal::new(&desk.path("cache")).entries();
    for (what, outcome) in [("leaf", Outcome::Alone), ("mid", Outcome::Failed)] {
        let entry = entries.iter().find(|it| it.what == what).unwrap();
        assert_eq!((entry.outcome, entry.unshared.as_deref()), (outcome, Some("unknown option -Cremark")));
        assert!(entry.cost > 0 && entry.took > 0, "{entry:?}");
    }
}

#[test]
fn the_journal_says_why_something_was_compiled() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    one.build("build -p tool");
    one.edit("leaf/src/parser.rs", ".max()", ".min()");
    one.build("build -p tool");
    desk.worktree("two").build("build -p here");
    desk.worktree("three").build("build -p here");
    let entries = Journal::new(&desk.path("cache")).entries();
    let last = |what: &str| entries.iter().rfind(|it| it.what == what).unwrap();
    let why = |what: &str| last(what).why.as_deref().unwrap_or_default();
    assert_eq!(why("leaf"), "leaf/src/parser.rs changed", "{entries:#?}");
    assert_eq!(why("mid"), "the library leaf changed");
    assert_eq!(why("here"), "it has its own directory inside", "{entries:#?}");
    assert_eq!((last("leaf").outcome, last("here").outcome), (Outcome::Kept, Outcome::Tied));
    assert_eq!(
        entries.iter().find(|it| it.what == "leaf").unwrap().why.as_deref(),
        Some("nobody had compiled this yet")
    );
}
