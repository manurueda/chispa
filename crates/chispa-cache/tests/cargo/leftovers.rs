//! Target directories where a lot has happened. Before 1.100 Cargo keeps all the libraries of a profile in one folder and
//! deletes none, so there are some that nobody uses any more, others of the same crate, and whatever people did there.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::thread;

use crate::desk::{Compiled, Desk, WITH_C, Worktree, files};

/// `tool` prints what a C function in `leaf` answers. It only knows `mid`, whose metadata are the same whatever that is.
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
        (
            "tool/Cargo.toml",
            "[package]\nname = 'tool'\nversion = '0.1.0'\nedition = '2021'\n\n\
             [dependencies]\nmid = { path = '../mid' }\n",
        ),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{}\", mid::next(0));\n}\n"),
        ("app/src/main.rs", "fn main() {}\n"),
    ])
}

fn answering(answer: u64) -> String {
    format!("unsigned long long answer(void) {{ return {answer}; }}\n")
}

/// Has Cargo delete what it made of a package.
fn clean(worktree: &Worktree, package: &str) {
    let cleaned = worktree.run(worktree.cargo(&format!("clean -p {package}")));
    assert!(cleaned.success, "{}", cleaned.said);
}

/// What `tool` prints as it is, whatever plain Cargo would make of the sources.
fn printed(worktree: &Worktree) -> String {
    let output = Command::new(worktree.path.join("target/debug/tool")).output().unwrap();
    String::from_utf8(output.stdout).unwrap()
}

/// The library that Cargo has of a crate, with its code.
fn library(worktree: &Worktree, name: &str) -> PathBuf {
    let (start, folder) = (format!("/lib{name}-"), worktree.path.join("target/debug"));
    let is_it = |it: &PathBuf| it.to_string_lossy().contains(&start) && it.extension().is_some_and(|it| it == "rlib");
    files(folder).into_iter().find(is_it).unwrap()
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
        assert_eq!(printed(&three), expected);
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
    let package = |name: &str, version: &str, more: &str| {
        format!("[package]\nname = '{name}'\nversion = '{version}'\nedition = '2021'\n\n{more}")
    };
    let newer = |answer: u64| format!("unsigned long long newer(void) {{ return {answer}; }}\n");
    let desk = desk();
    for (file, text) in [
        ("Cargo.toml", format!("[workspace]\n{members}\nexclude = ['newer']\nresolver = '2'\n")),
        ("newer/Cargo.toml", package("leaf", "2.0.0", "")),
        ("newer/build.rs", WITH_C.into()),
        ("newer/native.c", newer(5)),
        (
            "newer/src/lib.rs",
            "extern \"C\" { fn newer() -> u64; }\n\npub fn answered() -> u64 {\n    unsafe { newer() }\n}\n".into(),
        ),
        ("generated/Cargo.toml", package("generated", "0.1.0", "[dependencies]\nleaf = { path = '../newer' }\n")),
        ("generated/src/lib.rs", "pub fn next() -> u64 {\n    leaf::answered()\n}\n".into()),
        (
            "tool/Cargo.toml",
            package(
                "tool",
                "0.1.0",
                "[dependencies]\nmid = { path = '../mid' }\ngenerated = { path = '../generated' }\n",
            ),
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
        (compiled, printed(worktree))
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
