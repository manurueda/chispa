//! Target directories where a lot has happened. Before 1.100 Cargo keeps all the libraries of a profile in one folder
//! and deletes none, so there are some that nobody uses any more, others of the same crate, and whatever people did
//! there.

use std::fs;
use std::path::PathBuf;
use std::thread;

use crate::desk::{Compiled, Desk, WITH_C, Worktree, answering, files, package};

/// `tool` prints what a C function in `leaf` answers. It only knows `mid`, whose metadata are the same whatever that
/// is.
fn desk() -> Desk {
    Desk::with(&[
        ("leaf/build.rs", WITH_C),
        ("leaf/native.c", &answering(1)),
        (
            "leaf/Cargo.toml",
            "[package]\nname = 'leaf'\nversion = '0.1.0'\nedition = '2021'\n\n[features]\nhundred = []\n",
        ),
        (
            "leaf/src/lib.rs",
            "extern \"C\" { fn answer() -> u64; }\n\n\
             pub fn answered() -> u64 {\n    unsafe { answer() + if cfg!(feature = \"hundred\") { 100 } else { 0 } }\n}\n",
        ),
        ("mid/src/lib.rs", "pub fn next(x: u64) -> u64 {\n    leaf::answered() * mac::one!() + x\n}\n"),
        ("tool/Cargo.toml", &package("tool", "[dependencies]\nmid = { path = '../mid' }")),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{}\", mid::next(0));\n}\n"),
        ("app/src/main.rs", "fn main() {}\n"),
    ])
}

/// Has Cargo delete what it made of a package.
fn clean(worktree: &Worktree, package: &str) {
    let cleaned = worktree.run(worktree.cargo(&format!("clean -p {package}")));
    assert!(cleaned.success, "{}", cleaned.said);
}

/// The library that Cargo has of a crate, with its code.
fn library(worktree: &Worktree, name: &str) -> PathBuf {
    let (start, folder) = (format!("/lib{name}-"), worktree.path.join("target/debug"));
    let is_it = |it: &PathBuf| it.to_string_lossy().contains(&start) && it.extension().is_some_and(|it| it == "rlib");
    files(folder).into_iter().find(is_it).unwrap()
}

/// Builds twice in the same worktree, with another C function in between that is as long as the first one.
fn check_that_an_edit_is_seen(worktree: &Worktree) {
    for answer in [1, 2] {
        worktree.write("leaf/native.c", &answering(answer));
        worktree.build("build -p tool");
        assert_eq!(worktree.output("tool"), format!("{answer}\n"));
    }
}

/// Meson makes such archives on Linux for the libraries that it does not install. Apple's `ar` cannot.
#[cfg(target_os = "linux")]
#[test]
fn an_archive_can_be_the_same_with_other_objects() {
    let desk = desk();
    let worktree = desk.worktree("one");
    worktree.write("leaf/build.rs", &WITH_C.replace("\"rcs\"", "\"rcsDT\""));
    check_that_an_edit_is_seen(&worktree);
}

/// With `+verbatim` a library can have any name, and this one does not end like those of a folder that we count.
#[test]
fn a_source_can_name_a_library_whose_name_does_not_say_that_it_is_one() {
    let desk = desk();
    let worktree = desk.worktree("one");
    let script = WITH_C.replace("libnative.a", "native.bin");
    worktree.write("leaf/build.rs", &script.replace("cargo::rustc-link-lib=static=native", "the source names it"));
    let link = "#[link(name = \"native.bin\", kind = \"static\", modifiers = \"+verbatim\")]\nextern \"C\" {";
    worktree.edit("leaf/src/lib.rs", "extern \"C\" {", link);
    check_that_an_edit_is_seen(&worktree);
}

#[test]
fn what_a_program_gets_through_another_crate_counts() {
    let desk = desk();
    let [one, two, three] = ["one", "two", "three"].map(|it| desk.worktree(it));
    one.build("build -p tool");
    two.write("leaf/native.c", &answering(2));
    assert_eq!(two.build("build -p tool"), ["leaf", "mid", "tool"]);
    assert_eq!((one.output("tool"), two.output("tool")), ("1\n".into(), "2\n".into()));
    assert_eq!(three.build("build -p tool"), [""; 0]);
    assert_eq!(three.output("tool"), "1\n");

    // Somebody puts another one in its place, and then the first one again. Cargo does not look at it for `tool`.
    let place = library(&three, "leaf");
    let [first, other] = [&place, &library(&two, "leaf")].map(|it| fs::read(it).unwrap());
    for (library, expected, compiled) in [(other, "2\n", &["tool"][..]), (first, "1\n", &[])] {
        fs::write(&place, library).unwrap();
        clean(&three, "tool");
        assert_eq!(three.build("build -p tool"), compiled);
        assert_eq!(three.prints(), expected);
    }
}

#[test]
fn what_nobody_uses_any_more_does_not_count() {
    let desk = desk();
    let [one, two, three] = ["one", "two", "three"].map(|it| desk.worktree(it));
    one.build("build -p tool");
    two.write("leaf/native.c", &answering(2));
    two.build("build -p tool");
    // Cargo gives the libraries of another version other names, and leaves the old ones there.
    for worktree in [&one, &two, &three] {
        worktree.write("leaf/native.c", &answering(3));
        worktree.edit("leaf/Cargo.toml", "0.1.0", "0.2.0");
    }
    assert_eq!(one.build("build -p tool"), ["build_script_build", "leaf", "mid", "tool"]);
    for worktree in [&two, &three] {
        assert_eq!(worktree.build("build -p tool"), [""; 0], "it does not matter which others are there");
        assert_eq!(worktree.output("tool"), "3\n");
    }
    two.write("leaf/native.c", &answering(1));
    two.edit("leaf/Cargo.toml", "0.2.0", "0.1.0");
    assert_eq!(two.build("build -p tool"), [""; 0], "it goes back to what the first one had");
    assert_eq!(two.output("tool"), "1\n");
}

#[test]
fn two_versions_of_a_crate_are_told_apart() {
    let members = "members = ['leaf', 'mid', 'mac', 'generated', 'here', 'app', 'tool']";
    let newer = |answer: u64| format!("unsigned long long newer(void) {{ return {answer}; }}\n");
    let desk = desk();
    for (file, text) in [
        ("Cargo.toml", format!("[workspace]\n{members}\nexclude = ['newer']\nresolver = '2'\n")),
        ("newer/Cargo.toml", package("leaf", "")),
        ("newer/build.rs", WITH_C.into()),
        ("newer/native.c", newer(5)),
        (
            "newer/src/lib.rs",
            "extern \"C\" { fn newer() -> u64; }\n\npub fn answered() -> u64 {\n    unsafe { newer() }\n}\n".into(),
        ),
        ("generated/Cargo.toml", package("generated", "[dependencies]\nleaf = { path = '../newer' }")),
        ("generated/src/lib.rs", "pub fn next() -> u64 {\n    leaf::answered()\n}\n".into()),
        (
            "tool/Cargo.toml",
            package("tool", "[dependencies]\nmid = { path = '../mid' }\ngenerated = { path = '../generated' }"),
        ),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{} {}\", mid::next(0), generated::next());\n}\n".into()),
    ] {
        desk.write(file, &text);
    }
    desk.commit();
    let build = |name: &str, answers: [u64; 2]| {
        let worktree = desk.worktree(name);
        worktree.write("leaf/native.c", &answering(answers[0]));
        worktree.write("newer/native.c", &newer(answers[1]));
        let compiled = worktree.build("build -p tool");
        assert_eq!(worktree.output("tool"), format!("{} {}\n", answers[0], answers[1]));
        compiled
    };
    build("one", [1, 5]);
    assert_eq!(build("two", [1, 6]), ["generated", "leaf", "tool"]);
    assert_eq!(build("three", [2, 5]), ["leaf", "mid", "tool"]);
    assert_eq!(build("both", [2, 6]), ["tool"], "nobody has linked these two together");
    assert_eq!(build("again", [1, 5]), [""; 0]);
}

#[test]
fn a_package_that_somebody_cleans_comes_back() {
    let desk = desk();
    let one = desk.worktree("one");
    one.build("build -p tool");
    for package in ["leaf", "mac", "tool"] {
        clean(&one, package);
        assert_eq!(one.build("build -p tool"), [""; 0], "{package}");
        assert_eq!(one.output("tool"), "1\n");
    }
    clean(&one, "leaf");
    one.write("leaf/native.c", &answering(2));
    assert_eq!(one.build("build -p tool"), ["leaf", "mid", "tool"]);
    assert_eq!(one.output("tool"), "2\n");
}

#[test]
fn features_come_and_go() {
    let desk = desk();
    for (file, feature) in [("mid/Cargo.toml", "leaf/hundred"), ("tool/Cargo.toml", "mid/hundred")] {
        let text = fs::read_to_string(desk.path("repository").join(file)).unwrap();
        desk.write(file, &format!("{text}\n[features]\nhundred = ['{feature}']\n"));
    }
    desk.commit();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    let build = |worktree: &Worktree, features: &str| {
        let compiled = worktree.build(&format!("build -p tool {features}"));
        (compiled, worktree.prints())
    };
    let (with, without) = ("--features hundred", "");
    assert_eq!(build(&one, without).1, "1\n");
    assert_eq!(build(&one, with).1, "101\n");
    for (features, expected) in [(with, "101\n"), (without, "1\n"), (with, "101\n")] {
        for worktree in [&two, &one] {
            let (compiled, printed) = build(worktree, features);
            assert_eq!(compiled, [""; 0], "{features}");
            assert_eq!(printed, expected);
        }
    }
}

#[test]
fn a_check_and_a_build_at_the_same_time() {
    let desk = desk();
    let both = |worktree: &Worktree| {
        thread::scope(|scope| {
            let builds = ["check -p tool", "build -p tool"].map(|it| scope.spawn(move || worktree.build(it)));
            Compiled::all(builds.map(|it| it.join().unwrap()))
        })
    };
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    both(&one);
    assert_eq!(both(&two), [""; 0]);
    two.write("leaf/native.c", &answering(2));
    both(&two);
    assert_eq!((one.output("tool"), two.output("tool")), ("1\n".into(), "2\n".into()));
}

/// Libraries that nobody could share, with their whole paths inside.
#[test]
fn what_plain_cargo_had_compiled_is_used_as_it_is() {
    let desk = desk();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    let plain = one.run(one.plain_cargo("build -p tool"));
    assert!(plain.success, "{}", plain.said);
    for worktree in [&one, &two] {
        worktree.edit("tool/src/main.rs", "mid::next(0)", "mid::next(3)");
    }
    assert_eq!(one.build("build -p tool"), ["tool"]);
    assert_eq!(one.output("tool"), "4\n");
    two.build("build -p tool");
    assert_eq!(two.output("tool"), "4\n");
    assert!(!desk.is_written_in("two/target/debug/tool", one.path.to_str().unwrap()));

    // What is compiled on top of them is for nobody else either, until they are gone.
    for worktree in [&one, &two] {
        worktree.edit("mid/src/lib.rs", "+ x", "+ x + 1");
        assert!(worktree.build("build -p mid").has("mid"));
    }
    fs::remove_dir_all(one.path.join("target")).unwrap();
    assert_eq!(one.build("build -p mid"), [""; 0]);
}

/// As when a project has chosen a version and somebody asks for another one. In `older.rs` that one has another layout.
/// Here they are two copies of the same.
#[test]
fn two_cargos_take_turns_in_one_target_directory() {
    let desk = desk();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    let turns = |worktree: &Worktree, expected: &str| {
        let turns = [Worktree::cargo, Worktree::newer_cargo, Worktree::cargo].map(|cargo| {
            let built = worktree.run(cargo(worktree, "build -p tool"));
            assert!(built.success, "{}", built.said);
            assert_eq!(worktree.output("tool"), expected);
            built.compiled
        });
        Compiled::all(turns)
    };
    turns(&one, "1\n");
    assert_eq!(turns(&two, "1\n"), [""; 0]);
    two.write("leaf/native.c", &answering(2));
    turns(&two, "2\n");
    assert_eq!(turns(&one, "1\n"), [""; 0]);
}
