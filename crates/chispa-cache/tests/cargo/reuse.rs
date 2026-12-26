//! What a worktree gets from the others.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use chispa_cache::{Journal, Outcome};

use crate::desk::{ALL, Desk, WITH_C, Worktree, files, host, is_before, package, shares_everything};

/// A program in C that prints what a library says.
const MAIN: &str = "#include <stdio.h>\n\nunsigned long long asked(void);\n\n\
    int main(void) {\n    printf(\"%llu\", asked());\n    return 0;\n}\n";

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

/// What is inside of a function is in the library, and its metadata say nothing of it.
#[test]
fn a_library_that_says_where_it_is_only_in_its_code_is_for_its_worktree_too() {
    let place = "pub fn place() -> &'static str {\n    include_str!(\"../place.txt\")\n}\n";
    let desk = Desk::with(&[("leaf/src/lib.rs", place)]);
    let both = ["one", "two"].map(|it| desk.worktree(it));
    // The same text in both, so nothing else ties it to the first one.
    let first = both[0].path.display().to_string();
    for worktree in &both {
        worktree.write("leaf/place.txt", &first);
        assert!(worktree.build("build -p leaf").has("leaf"), "{}", worktree.path.display());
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

/// A build is not where its debug information goes to other files, because rustc does not announce them. A check has
/// none, but Cargo gives it the same words.
#[test]
fn a_check_is_shared_wherever_the_debug_information_of_a_build_would_go() {
    let desk = Desk::new();
    let worktrees = [desk.worktree("one"), desk.worktree("two")];
    for how in ["unpacked", "packed"] {
        let compiles_leaf = worktrees.each_ref().map(|it| {
            let built = it.run(it.cargo("check").env("CARGO_PROFILE_DEV_SPLIT_DEBUGINFO", how));
            assert!(built.success, "{}", built.said);
            built.compiled.has("leaf")
        });
        assert_eq!(compiles_leaf, [true, false], "{how}");
    }
}

/// Cargo tells the compiler how wide the terminal is. An agent has none, and whoever works next to it does.
#[test]
fn only_what_was_drawn_for_a_terminal_depends_on_how_wide_it_is() {
    let warns = "fn unused() {}\n\npub fn largest(xs: &[u64]) -> Option<u64> {\n    xs.iter().copied().max()\n}\n";
    let desk = Desk::with(&[("leaf/src/parser.rs", warns)]);
    let build = |name: &str, width: Option<&str>| {
        let worktree = desk.worktree(name);
        let mut cargo = worktree.cargo("build -p leaf -p generated");
        // This is how the tests of Cargo say it.
        let built = worktree.run(cargo.envs(width.map(|it| ("__CARGO_TEST_TTY_WIDTH_DO_NOT_USE_THIS", it))));
        assert!(built.success && built.said.contains("`unused` is never used"), "{}", built.said);
        ["leaf", "generated"].map(|it| built.compiled.has(it))
    };
    assert_eq!(build("one", Some("80")), [true, true]);
    for (name, width) in [("two", Some("120")), ("three", None)] {
        assert_eq!(build(name, width), [true, false], "there is a warning in one of them");
    }
    assert_eq!(build("four", Some("80")), [false, false]);
}

/// Somebody can take their cache to another machine. There the same words ask for something else.
#[test]
fn what_is_for_the_processor_of_a_machine_is_shared_on_that_machine() {
    let desk = Desk::new();
    let build = |name: &str, processor: Option<&str>| {
        let worktree = desk.worktree(name);
        let mut cargo = worktree.cargo("build");
        cargo.env("RUSTFLAGS", "-C target-cpu=native").envs(processor.map(|it| ("PROCESSOR", it)));
        let built = worktree.run(cargo);
        assert!(built.success, "{}", built.said);
        worktree.output("tool");
        built.compiled
    };
    let features = |processor: Option<&str>| {
        let mut rustc = desk.rustc("--print=cfg -C target-cpu=native");
        rustc.envs(processor.map(|it| ("PROCESSOR", it))).stdout(Stdio::piped()).output().unwrap().stdout
    };
    assert_eq!(build("one", None), ALL);
    assert_eq!(build("two", None), ["app", "here"]);
    let ours = features(None);
    assert!(!ours.is_empty());

    // Nobody can do that while the machine is on, so the compiler only says once what it is.
    let is_what_it_said = |it: &PathBuf| String::from_utf8_lossy(&fs::read(it).unwrap()).contains("target-cpu");
    let said: Vec<_> = files(desk.path("cache/store/records")).into_iter().filter(is_what_it_said).collect();
    assert_eq!(said.len(), 1);
    fs::remove_file(&said[0]).unwrap();
    assert_eq!(build("three", Some("generic")), ALL);
    assert_ne!(features(Some("generic")), ours);
}

/// Whoever looks for what a library does with an older compiler can have this one say that it is that one. Cargo asks
/// it for its version, and so do we.
#[test]
fn a_version_that_somebody_makes_up_is_for_nobody_else() {
    // The ones from before always say their own.
    if is_before(82) {
        return;
    }
    let desk = Desk::new();
    let version = |made_up: Option<&str>| {
        let mut rustc = desk.rustc("-vV");
        rustc.envs(made_up.map(|it| ("RUSTC_OVERRIDE_VERSION_STRING", it))).stdout(Stdio::piped());
        let said = String::from_utf8(rustc.output().unwrap().stdout).unwrap();
        said.lines().find_map(|it| it.strip_prefix("release: ")).unwrap().to_owned()
    };
    assert_eq!(version(Some("1.60.0")), "1.60.0");
    assert_ne!(version(None), "1.60.0");
    assert_eq!(version(Some("1.61.0")), "1.61.0");
    assert_eq!(desk.worktree("one").build("build -p leaf"), ["leaf"]);
    assert!(!desk.worktree("two").build("build -p leaf").has("leaf"), "it is still one that we know, on Linux too");
}

/// With this variable rustc looks for a file with the name of the target, and does not say so.
#[test]
fn what_is_for_a_target_that_may_be_a_file_is_for_nobody_else() {
    let desk = Desk::new();
    let args = format!("build -p leaf --target {}", host());
    let build = |name: &str, targets: Option<&str>| {
        let worktree = desk.worktree(name);
        let mut cargo = worktree.cargo(&args);
        worktree.run(cargo.envs(targets.map(|it| ("RUST_TARGET_PATH", it)))).compiled
    };
    assert_eq!(build("one", None), ["leaf"]);
    assert!(!build("two", None).has("leaf"));
    for name in ["three", "four"] {
        assert_eq!(build(name, Some("/w/targets")), ["leaf"], "{name}");
    }
}

/// With `--target`, Cargo also names the folder where a crate would be if it was a macro, and nobody makes that one.
#[test]
fn what_uses_no_macros_is_shared_everywhere_if_somebody_names_the_machine_too() {
    let desk = Desk::with(&[
        ("mid/Cargo.toml", &package("mid", "[dependencies]\nleaf = { path = '../leaf' }")),
        ("mid/src/lib.rs", "pub fn next(x: u64) -> u64 {\n    leaf::add(x, 1)\n}\n"),
    ]);
    let args = format!("build -p mid --target {}", host());
    assert_eq!(desk.worktree("one").build(&args), ["leaf", "mid"]);
    assert!(!desk.worktree("two").build(&args).has("mid"));
}

/// Cargo knows which libraries only programs like these use, and has rustc make no machine code for them.
#[test]
fn a_program_that_is_optimized_as_a_whole_is_shared_with_all_that_it_uses() {
    for lto in ["fat", "thin"] {
        let desk = Desk::new();
        let build = |name: &str| {
            let worktree = desk.worktree(name);
            let compiled = worktree.build_as_a_whole("build", lto);
            for program in ["app", "tool"] {
                worktree.output(program);
            }
            compiled
        };
        assert_eq!(build("one"), ALL);
        assert_eq!(build("two"), ["app", "here"], "{lto}");
    }
}

/// What a program in C says that has the static library `bundle` inside.
fn says_in_c(worktree: &Worktree) -> String {
    let program = worktree.path.join("target/main");
    let mut cc = Command::new("cc");
    cc.args(["bundle/main.c", "target/debug/libbundle.a", "-o"]).arg(&program).current_dir(&worktree.path);
    // On a Mac all this is in the library of the system.
    let more = ["-lgcc_s", "-lm", "-ldl", "-lpthread"].into_iter().filter(|_| cfg!(target_os = "linux"));
    assert!(cc.args(more).status().unwrap().success());
    String::from_utf8(Command::new(program).output().unwrap().stdout).unwrap()
}

/// It is for a program in C. The compiler puts there the code of all its libraries, also of those that Cargo does not
/// name, and of what they have in C.
#[test]
fn a_static_library_is_shared_with_all_that_is_inside() {
    let library = |name: &str, kind: &str, uses: &str| {
        package(name, &format!("[lib]\ncrate-type = [{kind}]\n\n[dependencies]\n{uses} = {{ path = '../{uses}' }}"))
    };
    let c = |answer: u8| format!("unsigned long long answer(void) {{ return {answer}; }}\n");
    let desk = Desk::with(&[
        ("Cargo.toml", "[workspace]\nmembers = ['leaf', 'mid', 'bundle']\nresolver = '2'\n"),
        ("leaf/build.rs", WITH_C),
        ("leaf/native.c", &c(41)),
        ("mid/Cargo.toml", &library("mid", "'lib'", "leaf")),
        (
            "mid/src/lib.rs",
            "extern crate leaf;\nextern \"C\" { fn answer() -> u64; }\npub fn next() -> u64 { unsafe { answer() } }\n",
        ),
        ("bundle/Cargo.toml", &library("bundle", "'staticlib', 'rlib'", "mid")),
        ("bundle/src/lib.rs", "#[no_mangle]\npub extern \"C\" fn asked() -> u64 {\n    mid::next()\n}\n"),
        ("bundle/main.c", MAIN),
    ]);
    let [one, two, three] = ["one", "two", "three"].map(|it| desk.worktree(it));
    assert_eq!(one.build("build -p bundle"), ["build_script_build", "bundle", "leaf", "mid"]);
    let second = two.build("build -p bundle");
    // Older ones keep all the libraries together, and only some machines let us see which of them the compiler opens.
    let is_shared = |it: &&str| *it != "bundle" || shares_everything() || !is_before(100);
    let mut shared = ["bundle", "leaf", "mid"].into_iter().filter(is_shared);
    assert!(shared.all(|it| !second.has(it)), "nobody needs a linker for these: {second:?}");
    three.write("leaf/native.c", &c(42));
    let third = three.build("build -p bundle");
    assert!(third.has("bundle") && third.has("leaf"), "{third:?}");
    assert_eq!([&one, &two, &three].map(says_in_c), ["41", "41", "42"]);

    // After an edit it is as large as a program, and nobody else wants it.
    three.edit("bundle/src/lib.rs", "mid::next()", "mid::next() + 1");
    assert_eq!(three.build("build -p bundle"), ["bundle"]);
    assert_eq!(says_in_c(&three), "43");
    let last = Journal::new(&desk.path("cache")).entries().pop().unwrap();
    assert!(last.unshared.as_ref().is_some_and(|it| it.starts_with("a static library is only kept")), "{last:?}");
}

/// What the assembler reads is in the code of a library, and nothing else says so: neither the metadata of the crates
/// above it, nor what Cargo tells the compiler.
#[test]
fn what_the_assembler_read_two_libraries_below_counts_for_a_static_library() {
    let library = |name: &str, kind: &str, uses: &str| {
        package(name, &format!("[lib]\ncrate-type = [{kind}]\n\n[dependencies]\n{uses}"))
    };
    let leaf = "core::arch::global_asm!(\".globl _number\\n_number: .incbin \\\"leaf/number\\\"\");\n\n\
        extern \"C\" {\n    #[link_name = \"\\u{1}_number\"]\n    static NUMBER: u8;\n}\n\n\
        pub fn number() -> u64 {\n    unsafe { NUMBER.into() }\n}\n";
    let desk = Desk::with(&[
        ("Cargo.toml", "[workspace]\nmembers = ['leaf', 'mid', 'bundle']\nresolver = '2'\n"),
        ("leaf/Cargo.toml", &library("leaf", "'lib'", "")),
        ("leaf/src/lib.rs", leaf),
        ("leaf/number", "A"),
        ("mid/Cargo.toml", &library("mid", "'lib'", "leaf = { path = '../leaf' }")),
        ("mid/src/lib.rs", "pub fn next() -> u64 {\n    leaf::number()\n}\n"),
        ("bundle/Cargo.toml", &library("bundle", "'staticlib', 'rlib'", "mid = { path = '../mid' }")),
        ("bundle/src/lib.rs", "#[no_mangle]\npub extern \"C\" fn asked() -> u64 {\n    mid::next()\n}\n"),
        ("bundle/main.c", MAIN),
    ]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    two.write("leaf/number", "B");
    assert_eq!(one.build("build -p bundle"), ["bundle", "leaf", "mid"]);
    assert_eq!(two.build("build -p bundle"), ["bundle", "leaf"]);
    assert_eq!([&one, &two].map(says_in_c), ["65", "66"]);
}

/// Programs in other languages load it when they run. They look for it where it said that it was when they were linked,
/// and that has to be in their own worktree.
#[test]
#[cfg(target_os = "macos")]
fn a_dynamic_library_is_shared_and_says_where_it_is() {
    let code = "#[no_mangle]\npub extern \"C\" fn asked() -> u64 {\n    leaf::add(40, 1)\n}\n\n\
        #[no_mangle]\npub extern \"C\" fn fail() {\n    leaf::add(u64::MAX, 1);\n}\n";
    let desk = Desk::with(&[
        ("Cargo.toml", "[workspace]\nmembers = ['leaf', 'both', 'next', 'tool']\nresolver = '2'\n"),
        (
            "both/Cargo.toml",
            &package(
                "both",
                "[lib]\ncrate-type = ['staticlib', 'cdylib', 'rlib']\n\n[dependencies]\nleaf = { path = '../leaf' }",
            ),
        ),
        ("both/src/lib.rs", code),
        ("both/main.c", MAIN),
        ("both/fail.c", "void fail(void);\n\nint main(void) {\n    fail();\n    return 0;\n}\n"),
        // The compiler looks for this one by its name, and finds all of them.
        ("next/Cargo.toml", &package("next", "[dependencies]\nboth = { path = '../both' }")),
        ("next/src/lib.rs", "pub fn next() -> u64 {\n    both::asked()\n}\n"),
        ("tool/Cargo.toml", &package("tool", "[dependencies]\nnext = { path = '../next' }")),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{}\", next::next());\n}\n"),
    ]);
    // Starts a program in C from somewhere else, so that a path from the worktree would not do.
    let run = |worktree: &Worktree, source: &str, library: &str| {
        let program = worktree.path.join("target/main");
        let mut cc = Command::new("cc");
        cc.args([&format!("both/{source}"), library, "-o"]).arg(&program).current_dir(&worktree.path);
        assert!(cc.status().unwrap().success());
        let output = Command::new(program).env("RUST_BACKTRACE", "1").current_dir("/").output().unwrap();
        [output.stdout, output.stderr].map(|it| String::from_utf8(it).unwrap())
    };
    let library = "target/debug/libboth.dylib";
    let [one, two] = ["one", "a-longer-name-than-the-other"].map(|it| desk.worktree(it));
    assert_eq!(one.build("build"), ["both", "leaf", "next", "tool"]);
    assert_eq!(run(&one, "main.c", library)[0], "41");
    assert_eq!(two.build("build"), [""; 0]);
    fs::remove_dir_all(&one.path).unwrap();
    assert_eq!(run(&two, "main.c", library)[0], "41");
    let [_, said] = run(&two, "fail.c", library);
    for place in ["leaf/src/lib.rs:5", "both/src/lib.rs:8"] {
        assert!(said.contains(place), "{place} is not in {said}");
    }
    assert_eq!(run(&two, "main.c", "target/debug/libboth.a")[0], "41");
    assert_eq!(two.output("tool"), "41\n");
    assert_eq!(two.build("build"), [""; 0], "nothing changed, so Cargo asks for nothing");

    // After an edit it is as large as a program, and nobody else wants it.
    two.edit("both/src/lib.rs", "40, 1", "40, 2");
    two.build("build -p both");
    assert_eq!(run(&two, "main.c", library)[0], "42");
    let last = Journal::new(&desk.path("cache")).entries().pop().unwrap();
    assert!(last.unshared.as_ref().is_some_and(|it| it.starts_with("a dynamic library is only kept")), "{last:?}");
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
    // Since 1.102 Cargo deletes that half too.
    assert!(!is_before(102) || inode() == before, "it is the same file, and not even a copy was made");
    assert_eq!(one.run(one.cargo("build -p tool")).said.matches("Compiling").count(), 0, "Cargo is satisfied");
}

#[test]
fn with_a_rust_that_nobody_here_knows_everybody_compiles_everything() {
    let desk = Desk::new();
    // The same compiler, which says that it is from years later.
    let real = Path::new(env!("CARGO")).with_file_name("rustc");
    let real = real.display();
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = -vV ] || exec '{real}' \"$@\"\n'{real}' -vV | sed 's/^release: .*/release: 1.999.0/'\n"
    );
    let later = desk.program("later/rustc", &script);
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
        let why = entry.unshared.unwrap();
        assert!(why.starts_with("this is Rust 1.999, and we know those from 1.78 to "), "{why}");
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
    let manifest = package("leaf", "[[test]]\nname = 'own'\nharness = false");
    let test = "fn main() {\n    assert!(cfg!(test) && leaf::add(1, 1) == 2);\n    println!(\"it works\");\n}\n";
    let desk = Desk::with(&[("leaf/Cargo.toml", &manifest), ("leaf/tests/own.rs", test)]);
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
    let before_four = Journal::new(&desk.path("cache")).entries().len();
    let four = desk.worktree("four");
    four.edit("leaf/src/parser.rs", ".max()", ".last()");
    four.build("build -p mid");
    let entries = Journal::new(&desk.path("cache")).entries();
    let (entries, of_four) = entries.split_at(before_four);
    // Elsewhere nobody sees what the macro of the second one does.
    for what in ["leaf", "mid"].into_iter().filter(|it| *it == "leaf" || shares_everything()) {
        let entry = of_four.iter().find(|it| it.what == what).unwrap();
        // Nobody has changed anything since the last time there, because there was none.
        let expected = "it had only been compiled from other files or libraries";
        assert_eq!(entry.why.as_deref(), Some(expected), "{entry:?}");
    }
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
