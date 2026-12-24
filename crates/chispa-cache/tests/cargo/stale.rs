//! Mistakes that other caches made: each one gave somebody a result that was made from something else.
//!
//! The first worktree fills the cache, and the second one is a little different. What its programs print is
//! always compared with what the same sources print without a cache.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::Command;

use crate::desk::{ALL, Desk, Worktree, files, is_before};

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
    let manifest = "[package]\nname = 'generated'\nversion = '0.1.0'\nedition = '2021'\n\n\
        [dependencies]\nmid = { path = '../mid' }\n";
    let tool = printing("(generated::TABLE, generated::picked())");
    let desk = Desk::with(&[
        (
            "leaf/src/lib.rs",
            "pub fn add(a: u64, b: u64) -> u64 {\n    a + b\n}\n\npub fn pick<T: From<u8>>() -> T {\n    T::from(1)\n}\n",
        ),
        ("mid/src/lib.rs", "pub use leaf::pick;\n\npub fn next(x: u64) -> u64 {\n    leaf::add(x, 1)\n}\n"),
        ("generated/Cargo.toml", manifest),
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
    let output = Command::new(two.path.join("target/debug/tool")).output().unwrap();
    let output = String::from_utf8(output.stdout).unwrap();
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
        let output = Command::new(worktree.path.join("target/debug/tool")).output().unwrap();
        assert!(String::from_utf8(output.stdout).unwrap().starts_with(answer), "{flavour}: {built:?}");
    };
    check(&one, "mild", "41 ");
    check(&one, "hot", "42 ");
    // And nobody else gets one in the place of the other.
    one.edit("leaf/src/lib.rs", "overflow in leaf", "too much for leaf");
    check(&one, "mild", "41 ");
    two.edit("leaf/src/lib.rs", "overflow in leaf", "too much for leaf");
    check(&two, "hot", "42 ");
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

#[test]
fn a_package_outside_the_workspace_says_where_it_is() {
    let desk = Desk::with(&[("tool/src/main.rs", &printing("shared::this_file()"))]);
    fs::create_dir_all(desk.path("shared/src")).unwrap();
    fs::write(desk.path("shared/Cargo.toml"), "[package]\nname = 'shared'\nedition = '2021'\n").unwrap();
    let source = "pub fn this_file() -> &'static str {\n    file!()\n}\n";
    fs::write(desk.path("shared/src/lib.rs"), source).unwrap();
    // From each one there is another way to it.
    for name in ["one", "below/two"] {
        let worktree = desk.worktree(name);
        let dependency = format!("[dependencies]\nshared = {{ path = {:?} }}", desk.path("shared"));
        worktree.edit("tool/Cargo.toml", "[dependencies]", &dependency);
        assert_eq!(worktree.build("build -p tool").has("shared"), name == "one");
        assert!(worktree.output("tool").contains(desk.path("shared/src/lib.rs").to_str().unwrap()));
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
        let output = Command::new(one.path.join("target/debug/tool")).output().unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap(), format!("3 {flavour:?}\n"));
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
    let is_ours = |it: &PathBuf| it.to_string_lossy().contains("chispa");
    for file in files(one.path.join("target")).iter().filter(|it| is_ours(it)) {
        assert!(!fs::read_to_string(file).unwrap().contains("salado"), "{}", file.display());
    }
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
