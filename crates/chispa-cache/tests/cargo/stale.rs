//! Mistakes that other caches made: each one gave somebody a result that was made from something else.
//!
//! The first worktree fills the cache, and the second one is a little different. What its programs print is
//! always compared with what the same sources print without a cache.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::Command;

use chispa_cache::{Journal, Outcome, RELINK_VARIABLE};

use super::linked::shares_programs;
use super::resume::last;
use crate::desk::{ABOVE_C, ALL, DOWNLOADS, Desk, WITH_NATIVE, Worktree, answering, files, is_before, package};

/// A macro that reads a folder of the package by itself, as `sqlx::migrate!` does, and one that reads a file
/// and tells nobody.
const MACROS: &str = r#"use proc_macro::TokenStream;

fn package() -> std::path::PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR").unwrap().into()
}

#[proc_macro]
pub fn one(_: TokenStream) -> TokenStream {
    "1u64".parse().unwrap()
}

#[proc_macro]
pub fn migrations(_: TokenStream) -> TokenStream {
    let mut files: Vec<_> = std::fs::read_dir(package().join("sql")).unwrap().map(|it| it.unwrap().path()).collect();
    files.sort();
    let list = files.iter().map(|it| format!("({:?}, include_str!({it:?})),", it.file_name().unwrap()));
    format!("&[{}]", list.collect::<String>()).parse().unwrap()
}

#[proc_macro]
pub fn silent(_: TokenStream) -> TokenStream {
    let text = std::fs::read_to_string(package().join("schema.txt")).unwrap();
    format!("{text:?}").parse().unwrap()
}
"#;

/// `tool`, printing something else.
fn printing(what: &str) -> String {
    format!("fn main() {{\n    println!(\"{{}} {{:?}}\", mid::next(2), {what});\n}}\n")
}

#[test]
fn a_change_in_the_source_is_seen_in_every_crate_above() {
    let desk = Desk::new();
    desk.worktree("one").build("build");
    let two = desk.worktree("two");
    two.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert_eq!(two.build("build"), ["app", "here", "leaf", "mid", "tool"]);
    assert!(two.output("tool").starts_with("43 "));
}

/// A library only gets the metadata of the crates that it names. That is enough because rustc writes there which
/// version of the crates below it saw, and this is how we would hear if it stopped doing so.
#[test]
fn a_change_two_crates_below_is_seen_in_a_library() {
    let tool = printing("(generated::TABLE, generated::picked())");
    let desk = Desk::with(&[
        (
            "leaf/src/lib.rs",
            "pub fn add(a: u64, b: u64) -> u64 {\n    a + b\n}\n\npub fn pick<T: From<u8>>() -> T {\n    T::from(1)\n}\n",
        ),
        ("mid/src/lib.rs", "pub use leaf::pick;\n\npub fn next(x: u64) -> u64 {\n    leaf::add(x, 1)\n}\n"),
        ("generated/Cargo.toml", &package("generated", "[dependencies]\nmid = { path = '../mid' }")),
        (
            "generated/src/lib.rs",
            "include!(concat!(env!(\"OUT_DIR\"), \"/table.rs\"));\npub fn picked() -> u64 {\n    mid::pick()\n}\n",
        ),
        ("app/src/main.rs", "fn main() {}\n"),
        ("tool/src/main.rs", &tool),
    ]);
    desk.worktree("one").build("build -p tool");
    let two = desk.worktree("two");
    two.edit("leaf/src/lib.rs", "T::from(1)", "T::from(9)");
    assert_eq!(two.build("build -p tool"), ["generated", "leaf", "mid", "tool"]);
    assert_eq!(two.output("tool"), "3 ([1, 2], 9)\n");
}

#[test]
fn going_back_to_an_earlier_state_compiles_nothing() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    let first = (one.build("build -p tool"), one.output("tool"));
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert_eq!(one.build("build -p tool"), ["leaf", "mid", "tool"]);
    assert_ne!(one.output("tool"), first.1);
    one.edit("leaf/src/lib.rs", "a.checked_add(b + 40)", "a.checked_add(b)");
    assert_eq!(one.build("build -p tool"), [""; 0]);
    assert_eq!(one.output("tool"), first.1);
}

/// kache#1420: what a build script made in one checkout was used in another.
#[test]
fn a_build_script_reads_the_files_of_its_worktree() {
    let script = "fn main() {\n    println!(\"cargo::rerun-if-changed=table.txt\");\n    \
        let out = std::path::PathBuf::from(std::env::var_os(\"OUT_DIR\").unwrap());\n    \
        let table = std::fs::read_to_string(\"table.txt\").unwrap();\n    \
        std::fs::write(out.join(\"table.rs\"), format!(\"pub const TABLE: [u8; 2] = {table};\")).unwrap();\n}\n";
    let desk = Desk::with(&[("generated/build.rs", script), ("generated/table.txt", "[3, 4]")]);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    two.write("generated/table.txt", "[5, 6]");
    one.build("build -p tool");
    assert_eq!(two.build("build -p tool"), ["generated", "tool"]);
    assert!(one.output("tool").contains("[3, 4]"));
    assert!(two.output("tool").contains("[5, 6]"));
}

/// kache#2225: the text that a script made in one place, with values computed there, was changed to look as
/// if it had been made in another.
#[test]
fn generated_code_with_its_directory_inside_stays_where_it_is() {
    let script = "fn main() {\n    println!(\"cargo::rerun-if-changed=build.rs\");\n    \
        let out = std::env::var(\"OUT_DIR\").unwrap();\n    let size = out.len();\n    \
        let code = format!(\"pub const TABLE: (&str, usize) = ({out:?}, {size});\");\n    \
        std::fs::write(std::path::Path::new(&out).join(\"table.rs\"), code).unwrap();\n}\n";
    let desk = Desk::with(&[("generated/build.rs", script)]);
    let (one, two) = (desk.worktree("one"), desk.worktree("a-much-longer-name"));
    one.build("build -p tool");
    assert_eq!(two.build("build -p tool"), ["generated", "tool"]);
    // Plain Cargo in another target directory would print another one, so it cannot be compared.
    let output = two.prints();
    let place = output.split('"').nth(1).unwrap();
    assert!(place.starts_with(two.path.join("target/debug").to_str().unwrap()), "{output}");
    assert!(output.contains(&format!(", {})", place.len())), "{output}");
}

/// kache#1406: what an older nightly made was served after an update in the same place.
#[test]
fn another_compiler_in_the_same_place_starts_again() {
    let desk = Desk::new();
    desk.worktree("one").build("build");
    fs::write(desk.path("toolchain/lib/librustc_driver.dylib"), "1.100.2").unwrap();
    assert_eq!(desk.worktree("two").build("build"), ALL);
}

/// intentd#3876: after a file was renamed, a program had the list of files of before.
#[test]
fn a_folder_that_a_macro_reads_is_seen_to_change() {
    let mid = "pub const SQL: &[(&str, &str)] = mac::migrations!();\n\
        pub fn next(x: u64) -> u64 {\n    leaf::add(x, mac::one!())\n}\n";
    let desk = Desk::with(&[
        ("mac/src/lib.rs", MACROS),
        ("mid/src/lib.rs", mid),
        ("mid/sql/1.sql", "create"),
        ("tool/src/main.rs", &printing("mid::SQL")),
    ]);
    desk.worktree("one").build("build -p tool");
    let [renamed, added, changed] = ["renamed", "added", "changed"].map(|name| desk.worktree(name));
    fs::rename(renamed.path.join("mid/sql/1.sql"), renamed.path.join("mid/sql/0.sql")).unwrap();
    added.write("mid/sql/2.sql", "drop");
    changed.write("mid/sql/1.sql", "select");
    for (worktree, expected) in [(&renamed, "0.sql"), (&added, "drop"), (&changed, "select")] {
        assert_eq!(worktree.build("build -p tool"), ["mid", "tool"]);
        assert!(worktree.output("tool").contains(expected));
    }
    assert_eq!(desk.worktree("same").build("build -p tool"), [""; 0]);
}

/// Documented by sccache: a macro reads a file and tells nobody. Cargo only asks again when a build script says
/// so, or in a new worktree, and then the answer of before is wrong.
#[test]
fn a_file_that_only_a_macro_reads_counts() {
    let mid = "pub const SCHEMA: &str = mac::silent!();\n\
        pub fn next(x: u64) -> u64 {\n    leaf::add(x, mac::one!())\n}\n";
    let tool = printing("mid::SCHEMA");
    for script in ["fn main() { println!(\"cargo::rerun-if-changed=schema.txt\"); }", "fn main() {}"] {
        let desk = Desk::with(&[
            ("mac/src/lib.rs", MACROS),
            ("mid/src/lib.rs", mid),
            ("mid/build.rs", script),
            ("mid/schema.txt", "users"),
            ("tool/src/main.rs", &tool),
        ]);
        let (one, two) = (desk.worktree("one"), desk.worktree("two"));
        two.write("mid/schema.txt", "orders");
        one.build("build -p tool");
        assert_eq!(two.build("build -p tool"), ["mid", "tool"], "{script}");
        assert!(two.output("tool").contains("orders"));
        one.write("mid/schema.txt", "invoices");
        assert_eq!(one.build("build -p tool"), ["mid", "tool"], "{script}");
        assert!(one.output("tool").contains("invoices"));
    }
}

/// zccache#2212: a program was served with the native library of before, because nothing in the metadata of
/// the crates in between tells one from the other.
#[test]
fn a_native_library_that_changes_is_linked_again() {
    let mid = "extern \"C\" { fn answer() -> u64; }\npub fn next(_: u64) -> u64 { mac::one!(); unsafe { answer() } }\n";
    let desk = Desk::with(&[
        ("leaf/build.rs", crate::desk::WITH_C),
        ("leaf/native.c", "unsigned long long answer(void) { return 41; }\n"),
        ("mid/src/lib.rs", &format!("extern crate leaf;\n{mid}")),
    ]);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    one.build("build -p tool");
    two.write("leaf/native.c", "unsigned long long answer(void) { return 42; }\n");
    let compiled = two.build("build -p tool");
    assert!(compiled.has("tool") && compiled.has("leaf"), "{compiled:?}");
    assert!(one.output("tool").starts_with("41 "));
    assert!(two.output("tool").starts_with("42 "));
}

/// Cargo gives one date to everything in a package that it downloads, and on a Mac a copy has the date of the original.
#[test]
fn a_native_library_with_the_size_and_the_date_of_another_is_another_one() {
    let script = "use std::process::Command;\nfn main() {\n    println!(\"cargo::rerun-if-env-changed=FLAVOUR\");\n    \
        let out = std::env::var(\"OUT_DIR\").unwrap();\n    let run = |name: &str, args: &[&str]| \
        assert!(Command::new(name).args(args).env(\"ZERO_AR_DATE\", \"1\").status().unwrap().success());\n    \
        for (name, answer) in [(\"mild\", 41), (\"hot\", 42)] {\n        \
        let [c, object, library] = [\"c\", \"o\", \"a\"].map(|it| format!(\"{out}/{name}.{it}\"));\n        \
        std::fs::write(&c, format!(\"unsigned long long answer(void) {{ return {answer}; }}\")).unwrap();\n        \
        run(\"cc\", &[\"-c\", &c, \"-o\", &object]);\n        run(\"ar\", &[\"rcs\", &library, &object]);\n        \
        let library = std::fs::File::options().write(true).open(library).unwrap();\n        \
        library.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1153704088)).unwrap();\n    }\n    \
        let flavour = std::env::var(\"FLAVOUR\").unwrap();\n    \
        std::fs::copy(format!(\"{out}/{flavour}.a\"), format!(\"{out}/libnative.a\")).unwrap();\n    \
        println!(\"cargo::rustc-link-lib=static=native\");\n    println!(\"cargo::rustc-link-search=native={out}\");\n}\n";
    let mid = "extern crate leaf;\nextern \"C\" { fn answer() -> u64; }\n\
        pub fn next(_: u64) -> u64 { mac::one!(); unsafe { answer() } }\n";
    let desk = Desk::with(&[("leaf/build.rs", script), ("mid/src/lib.rs", mid)]);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    let check = |worktree: &Worktree, flavour: &str, answer: &str| {
        let built = worktree.run(worktree.cargo("build -p tool").env("FLAVOUR", flavour));
        assert!(built.success, "{}", built.said);
        assert!(worktree.prints().starts_with(answer), "{flavour}: {built:?}");
    };
    check(&one, "mild", "41 ");
    check(&one, "hot", "42 ");
    // And nobody else gets one in the place of the other.
    one.edit("leaf/src/lib.rs", "overflow in leaf", "too much for leaf");
    check(&one, "mild", "41 ");
    two.edit("leaf/src/lib.rs", "overflow in leaf", "too much for leaf");
    check(&two, "hot", "42 ");
}

/// Nobody tells rustc of these folders, so it does not say anything of them either. An installer changes what is there.
#[test]
fn a_library_that_changes_where_the_linker_looks_by_itself_is_linked_again() {
    let mid = "extern crate leaf;\n#[link(name = \"native\")]\nextern \"C\" { fn answer() -> u64; }\n\
        pub fn next(_: u64) -> u64 { mac::one!(); unsafe { answer() } }\n";
    let desk = Desk::with(&[("mid/src/lib.rs", mid)]);
    let installed = desk.path("installed");
    fs::create_dir(&installed).unwrap();
    for (name, answer) in [("one", 41), ("two", 42)] {
        fs::copy(desk.native(answer), installed.join("libnative.a")).unwrap();
        let worktree = desk.worktree(name);
        let built = worktree.run(worktree.cargo("build -p tool").env("LIBRARY_PATH", &installed));
        assert!(built.success, "{}", built.said);
        assert!(worktree.prints().starts_with(&format!("{answer} ")), "{name}: {built:?}");
    }
}

/// mbx#1089: libraries made for one version of macOS were given to a build for another.
#[test]
#[cfg(target_os = "macos")]
fn a_build_for_an_older_system_has_its_own_results() {
    let desk = Desk::new();
    for (name, version) in [("one", "13.0"), ("two", "12.0")] {
        let worktree = desk.worktree(name);
        let mut cargo = worktree.cargo("build -p tool");
        let built = worktree.run(cargo.env("MACOSX_DEPLOYMENT_TARGET", version));
        assert_eq!(built.compiled, ["build_script_build", "generated", "leaf", "mac", "mid", "tool"], "{name}");
        let program = worktree.path.join("target/debug/tool");
        let shown = Command::new("vtool").arg("-show-build").arg(program).output().unwrap();
        let shown = String::from_utf8(shown.stdout).unwrap();
        assert!(shown.contains(&format!("minos {version}")), "{shown}");
    }
}

/// kache#1914: a restored test read the files of another worktree, and passed.
#[test]
fn a_test_reads_the_files_of_its_own_worktree() {
    let test = "#[test]\nfn reads() {\n    let file = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/data.txt\");\n    \
        assert_eq!(std::fs::read_to_string(file).unwrap(), \"good\");\n}\n";
    let desk = Desk::with(&[("leaf/tests/data.rs", test), ("leaf/data.txt", "good")]);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    two.write("leaf/data.txt", "bad");
    assert!(one.run(one.cargo("test -p leaf --test data")).success);
    let built = two.run(two.cargo("test -p leaf --test data"));
    assert!(!built.success, "it read the files of the other worktree");
    assert_eq!(built.compiled, ["data"]);
}

/// mbx#1317 and mbx#1329: two worktrees, each with its own version of a macro, stopped compiling.
#[test]
fn two_worktrees_can_have_different_macros() {
    let desk = Desk::new();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    two.edit("mac/src/lib.rs", "1u64", "10u64");
    for _ in 0..2 {
        for (worktree, expected) in [(&one, "3 "), (&two, "12 ")] {
            worktree.build("build -p tool");
            assert!(worktree.output("tool").starts_with(expected));
            fs::remove_dir_all(worktree.path.join("target")).unwrap();
        }
    }
    assert_eq!(one.build("build -p tool"), [""; 0]);
    assert_eq!(two.build("build -p tool"), [""; 0]);
}

#[test]
fn a_module_that_appears_in_the_other_place_is_an_error_here_too() {
    let desk = Desk::new();
    desk.worktree("one").build("build -p leaf");
    let two = desk.worktree("two");
    two.write("leaf/src/parser/mod.rs", "");
    let built = two.run(two.cargo("build -p leaf"));
    assert!(!built.success && built.said.contains("E0761"), "{}", built.said);
}

/// The code can name a file that is not in the worktree, and somebody edits that one too.
#[test]
fn a_module_outside_of_the_worktree_that_appears_in_the_other_place_is_an_error_too() {
    let common = tempfile::tempdir().unwrap();
    let place = common.path().canonicalize().unwrap();
    fs::write(place.join("all.rs"), "pub mod words;\n").unwrap();
    fs::write(place.join("words.rs"), "pub const FIRST: &str = \"one\";\n").unwrap();
    let desk = Desk::with(&[("leaf/src/lib.rs", &format!("#[path = {:?}]\npub mod common;\n", place.join("all.rs")))]);
    desk.worktree("one").build("build -p leaf");
    assert_eq!(desk.worktree("two").build("build -p leaf"), [""; 0]);
    fs::create_dir(place.join("words")).unwrap();
    fs::write(place.join("words/mod.rs"), "").unwrap();
    let three = desk.worktree("three");
    let built = three.run(three.cargo("build -p leaf"));
    assert!(!built.success && built.said.contains("E0761"), "{}", built.said);
}

#[test]
fn a_source_that_changes_during_its_compile_is_not_confused_with_what_was_compiled() {
    let desk = Desk::new();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    let source = one.path.join("leaf/src/parser.rs");
    let changed = one.read("leaf/src/parser.rs").replace(".max()", ".min()");
    // The compiler has read it already, and it is not over yet.
    let mut cargo = one.cargo("build -p leaf");
    cargo.env("MEANWHILE", format!("printf '%s' '{changed}' > '{}'", source.display()));
    assert!(one.run(cargo).success);
    assert_eq!(one.read("leaf/src/parser.rs"), changed);
    two.write("leaf/src/parser.rs", &changed);
    two.write("tool/src/main.rs", &printing("leaf::largest(&[1, 5, 2])"));
    two.build("build -p tool");
    assert!(two.output("tool").contains("Some(1)"));
}

/// The files in a folder keep their times when it is moved, so none of them looks new.
#[test]
fn a_folder_that_takes_the_place_of_another_one_is_not_confused_with_what_was_compiled() {
    let desk = Desk::with(&[("tool/src/main.rs", &printing("leaf::largest(&[1, 5, 2])"))]);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    let changed = one.read("leaf/src/parser.rs").replace(".max()", ".min()");
    two.write("leaf/src/parser.rs", &changed);
    let leaf = one.path.join("leaf");
    let [old, new] = ["old", "new"].map(|it| desk.path(it));
    assert!(Command::new("cp").arg("-R").args([&leaf, &new]).status().unwrap().success());
    fs::write(new.join("src/parser.rs"), &changed).unwrap();
    // The compiler has read it already, and it is not over yet.
    let mut cargo = one.cargo("build -p leaf");
    let [leaf, old, new] = [&leaf, &old, &new].map(|it| it.display());
    cargo.env("MEANWHILE", format!("mv '{leaf}' '{old}' && mv '{new}' '{leaf}'"));
    assert!(one.run(cargo).success);
    assert_eq!(one.read("leaf/src/parser.rs"), changed);
    two.build("build -p tool");
    assert!(two.output("tool").contains("Some(1)"));
}

/// We read it before the compiler does, which may have to wait for its turn in between.
#[test]
fn a_native_library_that_changes_before_the_compiler_reads_it_is_not_confused_with_the_one_of_before() {
    let mid = "extern crate leaf;\nextern \"C\" { fn answer() -> u64; }\n\
        pub fn next(_: u64) -> u64 { mac::one!(); unsafe { answer() } }\n";
    let desk = Desk::with(&[("leaf/build.rs", WITH_NATIVE), ("leaf/native/README", ""), ("mid/src/lib.rs", mid)]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    for worktree in [&one, &two] {
        fs::copy(desk.native(41), worktree.path.join("leaf/native/libnative.a")).unwrap();
    }
    let mut cargo = one.cargo("build -p leaf");
    let new = desk.native(42);
    cargo.env("BEFOREHAND", format!("test $0 != leaf || cp '{}' leaf/native/libnative.a", new.display()));
    assert!(one.run(cargo).success);
    two.build("build -p tool");
    assert!(two.output("tool").starts_with("41 "));
}

/// As `rustup update` does with the one that has no number, and somebody else asks for that version by its number.
#[test]
fn a_compiler_that_changes_before_it_starts_is_not_confused_with_the_one_of_before() {
    let desk = Desk::new();
    let part = desk.path("toolchain/lib/librustc_driver.dylib");
    let before = fs::read(&part).unwrap();
    let one = desk.worktree("one");
    let mut cargo = one.cargo("build -p leaf");
    cargo.env("BEFOREHAND", format!("printf updated > '{}'", part.display()));
    assert!(one.run(cargo).success);
    fs::write(&part, before).unwrap();
    assert_eq!(desk.worktree("two").build("build -p leaf"), ["leaf"]);
}

/// A desk where `tool` prints the name of a file of `shared`, as rustc writes it. That one is a package next to the
/// worktrees.
fn with_a_package_outside() -> Desk {
    let desk = Desk::with(&[("tool/src/main.rs", &printing("shared::this_file()"))]);
    let source = "pub fn this_file() -> &'static str {\n    file!()\n}\n";
    fs::create_dir_all(desk.path("shared/src")).unwrap();
    fs::write(desk.path("shared/Cargo.toml"), package("shared", "")).unwrap();
    fs::write(desk.path("shared/src/lib.rs"), source).unwrap();
    desk
}

/// A worktree there that uses it.
fn using_it<'a>(desk: &'a Desk, name: &str) -> Worktree<'a> {
    let worktree = desk.worktree(name);
    let dependency = format!("[dependencies]\nshared = {{ path = {:?} }}", desk.path("shared"));
    worktree.edit("tool/Cargo.toml", "[dependencies]", &dependency);
    worktree
}

#[test]
fn a_package_outside_the_workspace_says_where_it_is() {
    let desk = with_a_package_outside();
    // From each one there is another way to it.
    for name in ["one", "below/two"] {
        let worktree = using_it(&desk, name);
        assert_eq!(worktree.build("build -p tool").has("shared"), name == "one");
        assert!(worktree.output("tool").contains(desk.path("shared/src/lib.rs").to_str().unwrap()));
    }
}

/// The last one is below another target directory, as `trybuild` builds the crate that it tests. It looks for the whole
/// path in what rustc says.
#[test]
fn a_package_outside_says_where_it_is_wherever_cargo_builds() {
    let desk = with_a_package_outside();
    let worktree = using_it(&desk, "one");
    for target in ["far/of-one", "target", "one/target/tests/trybuild"].map(|it| desk.path(it)) {
        worktree.build_in(&target, "build -p tool");
        let said = worktree.output_in(&target, "tool");
        assert!(said.contains(desk.path("shared/src/lib.rs").to_str().unwrap()), "{}: {said}", target.display());
    }
}

/// A desk where `tool` prints the name of a file of `dep`, a package that `cargo vendor` has left in the worktree. So
/// does `fuzz`, which is a workspace of its own in the folder of the other one.
fn with_a_vendored_package() -> Desk {
    let main = "fn main() {\n    println!(\"{}\", dep::this_file());\n}\n";
    Desk::with(&[
        (".cargo/config.toml", "[source.crates-io]\nreplace-with = 'here'\n\n[source.here]\ndirectory = 'vendor'\n"),
        ("vendor/dep/Cargo.toml", &package("dep", "")),
        ("vendor/dep/.cargo-checksum.json", "{\"files\":{}}"),
        ("vendor/dep/src/lib.rs", "pub fn this_file() -> &'static str {\n    file!()\n}\n"),
        ("tool/Cargo.toml", &package("tool", "[dependencies]\ndep = '1'")),
        ("tool/src/main.rs", main),
        ("fuzz/Cargo.toml", &package("fuzz", "[dependencies]\ndep = '1'\n\n[workspace]")),
        ("fuzz/src/main.rs", main),
    ])
}

/// For Cargo it is the same package in every worktree, so it says where it is in one of them.
#[test]
fn a_vendored_package_is_shared_wherever_cargo_builds() {
    let desk = with_a_vendored_package();
    for (name, target) in [("one", "far/of-one"), ("two", "two/target"), ("three", "target")] {
        let (worktree, target) = (desk.worktree(name), desk.path(target));
        assert_eq!(worktree.build_in(&target, "build -p tool").has("dep"), name == "one", "{name}");
        let said = Command::new(target.join("debug/tool")).output().unwrap().stdout;
        assert_eq!(String::from_utf8(said).unwrap(), "./vendor/dep/src/lib.rs\n", "{name}");
    }
}

/// rustc looks for them from the folder of whoever uses the crate, and `fuzz` has one of its own. The last target
/// directory is where `trybuild` builds, which compares all that rustc says.
#[test]
fn an_error_about_a_vendored_package_shows_its_lines_as_without_us() {
    if is_before(94) {
        return;
    }
    let desk = with_a_vendored_package();
    let one = desk.worktree("one");
    let error = |cargo: &mut Command, target: &str| {
        let said = one.run(cargo.env("CARGO_TARGET_DIR", one.path.join(target))).said;
        said[said.find("error[").unwrap()..].to_owned()
    };
    // Cargo leaves a `Cargo.lock` in both.
    for program in ["tool", "fuzz"] {
        one.build(&format!("check --manifest-path {program}/Cargo.toml"));
        one.edit(&format!("{program}/src/main.rs"), "this_file()", "this_file(1)");
    }
    for (program, target) in [("tool", "target"), ("fuzz", "fuzz/target"), ("fuzz", "target/tests/trybuild")] {
        let check = format!("check --manifest-path {program}/Cargo.toml");
        let ours = error(&mut one.cargo(&check), target);
        assert!(ours.contains("/vendor/dep/src/lib.rs:1:8") && ours.contains("pub fn this_file()"), "{ours}");
        assert_eq!(ours, error(&mut one.plain_cargo(&check), "target/plain"), "{target}");
    }
}

/// The same if it is in the repository. Then every worktree has another one, and so has what uses it.
#[test]
fn a_package_next_to_its_workspace_says_in_which_worktree_it_is() {
    let manifest = "[workspace]\n\n[package]\nname = 'server'\nversion = '0.1.0'\nedition = '2021'\n\n\
        [dependencies]\nleaf = { path = '../leaf' }\n";
    let main = "fn main() {\n    println!(\"{}\", leaf::this_file());\n}\n";
    let desk = Desk::with(&[("server/Cargo.toml", manifest), ("server/src/main.rs", main)]);
    for name in ["one", "two"] {
        let worktree = desk.worktree(name);
        assert_eq!(worktree.build("build --manifest-path server/Cargo.toml"), ["leaf", "server"], "{name}");
        let said = Command::new(worktree.path.join("server/target/debug/server")).output().unwrap().stdout;
        let place = worktree.path.join("leaf/src/lib.rs");
        assert_eq!(String::from_utf8(said).unwrap(), format!("{}\n", place.display()), "as stock Cargo says it");
        let entry = Journal::new(&desk.path("cache")).entries().into_iter().rfind(|it| it.what == "leaf").unwrap();
        let why = "it is not in the folder of its workspace, so it says where it is";
        assert_eq!((entry.outcome, entry.unshared.as_deref()), (Outcome::Kept, Some(why)));
    }
}

/// Cargo goes by the names that it is given, and rustc writes where it runs without links.
#[test]
fn a_package_outside_that_is_behind_a_link_says_where_it_is_now() {
    let desk = Desk::with(&[("tool/src/main.rs", &printing("shared::NUMBER"))]);
    let (link, places) = (desk.path("link"), ["first", "second"].map(|it| desk.path(it)));
    fs::create_dir_all(places[0].join("src")).unwrap();
    fs::write(places[0].join("Cargo.toml"), "[package]\nname = 'shared'\nedition = '2021'\n").unwrap();
    // The oldest versions only write it next to some code.
    let source = "pub const NUMBER: u8 = 1;\n\npub fn number() -> u8 {\n    NUMBER\n}\n";
    fs::write(places[0].join("src/lib.rs"), source).unwrap();
    let one = desk.worktree("one");
    one.edit("tool/Cargo.toml", "[dependencies]", &format!("[dependencies]\nshared = {{ path = {link:?} }}"));
    for (here, there) in [(0, 1), (1, 0)] {
        if here == 1 {
            fs::rename(&places[there], &places[here]).unwrap();
            fs::remove_file(&link).unwrap();
            fs::remove_dir_all(one.path.join("target")).unwrap();
        }
        symlink(&places[here], &link).unwrap();
        one.build("build -p tool");
        // Not every Cargo puts it in the same folder.
        let is_library =
            |it: &&PathBuf| it.to_str().is_some_and(|it| it.contains("/libshared-") && it.ends_with(".rlib"));
        let library = files(one.path.join("target/debug")).iter().find(is_library).unwrap().display().to_string();
        let says = |place: usize| desk.is_written_in(&library, places[place].to_str().unwrap());
        assert_eq!((says(here), says(there)), (true, false));
    }
}

/// Three programs include a file from their directory and print its length, which each of them gets from another macro:
/// one by example, one that ends in that one, and a procedural one. In a fourth package a library does the same for the
/// program. The compiler only gets the metadata of the others for that, and nothing of the directory is left in what it
/// makes if it optimizes.
fn telling_lengths() -> Desk {
    let length = "env!(\"CARGO_MANIFEST_DIR\").len()";
    let by_example =
        |body: &str| format!("#[macro_export]\nmacro_rules! length {{\n    () => {{\n        {body}\n    }};\n}}\n");
    let procedural = format!(
        "#[proc_macro]\npub fn length(_: proc_macro::TokenStream) -> proc_macro::TokenStream {{\n    \
        r#\"{length}\"#.parse().unwrap()\n}}\n"
    );
    let include = "&str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/text.txt\"));\n";
    let library = format!("pub const TEXT: {include}\npub fn length() -> usize {{\n    by_far::length!()\n}}\n");
    let says = "fn main() {\n    println!(\"{} {}\", by_library_says::TEXT, by_library_says::length());\n}\n";
    let workspace = "[workspace]\nmembers = ['by-*']\nresolver = '2'\n\n\
        [profile.dev.package.by-library-says]\nopt-level = 3\n";
    let mut files = vec![
        ("Cargo.toml".to_owned(), workspace.to_owned()),
        (
            "by-library-says/Cargo.toml".into(),
            package("by-library-says", "[dependencies]\nby-far = { path = '../by-far' }"),
        ),
        ("by-library-says/src/lib.rs".into(), library),
        ("by-library-says/src/main.rs".into(), says.into()),
        ("by-library-says/text.txt".into(), "hello".into()),
        ("by-far/Cargo.toml".into(), package("by-far", "")),
        ("by-far/src/lib.rs".into(), by_example(length)),
        ("by-near/Cargo.toml".into(), package("by-near", "[dependencies]\nby-far = { path = '../by-far' }")),
        ("by-near/src/lib.rs".into(), by_example("$crate::by_far::length!()") + "pub use by_far;\n"),
        ("by-program/Cargo.toml".into(), package("by-program", "[lib]\nproc-macro = true")),
        ("by-program/src/lib.rs".into(), procedural),
    ];
    for of in ["far", "near", "program"] {
        let dependency = format!("[dependencies]\nby-{of} = {{ path = '../by-{of}' }}");
        let main = format!(
            "const TEXT: {include}\
            const LENGTH: usize = by_{of}::length!();\n\nfn main() {{\n    println!(\"{{TEXT}} {{LENGTH}}\");\n}}\n"
        );
        files.push((format!("by-{of}-says/Cargo.toml"), package(&format!("by-{of}-says"), &dependency)));
        files.push((format!("by-{of}-says/src/main.rs"), main));
        files.push((format!("by-{of}-says/text.txt"), "hello".into()));
    }
    Desk::with(&files.iter().map(|(file, text)| (file.as_str(), text.as_str())).collect::<Vec<_>>())
}

/// rustc says which variables a crate asked for, and not how many did in there. To include a file leaves nothing of the
/// directory in what comes out, but somebody else can have made something out of it in which nobody sees it any more.
#[test]
fn what_a_macro_makes_out_of_a_directory_from_which_the_crate_includes_a_file() {
    let desk = telling_lengths();
    for name in ["one", "another"] {
        let worktree = desk.worktree(name);
        worktree.build("build");
        for program in ["by-far-says", "by-near-says", "by-program-says", "by-library-says"] {
            let length = worktree.path.join(program).as_os_str().len();
            assert_eq!(worktree.output(program), format!("hello {length}\n"), "{program} in {name}");
        }
    }
}

/// Whatever a crate includes is code of its own, also if its name does not say so.
#[test]
fn what_a_crate_makes_out_of_its_directory_in_a_file_with_any_name() {
    let main = "include!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/length.in\"));\n\n\
        fn main() {\n    println!(\"{LENGTH}\");\n}\n";
    let length = "const LENGTH: usize = env!(\"CARGO_MANIFEST_DIR\").len();\n";
    let manifest = package("tool", "");
    let desk = Desk::with(&[("tool/Cargo.toml", &manifest), ("tool/src/main.rs", main), ("tool/length.in", length)]);
    for name in ["one", "another"] {
        let worktree = desk.worktree(name);
        worktree.build("build -p tool");
        assert_eq!(worktree.output("tool"), format!("{}\n", worktree.path.join("tool").as_os_str().len()), "{name}");
    }
}

#[test]
fn a_crate_that_only_includes_a_file_from_its_directory_is_for_everybody() {
    let main = "fn main() {\n    let help = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/help.txt\"));\n    \
        println!(\"{help}\");\n}\n";
    let manifest = package("tool", "");
    let desk = Desk::with(&[("tool/Cargo.toml", &manifest), ("tool/src/main.rs", main), ("tool/help.txt", "hello")]);
    let [one, another] = ["one", "another"].map(|it| desk.worktree(it));
    one.build("build -p tool");
    assert!(!another.build("build -p tool").has("tool") || !shares_programs());
    assert_eq!(another.output("tool"), "hello\n");
}

#[test]
fn a_warning_in_generated_code_names_its_own_profile() {
    let script = "fn main() {\n    println!(\"cargo::rerun-if-changed=build.rs\");\n    \
        let out = std::path::PathBuf::from(std::env::var_os(\"OUT_DIR\").unwrap());\n    \
        std::fs::write(out.join(\"table.rs\"), \"fn nobody_uses_this() {}\\n\").unwrap();\n}\n";
    let desk = Desk::with(&[("generated/build.rs", script)]);
    let one = desk.worktree("one");
    one.edit("Cargo.toml", "[workspace]", "[profile.fast]\ninherits = 'dev'\n\n[workspace]");
    for (profile, folder) in [("fast", "target/fast/"), ("dev", "target/debug/")] {
        let built = one.run(one.cargo(&format!("build -p generated --profile {profile}")));
        assert!(built.said.contains("nobody_uses_this") && built.said.contains(folder), "{}", built.said);
    }
}

#[test]
fn a_worktree_that_moves_knows_where_it_is() {
    let desk = Desk::new();
    let mut one = desk.worktree("one");
    one.build("build");
    let moved = desk.path("moved");
    fs::rename(&one.path, &moved).unwrap();
    one.path = moved;
    // Cargo does not look at the sources again for this, with or without us.
    one.edit("here/src/lib.rs", "DIR", "DIR");
    let compiled = one.build("build");
    assert!(compiled.has("here"), "{compiled:?}");
    assert!(one.output("app").contains(&format!("dir={}", one.path.join("here").display())));
}

#[test]
fn a_variable_that_the_code_asks_for_is_an_input() {
    let leaf = "pub const FLAVOUR: Option<&str> = option_env!(\"FLAVOUR\");\n\n\
        pub fn add(a: u64, b: u64) -> u64 {\n    a + b\n}\n";
    let desk = Desk::with(&[("leaf/src/lib.rs", leaf), ("tool/src/main.rs", &printing("leaf::FLAVOUR"))]);
    let one = desk.worktree("one");
    let build = |flavour: Option<&str>| {
        let mut cargo = one.cargo("build -p tool");
        flavour.map(|it| cargo.env("FLAVOUR", it));
        let built = one.run(cargo);
        assert!(built.success, "{}", built.said);
        assert_eq!(one.prints(), format!("3 {flavour:?}\n"));
        built.compiled
    };
    assert!(build(None).has("leaf"));
    assert_eq!(build(Some("dulce")), ["leaf", "mid", "tool"]);
    assert_eq!(build(Some("salado")), ["leaf", "mid", "tool"]);
    assert_eq!(build(None), [""; 0], "it is there from the first time");
    // The program has it inside, because it prints it. What we write about the program does not.
    assert!(desk.is_written_in("cache/store/records", "FLAVOUR") && desk.is_written_in("cache/edits/blobs", "salado"));
    for place in ["cache/store/records", "cache/edits/records", "cache/journal"] {
        assert!(!desk.is_written_in(place, "salado"), "{place}");
    }
    // Chispa has the tests that it runs work in a folder with its name.
    let is_ours = |it: &PathBuf| it.strip_prefix(&one.path).unwrap().to_string_lossy().contains("chispa");
    for file in files(one.path.join("target")).iter().filter(|it| is_ours(it)) {
        assert!(!fs::read_to_string(file).unwrap().contains("salado"), "{}", file.display());
    }
}

/// A macro or a build script gets it as it is, and in our names it would look as if nobody had said anything.
#[test]
fn what_is_made_with_a_variable_that_is_not_text_is_for_nobody_else() {
    let desk = Desk::new();
    desk.worktree("one").build("build -p leaf");
    let two = desk.worktree("two");
    let built = two.run(two.cargo("build -p leaf").env("FLAVOUR", OsStr::from_bytes(b"jalape\xf1o")));
    assert!(built.success && built.compiled.has("leaf"), "{built:?}");
    assert_eq!(last(&desk, "leaf").unshared.as_deref(), Some("the variable FLAVOUR is not text"));
}

#[test]
fn a_file_for_the_assembler_is_the_one_of_each_worktree() {
    let source = "include!(concat!(env!(\"OUT_DIR\"), \"/table.rs\"));\n\n\
        core::arch::global_asm!(\".globl _words\", \"_words:\", \".incbin \\\"generated/words.txt\\\"\");\n\n\
        extern \"C\" {\n    #[link_name = \"\\u{1}_words\"]\n    static WORDS: [u8; 3];\n}\n\n\
        pub fn words() -> &'static str {\n    std::str::from_utf8(unsafe { &WORDS }).unwrap()\n}\n";
    let desk = Desk::with(&[
        ("generated/src/lib.rs", source),
        ("generated/words.txt", "one"),
        ("tool/src/main.rs", &printing("generated::words()")),
    ]);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    two.write("generated/words.txt", "two");
    for (worktree, words) in [(&one, "one"), (&two, "two")] {
        worktree.build("build -p tool");
        assert_eq!(worktree.output("tool"), format!("3 {words:?}\n"));
    }
}

/// The same with a tab written as in C, and with a macro of the assembler, which gets the name from somewhere else.
#[test]
fn a_file_for_the_assembler_can_be_named_in_other_ways() {
    let with_a_tab = r#""\t.incbin\t\"generated/words.txt\"\n""#;
    let with_a_macro = r#"".macro bring name:vararg", ".incbin \\name", ".endm", "bring \"generated/words.txt\"""#;
    for named in [with_a_tab, with_a_macro] {
        let source = format!(
            "include!(concat!(env!(\"OUT_DIR\"), \"/table.rs\"));\n\n\
             core::arch::global_asm!(\".globl _words\", \"_words:\", {named});\n\n\
             extern \"C\" {{\n    #[link_name = \"\\u{{1}}_words\"]\n    static WORDS: [u8; 3];\n}}\n\n\
             pub fn words() -> &'static str {{\n    std::str::from_utf8(unsafe {{ &WORDS }}).unwrap()\n}}\n"
        );
        let desk = Desk::with(&[
            ("generated/src/lib.rs", &source),
            ("generated/words.txt", "one"),
            ("tool/src/main.rs", &printing("generated::words()")),
        ]);
        let (one, two) = (desk.worktree("one"), desk.worktree("two"));
        two.write("generated/words.txt", "two");
        for (worktree, words) in [(&one, "one"), (&two, "two")] {
            worktree.build("build -p tool");
            assert_eq!(worktree.output("tool"), format!("3 {words:?}\n"), "{named}");
        }
    }
}

/// The libraries have no machine code yet, so it is for the program that the assembler reads it.
#[test]
fn a_file_for_the_assembler_counts_for_a_program_that_is_optimized_as_a_whole() {
    let source = "include!(concat!(env!(\"OUT_DIR\"), \"/table.rs\"));\n\n\
        core::arch::global_asm!(\".globl _words\", \"_words:\", \".incbin \\\"generated/words.txt\\\"\");\n\n\
        extern \"C\" {\n    #[link_name = \"\\u{1}_words\"]\n    static WORDS: [u8; 3];\n}\n\n\
        pub fn words() -> &'static str {\n    std::str::from_utf8(unsafe { &WORDS }).unwrap()\n}\n";
    let desk = Desk::with(&[
        ("generated/src/lib.rs", source),
        ("generated/words.txt", "one"),
        ("tool/src/main.rs", &printing("generated::words()")),
    ]);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    let check = |worktree: &Worktree, words: &str| {
        worktree.write("generated/words.txt", words);
        // Cargo does not know of that file, so this one has to look new.
        worktree.write("generated/src/lib.rs", source);
        let built = worktree.run(worktree.cargo("build -p tool --release").env("CARGO_PROFILE_RELEASE_LTO", "true"));
        assert!(built.success, "{}", built.said);
        let output = Command::new(worktree.path.join("target/release/tool")).output().unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap(), format!("3 {words:?}\n"), "{:?}", built.compiled);
    };
    check(&one, "one");
    check(&one, "two");
    check(&two, "ten");
}

/// Nobody edits a download, but the assembler can read what its script leaves, and rustc does not say so.
#[test]
fn what_the_assembler_reads_of_a_script_is_never_an_older_one() {
    let source = "core::arch::global_asm!(concat!(\n    \".globl _words\\n_words: .incbin \\\"\",\n    \
        env!(\"OUT_DIR\"),\n    \"/words.txt\\\"\"\n));\n\n\
        extern \"C\" {\n    #[link_name = \"\\u{1}_words\"]\n    static WORDS: [u8; 3];\n}\n\n\
        pub fn words() -> &'static str {\n    std::str::from_utf8(unsafe { &WORDS }).unwrap()\n}\n";
    let script = "fn main() {\n    let out = std::path::PathBuf::from(std::env::var_os(\"OUT_DIR\").unwrap());\n    \
        let target = out.ancestors().find(|it| it.ends_with(\"target\")).unwrap();\n    \
        let words = target.with_file_name(\"words.txt\");\n    \
        println!(\"cargo::rerun-if-changed={}\", words.display());\n    \
        std::fs::write(out.join(\"words.txt\"), std::fs::read(words).unwrap()).unwrap();\n}\n";
    let downloaded = |file: &str| format!("{DOWNLOADS}/dep-1.0.0/{file}");
    let desk = Desk::with(&[
        (&downloaded("Cargo.toml"), &package("dep", "")),
        (&downloaded("build.rs"), script),
        (&downloaded("src/lib.rs"), source),
        (
            "tool/Cargo.toml",
            &package("tool", &format!("[dependencies]\ndep = {{ path = '../{DOWNLOADS}/dep-1.0.0' }}")),
        ),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{}\", dep::words());\n}\n"),
    ]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    for (worktree, words) in [(&one, "one"), (&one, "two"), (&two, "ten")] {
        worktree.write("words.txt", words);
        // Cargo has rustc remember nothing of a download, and with what it remembers rustc would not call the
        // assembler.
        let built = worktree.run(worktree.cargo("build -p tool").env("CARGO_INCREMENTAL", "0"));
        assert!(built.success, "{}", built.said);
        // Plain Cargo would have rustc remember, and say the first word again.
        assert_eq!(worktree.prints(), format!("{words}\n"));
    }
}

#[test]
fn a_warning_does_not_name_a_file_that_is_not_there() {
    let results = "Vec<Option<Result<String, std::io::Error>>>";
    let long = format!("({results}, {results}, {results}, {results}, {results}, {results})");
    let source = format!("pub fn next(x: u64) -> u64 {{\n    x\n}}\n\npub fn gone(it: &{long}) {{\n    drop(it)\n}}\n");
    let desk = Desk::with(&[("mid/src/lib.rs", &source), ("tool/src/main.rs", &printing("mid::next(1)"))]);
    for name in ["one", "two"] {
        let worktree = desk.worktree(name);
        let said = worktree.run(worktree.cargo("build -p tool")).said;
        let Some((_, file)) = said.split_once("the full name for the type has been written to '") else {
            // An old one says all of it.
            assert!(is_before(93) && said.contains(results), "{said}");
            continue;
        };
        let file = worktree.path.join(file.split('\'').next().unwrap());
        assert!(fs::read_to_string(&file).unwrap_or_default().contains("Option<"), "{name}: {}", file.display());
    }
}

#[test]
fn a_file_included_from_outside_the_sources_is_an_input() {
    let desk = Desk::with(&[
        ("README.md", "first"),
        ("tool/src/main.rs", &printing("include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../README.md\"))")),
    ]);
    desk.worktree("one").build("build -p tool");
    let (same, other) = (desk.worktree("same"), desk.worktree("other"));
    other.write("README.md", "second");
    assert_eq!(same.build("build -p tool"), [""; 0], "including a file leaves nothing of the directory");
    assert_eq!(other.build("build -p tool"), ["tool"]);
    assert!(other.output("tool").contains("second"));
}

/// The files of git that belong to a worktree are not in it, so their paths look like those of a file that is
/// the same for everybody.
#[test]
fn what_git_knows_about_one_worktree_is_not_about_the_others() {
    let macros = "use proc_macro::TokenStream;\n\n#[proc_macro]\npub fn head(_: TokenStream) -> TokenStream {\n    \
        let link = std::fs::read_to_string(\".git\").unwrap();\n    \
        let head = format!(\"{}/HEAD\", link.trim().strip_prefix(\"gitdir: \").unwrap());\n    \
        format!(\"include_str!({head:?})\").parse().unwrap()\n}\n\n\
        #[proc_macro]\npub fn one(_: TokenStream) -> TokenStream {\n    \"1u64\".parse().unwrap()\n}\n";
    let mid = "pub const HEAD: &str = mac::head!();\npub fn next(x: u64) -> u64 {\n    leaf::add(x, mac::one!())\n}\n";
    let desk = Desk::with(&[
        ("mac/src/lib.rs", macros),
        ("mid/src/lib.rs", mid),
        ("tool/src/main.rs", &printing("mid::HEAD")),
    ]);
    let one = desk.worktree("one");
    one.build("build -p tool");
    desk.write("other", "");
    desk.commit();
    let two = desk.worktree("two");
    assert_eq!(two.build("build -p tool"), ["mid", "tool"]);
    assert_ne!(two.output("tool"), one.output("tool"));
}

/// Since 1.90, rustc leaves the metadata of a crate that shows the same as before with their old date, and for a
/// library Cargo looks at nothing else. So after building only a part, plain Cargo leaves the program as it was, until
/// 1.102.
#[test]
fn a_library_that_was_built_by_itself_is_new_for_all_that_is_above_it() {
    assert_is_new_for_all(|one, it| one.write("leaf/native.c", &answering(it)));
}

/// For whoever wants a quick answer, a crate goes on showing the metadata of before if only the code of a function
/// changes.
#[test]
fn a_library_with_other_code_is_new_for_all_that_is_above_it() {
    let source = ABOVE_C.iter().find(|it| it.0 == "leaf/src/lib.rs").unwrap().1;
    assert_is_new_for_all(|one, it| one.write("leaf/src/lib.rs", &source.replace("a + b", &format!("a + b + {it}"))));
}

/// Builds a library by itself after each edit, and then all. `edit` makes the program print that much more.
fn assert_is_new_for_all(edit: impl Fn(&Worktree, u64)) {
    for is_quick in [false, true] {
        let desk = Desk::with(&[&ABOVE_C[..], &[("leaf/native.c", &answering(0))]].concat());
        let one = desk.worktree("one");
        let build = |package: &str| {
            let mut cargo = one.cargo(&format!("build -p {package}"));
            if is_quick {
                cargo.env(RELINK_VARIABLE, one.path.join("target/relink"));
            }
            let built = one.run(cargo);
            assert!(built.success, "{}", built.said);
        };
        build("tool");
        // The last one is known already, and part of it can still be there.
        for it in [40, 50, 40] {
            edit(&one, it);
            build("leaf");
            build("tool");
            assert_eq!(one.output("tool"), format!("{}\n", 3 + it), "quick {is_quick}");
        }
    }
}
