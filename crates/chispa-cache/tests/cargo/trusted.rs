//! The macros of what Cargo downloads, which we trust where we cannot see them, and those of the person, which we do
//! not.
//!
//! What macros look at is in `macros`, for the machines where we see it.

use std::path::Path;
use std::process::Command;

use chispa_cache::Journal;

use crate::desk::{Compiled, DOWNLOADS, Desk, Worktree, host, is_before, package, shares_everything};

/// Cargo tells a package where it builds only if that one has a build script. So where we cannot watch macros, a
/// download that has one and can get at a macro is compiled in every worktree, and only that one.
#[test]
fn a_download_is_for_everybody_unless_its_macros_know_where_cargo_builds() {
    let gives = "#[proc_macro]\npub fn one(_: proc_macro::TokenStream) -> proc_macro::TokenStream {\n    \
        \"1u64\".parse().unwrap()\n}\n";
    let near = |name: &str| format!("[dependencies]\n{name} = {{ path = '../{name}' }}");
    let downloads = [
        ("gives", "[lib]\nproc-macro = true".to_owned(), gives),
        ("plain", String::new(), "pub const ONE: u64 = 1;\n"),
        ("uses", near("gives"), "pub const TWO: u64 = gives::one!() + 1;\n"),
        ("built", near("plain"), "pub const THREE: u64 = plain::ONE + 2;\n"),
        ("both", near("gives"), "pub const FOUR: u64 = gives::one!() + 3;\n"),
        ("above", near("both"), "pub const FIVE: u64 = both::FOUR + 1;\n"),
    ];
    let mut files: Vec<_> =
        ["built", "both"].map(|it| (format!("{DOWNLOADS}/{it}/build.rs"), "fn main() {}".into())).into();
    for (name, more, source) in downloads {
        files.push((format!("{DOWNLOADS}/{name}/Cargo.toml"), package(name, &more)));
        files.push((format!("{DOWNLOADS}/{name}/src/lib.rs"), source.into()));
    }
    let needs = ["uses", "built", "above"].map(|it| format!("{it} = {{ path = '../{DOWNLOADS}/{it}' }}\n")).concat();
    files.push(("tool/Cargo.toml".into(), package("tool", &format!("[dependencies]\n{needs}"))));
    let tool = "fn main() {\n    println!(\"{} {} {}\", uses::TWO, built::THREE, above::FIVE);\n}\n";
    files.push(("tool/src/main.rs".into(), tool.into()));
    let desk = Desk::with(&files.iter().map(|(file, text)| (&**file, &**text)).collect::<Vec<_>>());
    let build = |name: &str| {
        let worktree = desk.worktree(name);
        let compiled = worktree.build("build -p tool");
        assert_eq!(worktree.output("tool"), "2 3 5\n");
        compiled
    };

    assert!(build("one").has("both"));
    let again = build("two");
    assert_eq!(again.has("both"), !shares_everything(), "{again:?}");
    let entries = Journal::new(&desk.path("cache")).entries();
    let why = entries.into_iter().rfind(|it| it.what == "both").unwrap().unshared.unwrap_or_default();
    assert_eq!(why.contains("know where Cargo builds"), !shares_everything(), "{why}");
    assert!(["plain", "uses", "above"].iter().all(|it| !again.has(it)), "{again:?}");
    // Before 1.100 all the libraries of a profile are together, so this one may find a macro next to what it uses.
    assert!(!again.has("built") || is_before(100), "{again:?}");
}

/// The macros of a download. One of them writes where its library is, as the loader of the system says it.
const DERIVE: &str = r#"
use std::ffi::{CStr, c_char, c_int, c_void};

use proc_macro::TokenStream;

#[repr(C)]
struct Found([*const c_char; 4]);

extern "C" {
    fn dladdr(address: *const c_void, found: *mut Found) -> c_int;
}

#[proc_macro]
pub fn two(_: TokenStream) -> TokenStream {
    "2".parse().unwrap()
}

#[proc_macro]
pub fn place(_: TokenStream) -> TokenStream {
    let mut found = Found([std::ptr::null(); 4]);
    let library = unsafe {
        dladdr(place as *const c_void, &mut found);
        CStr::from_ptr(found.0[0])
    };
    format!("{library:?}").parse().unwrap()
}
"#;

/// `tool` prints what another download, `dep`, got from one of those macros. It also uses one of the workspace.
fn with_a_download_that_keeps(what: &str) -> Desk {
    let downloaded = |file: &str| format!("{DOWNLOADS}/{file}");
    let uses = format!("[dependencies]\nmid = {{ path = '../mid' }}\ndep = {{ path = '../{DOWNLOADS}/dep-1.0.0' }}");
    Desk::with(&[
        (&downloaded("derive-1.0.0/Cargo.toml"), &package("derive", "[lib]\nproc-macro = true")),
        (&downloaded("derive-1.0.0/src/lib.rs"), DERIVE),
        (&downloaded("dep-1.0.0/Cargo.toml"), &package("dep", "[dependencies]\nderive = { path = '../derive-1.0.0' }")),
        (&downloaded("dep-1.0.0/src/lib.rs"), &format!("pub const KEPT: {what};\n")),
        ("tool/Cargo.toml", &package("tool", &uses)),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{} {}\", mid::next(2), dep::KEPT);\n}\n"),
    ])
}

/// Builds for this machine as if it was any other, and says what `tool` prints.
fn build_for_this_machine(worktree: &Worktree, target: &Path) -> (Compiled, String) {
    let machine = host();
    let compiled = worktree.build_in(target, &format!("build -p tool --target {machine}"));
    let output = Command::new(target.join(machine).join("debug/tool")).output().unwrap();
    (compiled, String::from_utf8(output.stdout).unwrap())
}

/// Then what is for that machine has a folder of its own, and the macros are next to it because they are for this one.
/// If Cargo builds inside the worktree, they are called after that, and otherwise after where it builds. So the crates
/// of the person that use macros are not shared between one of these and one of those.
#[test]
fn whoever_uses_them_is_shared_if_somebody_names_the_machine_too() {
    let desk = with_a_download_that_keeps("u64 = derive::two!()");
    for (name, target, expected) in [
        ("one", "one/target", &["dep", "derive", "leaf", "mac", "mid", "tool"][..]),
        ("two", "two/target", &[]),
        ("three", "builds/three", &["mid", "tool"]),
        ("four", "builds/four", &[]),
    ] {
        let (compiled, said) = build_for_this_machine(&desk.worktree(name), &desk.path(target));
        assert_eq!(compiled, expected, "{name}");
        assert_eq!(compiled.has("dep"), name == "one", "{name}: {compiled:?}");
        assert_eq!(said, "3 2\n", "{name}");
    }
}

/// The macro is the same in every worktree, and nobody sees that it asks. But it is in what comes out.
#[test]
fn where_the_library_of_a_macro_is_if_somebody_names_the_machine() {
    let desk = with_a_download_that_keeps("&str = derive::place!()");
    for (name, target) in [("one", "builds/one"), ("two", "builds/two"), ("three", "three/target")] {
        let target = desk.path(target);
        let (compiled, said) = build_for_this_machine(&desk.worktree(name), &target);
        assert!(compiled.has("dep"), "{name}: {compiled:?}");
        assert!(said.starts_with(&format!("3 {}/debug/", target.display())), "{name}: {said}");
    }
}

/// As on the machines where we do not know how to look into the compiler. There we trust what Cargo downloads,
/// as every other cache does everywhere, and we do not trust the macros of the person.
#[test]
fn where_we_cannot_see_them_they_are_only_trusted_in_downloads() {
    let desk = Desk::with(&[
        ("../cargo-home/registry/src/index/derive-1.0.0/Cargo.toml", &package("derive", "[lib]\nproc-macro = true")),
        (
            "../cargo-home/registry/src/index/derive-1.0.0/src/lib.rs",
            "#[proc_macro]\npub fn two(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"2\".parse().unwrap() }\n",
        ),
        (
            "../cargo-home/registry/src/index/dep-1.0.0/Cargo.toml",
            &package("dep", "[dependencies]\nderive = { path = '../derive-1.0.0' }"),
        ),
        ("../cargo-home/registry/src/index/dep-1.0.0/src/lib.rs", "pub const TWO: u64 = derive::two!();\n"),
        ("mid/Cargo.toml", &package("mid", "[dependencies]\nleaf = { path = '../leaf' }")),
        ("mid/src/lib.rs", "pub fn next(x: u64) -> u64 {\n    leaf::add(x, 1)\n}\n"),
        (
            "generated/Cargo.toml",
            &package("generated", "[dependencies]\ndep = { path = '../../cargo-home/registry/src/index/dep-1.0.0' }"),
        ),
        ("generated/build.rs", "fn main() {}"),
        ("generated/src/lib.rs", "pub const TABLE: u64 = dep::TWO;\n"),
    ]);
    let build = |name: &str, is_blind: bool| {
        let worktree = desk.worktree(name);
        // With the macro already there, it does not matter how long each crate takes.
        let builds = ["build -p dep", "build -p tool"].map(|args| {
            let mut cargo = worktree.cargo(args);
            if is_blind {
                // Somebody else has a library to put in the compiler, so ours stays out.
                cargo.env("DYLD_INSERT_LIBRARIES", "/usr/lib/libSystem.B.dylib");
            }
            let built = worktree.run(cargo);
            assert!(built.success, "{}", built.said);
            built.compiled
        });
        worktree.output("tool");
        Compiled::all(builds)
    };
    assert!(build("one", true).has("dep"));
    // Older versions of Cargo have that macro in the same folder as what `mid` uses.
    let is_together = desk.path("one/target/debug/deps").exists();
    let expected: &[&str] = if is_together { &["generated", "mid", "tool"] } else { &["generated", "tool"] };
    assert_eq!(build("two", true), expected, "they could use the macro of `dep`");
    assert_eq!(build("three", false), expected);
    assert_eq!(build("four", false), [""; 0]);
}
