//! Macros run inside the compiler and can look at anything, and neither rustc nor Cargo hears about it.
//! Whatever they looked at counts.

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use chispa_cache::Journal;

use crate::desk::{DOWNLOADS, Desk, WITH_C, Worktree, files, package};

/// `mid` keeps a text that a macro found with this code, given the directory of its package. `tool` prints it.
fn finding(code: &str) -> Desk {
    let macros = format!(
        "use proc_macro::TokenStream;\n\n\
        fn find(package: &std::path::Path) -> String {{\n    {code}\n}}\n\n\
        #[proc_macro]\npub fn found(_: TokenStream) -> TokenStream {{\n    \
        let package = std::env::var_os(\"CARGO_MANIFEST_DIR\").unwrap();\n    \
        format!(\"{{:?}}\", find(package.as_ref())).parse().unwrap()\n}}\n\n\
        #[proc_macro]\npub fn one(_: TokenStream) -> TokenStream {{\n    \"1u64\".parse().unwrap()\n}}\n"
    );
    let mid =
        "pub const FOUND: &str = mac::found!();\npub fn next(x: u64) -> u64 {\n    leaf::add(x, mac::one!())\n}\n";
    let tool = "fn main() {\n    println!(\"{} {}\", mid::next(2), mid::FOUND);\n}\n";
    Desk::with(&[
        ("mac/src/lib.rs", &macros),
        ("mid/src/lib.rs", mid),
        ("tool/src/main.rs", tool),
        ("mid/schema.txt", "users"),
        ("shared/words.txt", "hello"),
        ("mid/queries/1.sql", "select"),
    ])
}

/// What we put in the compiler to see them can be deleted or damaged, like everything in a cache.
#[test]
fn whoever_watches_them_is_replaced_if_it_is_damaged() {
    let desk = Desk::new();
    desk.worktree("one").build("build -p tool");
    let watcher = || {
        let mut ours = fs::read_dir(desk.path("cache")).unwrap().map(|it| it.unwrap().path());
        ours.find(|it| it.extension().is_some_and(|it| it == "dylib"))
    };
    let whole = watcher().map(|it| fs::read(it).unwrap());
    let damages: [fn(&std::path::Path); 3] = [
        |it| fs::remove_file(it).unwrap(),
        |it| fs::write(it, &fs::read(it).unwrap()[..1000]).unwrap(),
        |it| fs::write(it, "this is not a library").unwrap(),
    ];
    for (at, damage) in damages.into_iter().enumerate() {
        watcher().iter().for_each(|it| damage(it));
        let build = |name: &str, then: &str| {
            let worktree = desk.worktree(&format!("{name}-{at}"));
            worktree.edit("mid/src/lib.rs", "x: u64", &format!("x: u64, _: [u8; {at}{then}]"));
            worktree.build("build -p mid")
        };
        assert_eq!(build("first", "1"), ["mid"]);
        // From now on we can see again.
        assert_eq!(build("second", "2"), ["mid"]);
        assert_eq!(build("third", "2"), [""; 0]);
        assert_eq!(watcher().map(|it| fs::read(it).unwrap()), whole);
    }
}

/// Before 1.100 Cargo leaves all the libraries of a profile together, also those that nobody uses any more. The
/// compiler opens every one that has the name of the macro that it looks for.
#[test]
fn an_older_version_of_a_macro_that_is_still_there_is_not_a_part_of_the_program() {
    let desk = Desk::new();
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    one.build("build -p tool");
    for worktree in [&one, &two] {
        worktree.edit("mac/Cargo.toml", "0.1.0", "0.2.0");
    }
    assert_eq!(one.build("build -p tool"), ["mac", "mid", "tool"]);
    assert_eq!(two.build("build -p tool"), [""; 0], "it has only the new one");
    assert_eq!(two.output("tool"), one.output("tool"));
}

/// Builds in a worktree, in another one with a change that the macro would see, and in one more without it.
/// Only the change makes a difference.
#[track_caller]
fn check(code: &str, change: impl Fn(&Worktree), expected: &str) {
    let desk = finding(code);
    let [one, changed, same] = ["one", "changed", "same"].map(|it| desk.worktree(it));
    one.build("build -p tool");
    change(&changed);
    assert_eq!(changed.build("build -p tool"), ["mid", "tool"], "{code}");
    assert!(changed.output("tool").contains(expected), "{code}: {}", changed.output("tool"));
    assert_eq!(same.build("build -p tool"), [""; 0], "{code}");
    assert_eq!(same.output("tool"), one.output("tool"));
}

#[test]
fn a_file_that_it_reads() {
    let code = "std::fs::read_to_string(package.join(\"schema.txt\")).unwrap()";
    check(code, |it| it.write("mid/schema.txt", "orders"), "orders");
    let code = "std::fs::read_to_string(package.join(\"../shared/words.txt\")).unwrap()";
    check(code, |it| it.write("shared/words.txt", "bye"), "bye");
}

/// We are signed in a release. macOS lets no library of somebody else into a program like that, and it takes away the
/// variables that ask for one. It is rustc that we watch, but rustc is started by us, and starts us to link.
#[test]
fn a_file_that_it_reads_when_we_are_signed() {
    let desk = finding("std::fs::read_to_string(package.join(\"schema.txt\")).unwrap()");
    let signed = desk.path("signed");
    fs::copy(env!("CARGO_BIN_EXE_chispa-rustc"), &signed).unwrap();
    let allowed = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/release.entitlements");
    let mut sign = Command::new("codesign");
    sign.args(["--force", "--sign", "-", "--options", "runtime", "--entitlements", allowed]).arg(&signed);
    assert!(sign.status().unwrap().success());

    let [one, changed, same] = ["one", "changed", "same"].map(|it| desk.worktree(it));
    changed.write("mid/schema.txt", "orders");
    let build = |it: &Worktree| it.run(it.cargo("build -p tool").env("RUSTC_WRAPPER", &signed));
    let first = build(&one);
    assert!(first.success, "{}", first.said);
    assert_eq!(build(&changed).compiled, ["mid", "tool"]);
    assert!(changed.output("tool").contains("orders"));
    assert_eq!(build(&same).compiled, [""; 0]);
}

/// A repository with a workspace in a folder. There a macro looks for `shared/words.txt` upwards, as `dotenvy` does
/// with `.env`, and a program prints it.
fn with_a_workspace_inside() -> Desk {
    let macros = "use proc_macro::TokenStream;\n\n#[proc_macro]\npub fn words(_: TokenStream) -> TokenStream {\n    \
        let package = std::path::PathBuf::from(std::env::var_os(\"CARGO_MANIFEST_DIR\").unwrap());\n    \
        let mut above = package.ancestors().map(|it| it.join(\"shared/words.txt\"));\n    \
        format!(\"include_str!({:?})\", above.find(|it| it.exists()).unwrap()).parse().unwrap()\n}\n";
    Desk::with(&[
        ("rust/Cargo.toml", "[workspace]\nmembers = ['reads', 'says']\nresolver = '2'\n"),
        ("rust/reads/Cargo.toml", &package("reads", "[lib]\nproc-macro = true")),
        ("rust/reads/src/lib.rs", macros),
        ("rust/says/Cargo.toml", &package("says", "[dependencies]\nreads = { path = '../reads' }")),
        ("rust/says/src/main.rs", "fn main() {\n    println!(\"{}\", reads::words!());\n}\n"),
        ("shared/words.txt", "hello"),
    ])
}

/// The workspace can be in a folder of the repository, and use what is next to it.
#[test]
fn a_file_of_the_repository_that_is_not_in_the_workspace() {
    check_next_to_the_workspace(true);
}

/// The same in two copies that no repository knows about, as somebody without Git has them.
#[test]
fn a_file_next_to_a_workspace_that_is_in_no_repository() {
    check_next_to_the_workspace(false);
}

#[track_caller]
fn check_next_to_the_workspace(is_in_git: bool) {
    let desk = with_a_workspace_inside();
    let [one, two] = ["one", "two"].map(|name| {
        let mut worktree = desk.worktree(name);
        if !is_in_git {
            fs::remove_file(worktree.path.join(".git")).unwrap();
        }
        worktree.path.push("rust");
        worktree
    });
    two.write("../shared/words.txt", "bye");
    one.build("build");
    assert_eq!(two.build("build"), ["says"]);
    assert_eq!(two.output("says"), "bye\n");
    // Cargo has to know which file it is.
    two.write("../shared/words.txt", "good night");
    assert_eq!(two.build("build"), ["says"]);
    assert_eq!(two.output("says"), "good night\n");
}

/// Somebody has moved the workspace since then, and now there is another folder on the way up.
#[test]
fn a_workspace_that_is_somewhere_else_in_its_repository() {
    let desk = with_a_workspace_inside();
    let [mut one, mut two, mut same] = ["one", "two", "same"].map(|it| desk.worktree(it));
    fs::create_dir(two.path.join("code")).unwrap();
    fs::rename(two.path.join("rust"), two.path.join("code/rust")).unwrap();
    two.write("code/shared/words.txt", "bye");
    [&mut one, &mut same].into_iter().for_each(|it| it.path.push("rust"));
    two.path.push("code/rust");
    one.build("build");
    two.build("build");
    assert_eq!(two.output("says"), "bye\n");
    assert_eq!(same.build("build"), [""; 0]);
    assert_eq!(same.output("says"), "hello\n");
}

/// Cargo goes by the names that it is given, and the system says where a program runs without links. And on some
/// machines we do not see what macros read.
#[test]
fn a_file_that_it_reads_in_a_worktree_with_another_name() {
    let desk = finding("std::fs::read_to_string(package.join(\"schema.txt\")).unwrap()");
    let one = desk.worktree("one");
    symlink(&one.path, desk.path("link")).unwrap();
    let build = format!("build -p tool --manifest-path {}", desk.path("link/Cargo.toml").display());
    let blinder = "/usr/lib/libSystem.B.dylib";
    for (words, blinder) in [("users", blinder), ("orders", blinder), ("names", "")] {
        one.write("mid/schema.txt", words);
        // Cargo does not know about that file either.
        one.edit("mid/src/lib.rs", "FOUND", "FOUND");
        let mut cargo = one.cargo(&build);
        if !blinder.is_empty() {
            cargo.env("DYLD_INSERT_LIBRARIES", blinder);
        }
        let built = one.run(cargo);
        assert!(built.success, "{}", built.said);
        assert!(one.output("tool").contains(words), "{built:?}");
    }
}

/// As `dotenvy` does if there is no `.env` in the worktree.
#[test]
fn a_file_that_it_looks_for_above_the_worktree_and_does_not_find() {
    let code = "let mut all = package.ancestors().map(|it| it.join(\"shared/above.txt\"));\n    \
        all.find_map(|it| std::fs::read_to_string(it).ok()).unwrap_or(\"nothing\".into())";
    let desk = finding(code);
    let [one, two, three] = ["one", "some/deep/two", "others/three"].map(|it| desk.worktree(it));
    assert!(one.build("build -p tool").has("mid"));
    assert_eq!(two.build("build -p tool"), [""; 0], "nobody finds anything from there either");
    three.write("../shared/above.txt", "hello");
    assert!(three.build("build -p tool").has("mid"));
    assert_eq!([&one, &two, &three].map(|it| it.output("tool")), ["3 nothing\n", "3 nothing\n", "3 hello\n"]);
}

/// And then it goes on upwards until there is one.
#[test]
fn a_file_that_it_finds_above_the_worktree() {
    for file in ["above.txt", "shared/above.txt"] {
        let code = "package.ancestors().find_map(|it| std::fs::read_to_string(it.join(FILE)).ok()).unwrap()";
        let desk = finding(&code.replace("FILE", &format!("{file:?}")));
        for (folder, words) in [("some", "hello"), ("others", "bye")] {
            let worktree = desk.worktree(&format!("{folder}/tree"));
            worktree.write(&format!("../{file}"), words);
            assert!(worktree.build("build -p tool").has("mid"), "{file}");
            assert_eq!(worktree.output("tool"), format!("3 {words}\n"));
            // It is the same for whoever is in that folder too.
            let neighbour = desk.worktree(&format!("{folder}/another"));
            assert!(!neighbour.build("build -p tool").has("mid"), "{file}");
            assert_eq!(neighbour.output("tool"), format!("3 {words}\n"));
        }
    }
}

/// Next to the worktrees there can be something for each one of them, with its name.
#[test]
fn a_file_that_has_the_name_of_the_worktree() {
    for file in [
        "worktree.with_extension(\"txt\")",
        "worktree.with_file_name(\"data\").join(worktree.file_name().unwrap())",
        "worktree.join(\"../data\").join(worktree.file_name().unwrap())",
    ] {
        for (first, second) in [("vanilla", "lemon"), ("nothing", "lemon")] {
            let desk = finding(&format!(
                "let worktree = package.parent().unwrap();\n    \
                 std::fs::read_to_string({file}).unwrap_or(\"nothing\".into())"
            ));
            for (name, words) in [("one", first), ("two", second)] {
                let worktree = desk.worktree(name);
                for place in [format!("../{name}.txt"), format!("../data/{name}")] {
                    if words != "nothing" {
                        worktree.write(&place, words);
                    }
                }
                worktree.build("build -p tool");
                assert_eq!(worktree.output("tool"), format!("3 {words}\n"), "{name} reads {file}, after {first}");
            }
        }
    }
}

/// Its package is in the same place for all. Where Cargo builds is not, and from there it gets to the worktree.
#[test]
fn a_file_that_a_download_finds_in_the_worktree() {
    let macros = "use proc_macro::TokenStream;\n\n#[proc_macro]\npub fn flavour(_: TokenStream) -> TokenStream {\n    \
        let made = std::env::var(\"OUT_DIR\").unwrap();\n    \
        let mut all = std::path::Path::new(&made).ancestors().map(|it| it.join(\"flavour.txt\"));\n    \
        let text = all.find_map(|it| std::fs::read_to_string(it).ok()).unwrap_or(\"none\".into());\n    \
        format!(\"{text:?}\").parse().unwrap()\n}\n";
    let downloaded = |file: &str| format!("{DOWNLOADS}/{file}");
    let desk = Desk::with(&[
        (&downloaded("mac-1.0.0/Cargo.toml"), &package("mac", "[lib]\nproc-macro = true")),
        (&downloaded("mac-1.0.0/src/lib.rs"), macros),
        (&downloaded("dep-1.0.0/Cargo.toml"), &package("dep", "[dependencies]\nmac = { path = '../mac-1.0.0' }")),
        (&downloaded("dep-1.0.0/build.rs"), "fn main() {}"),
        (&downloaded("dep-1.0.0/src/lib.rs"), "pub const FLAVOUR: &str = mac::flavour!();\n"),
        (
            "tool/Cargo.toml",
            &package("tool", &format!("[dependencies]\ndep = {{ path = '../{DOWNLOADS}/dep-1.0.0' }}")),
        ),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{}\", dep::FLAVOUR);\n}\n"),
    ]);
    for (name, words) in [("one", "vanilla"), ("two", "lemon"), ("three", "none"), ("four", "none")] {
        let worktree = desk.worktree(name);
        if words != "none" {
            worktree.write("flavour.txt", words);
        }
        let compiled = worktree.build("build -p tool");
        assert_eq!(worktree.output("tool"), format!("{words}\n"), "{name}");
        assert!(name != "four" || compiled == [""; 0], "nobody finds anything from there either: {compiled:?}");
    }
}

/// The same with a build script, so that Cargo tells the macro where it builds.
fn finding_from_there(code: &str) -> Desk {
    let desk =
        finding(&format!("let made = std::path::PathBuf::from(std::env::var(\"OUT_DIR\").unwrap());\n    {code}"));
    desk.write("mid/build.rs", "fn main() {}\n");
    desk.write("flavour.txt", "vanilla");
    desk.commit();
    desk
}

/// From a target directory that is somewhere else, the way up does not lead to the worktree.
#[test]
fn a_file_that_it_finds_above_a_target_directory() {
    let code = "let mut all = made.ancestors().map(|it| it.join(\"above.txt\"));\n    \
        all.find_map(|it| std::fs::read_to_string(it).ok()).unwrap_or(\"nothing\".into())";
    for [first, second] in [["hello", "bye"], ["hello", "nothing"], ["nothing", "hello"]] {
        let desk = finding_from_there(code);
        // The folders have names of their own, because one that is called after a worktree is only for that one.
        for (name, folder, words) in [("one", "slow", first), ("two", "fast", second)] {
            let (worktree, folder) = (desk.worktree(name), desk.path("builds").join(folder));
            if words != "nothing" {
                fs::create_dir_all(&folder).unwrap();
                fs::write(folder.join("above.txt"), words).unwrap();
            }
            let target = folder.join("deep/target");
            let compiled = worktree.build_in(&target, "build -p tool");
            assert!(compiled.has("mid"), "{words} after {first}: {compiled:?}");
            assert_eq!(worktree.output_in(&target, "tool"), format!("3 {words}\n"), "{name}, after {first}");
            // It is the same for whoever builds next to it.
            let neighbour = desk.worktree(&format!("neighbour-of-{name}"));
            let target = folder.join("deep/another");
            assert_eq!(neighbour.build_in(&target, "build -p tool"), [""; 0], "{name}, after {first}");
            assert_eq!(neighbour.output_in(&target, "tool"), format!("3 {words}\n"));
        }
    }
}

/// Our own engine has a directory of its own in the usual one, and anybody can build somewhere else. From each of them
/// the worktree is in another direction, and the list of what a macro looked at does not say how it got there.
#[test]
fn the_way_from_where_cargo_builds_to_the_worktree() {
    let code = "let profile = made.ancestors().find(|it| it.ends_with(\"debug\")).unwrap();\n    \
        let root = profile.ancestors().nth(2).unwrap();\n    \
        std::fs::read_to_string(root.join(\"flavour.txt\")).unwrap_or(\"nothing\".into())";
    let mut all = [
        ("one", "one/target", "vanilla"),
        ("two", "two/target/chispa", "nothing"),
        ("three", "builds/three", "nothing"),
    ];
    for _ in 0..2 {
        let desk = finding_from_there(code);
        for (name, target, words) in all {
            let (worktree, target) = (desk.worktree(name), desk.path(target));
            worktree.build_in(&target, "build -p tool");
            assert_eq!(worktree.output_in(&target, "tool"), format!("3 {words}\n"), "{name} among {all:?}");
        }
        // Where the way is the same one, nobody compiles it again.
        let four = desk.worktree("four");
        assert_eq!(four.build_in(&four.path.join("target/chispa"), "build -p tool"), [""; 0]);
        all.reverse();
    }
    // Most of them start from their package, and then it does not matter where Cargo builds.
    let desk = finding_from_there("assert!(made.is_absolute());\n    String::from(\"ours\")");
    let one = desk.worktree("one");
    one.build("build -p tool");
    assert_eq!(one.build_in(&one.path.join("target/chispa"), "build -p tool"), [""; 0]);
    let desk = finding("std::fs::read_to_string(package.join(\"../shared/words.txt\")).unwrap()");
    let one = desk.worktree("one");
    one.build("build -p tool");
    assert_eq!(one.build_in(&one.path.join("target/chispa"), "build -p tool"), [""; 0]);
}

/// The other way round: from the worktree to what is in the usual place, by somebody who does not ask whether Cargo
/// builds there.
#[test]
fn what_is_where_cargo_usually_builds() {
    let by_macro = "mac::found!()";
    let by_rustc = "include_str!(concat!(env!(\"ROOT\"), \"target/debug/words.txt\"))";
    for found in [by_macro, by_rustc] {
        let desk = finding("std::fs::read_to_string(package.with_file_name(\"target/debug/words.txt\")).unwrap()");
        desk.write(".cargo/config.toml", "[env]\nROOT = { value = \"\", relative = true, force = true }\n");
        let source = fs::read_to_string(desk.path("repository/mid/src/lib.rs")).unwrap();
        desk.write("mid/src/lib.rs", &source.replace(by_macro, found));
        desk.commit();
        for (target, words) in [("one/target", "hello"), ("two/target/chispa", "bye")] {
            let worktree = desk.worktree(&target[..3]);
            let target = desk.path(target);
            worktree.write("target/debug/words.txt", words);
            fs::create_dir_all(target.join("debug")).unwrap();
            fs::write(target.join("debug/words.txt"), "hello").unwrap();
            worktree.build_in(&target, "build -p tool");
            assert_eq!(worktree.output_in(&target, "tool"), format!("3 {words}\n"), "{found} in {}", target.display());
        }
    }
}

/// The compiler is told where to find its libraries, and a macro runs inside.
#[test]
fn what_it_learns_from_the_arguments_of_the_compiler() {
    let desk = finding(
        "let made = std::env::args().find_map(|it| Some(it.strip_prefix(\"mac=\")?.to_owned())).unwrap();\n    \
         let profile = std::path::Path::new(&made).ancestors().find(|it| it.ends_with(\"debug\")).unwrap();\n    \
         profile.ancestors().nth(2).unwrap().join(\"Cargo.toml\").exists().to_string()",
    );
    for (target, said) in [("one/target", "3 true\n"), ("two/target/chispa", "3 false\n")] {
        let worktree = desk.worktree(&target[..3]);
        let target = desk.path(target);
        worktree.build_in(&target, "build -p tool");
        assert_eq!(worktree.output_in(&target, "tool"), said, "{}", target.display());
    }
}

/// Cargo goes by the names that it is given, and the system says where a program runs without links. Each of them has
/// its own way up. Nobody else gets anything from such a worktree today, so this would only fail if that changes.
#[test]
fn what_is_near_a_worktree_behind_a_link() {
    let code = "let up = |from: &std::path::Path| {\n        \
            let mut all = from.ancestors().map(|it| it.join(\"above.txt\"));\n        \
            all.find_map(|it| std::fs::read_to_string(it).ok()).unwrap_or(\"nothing\".into())\n    };\n    \
        format!(\"{} {}\", up(package), up(&std::env::current_dir().unwrap()))";
    let desk = finding(code);
    fs::create_dir(desk.path("links")).unwrap();
    let above = |place: &str, words: &str| fs::write(desk.path(place).join("above.txt"), words).unwrap();
    let build = |worktree: &Worktree, link: &str| {
        let place = desk.path("links").join(link).join(worktree.path.file_name().unwrap());
        let manifest = format!("--manifest-path {}/Cargo.toml", place.display());
        let built = worktree.run(worktree.cargo(&format!("build -p tool {manifest}")));
        assert!(built.success, "{}", built.said);
        // In the same way, or it would start from other names.
        let mut plain = worktree.plain_cargo(&format!("build -p tool {manifest}"));
        plain.env("CARGO_TARGET_DIR", worktree.path.join("target/plain"));
        assert!(plain.output().unwrap().status.success());
        let [ours, theirs] = ["target/debug/tool", "target/plain/debug/tool"].map(|it| {
            let output = std::process::Command::new(worktree.path.join(it)).output().unwrap();
            String::from_utf8(output.stdout).unwrap()
        });
        assert_eq!(ours, theirs, "{}", place.display());
        ours
    };
    for (name, words) in [("one", "hello"), ("two", "nothing"), ("three", "bye")] {
        let worktree = desk.worktree(&format!("disk/of-{name}/{name}"));
        symlink(desk.path(&format!("disk/of-{name}")), desk.path("links").join(name)).unwrap();
        if words != "nothing" {
            above(&format!("disk/of-{name}"), words);
        }
        assert_eq!(build(&worktree, name), format!("3 {words} {words}\n"));
        if name == "two" {
            // Only one of the two ways leads here.
            for (place, said) in [("disk", "3 nothing late\n"), ("links", "3 late late\n")] {
                above(place, "late");
                worktree.edit("mid/src/lib.rs", "FOUND", "FOUND");
                assert_eq!(build(&worktree, name), said);
            }
            fs::remove_file(desk.path("disk/above.txt")).unwrap();
            fs::remove_file(desk.path("links/above.txt")).unwrap();
        }
    }
}

#[test]
fn a_file_that_it_looks_for_and_does_not_find() {
    let code = "std::fs::read_to_string(package.join(\"override.txt\")).unwrap_or(\"usual\".into())";
    check(code, |it| it.write("mid/override.txt", "special"), "special");
    let code = "package.join(\"deep/override.txt\").exists().to_string()";
    check(code, |it| it.write("mid/deep/override.txt", ""), "true");
    // Whoever does not follow links finds this one, although there is nothing behind it.
    let code = "package.join(\"link\").is_symlink().to_string()";
    check(code, |it| symlink("nothing", it.path.join("mid/link")).unwrap(), "true");
}

#[test]
fn the_names_in_a_folder() {
    let code = "let files = std::fs::read_dir(package.join(\"queries\")).unwrap();\n    \
        let mut names: Vec<_> = files.map(|it| it.unwrap().file_name().into_string().unwrap()).collect();\n    \
        names.sort();\n    names.join(\",\")";
    check(code, |it| it.write("mid/queries/2.sql", ""), "1.sql,2.sql");
    // The macro does not know that it is only what an editor left.
    check(code, |it| it.write("mid/queries/1.sql~", ""), "1.sql,1.sql~");
}

#[test]
fn whether_something_is_a_file_or_a_folder() {
    let change = |it: &Worktree| {
        fs::remove_file(it.path.join("mid/schema.txt")).unwrap();
        fs::create_dir(it.path.join("mid/schema.txt")).unwrap();
    };
    check("package.join(\"schema.txt\").is_dir().to_string()", change, "true");
}

/// It is also what tells one from the other for a function that is not in the standard library.
#[test]
fn what_it_finds_out_in_another_way() {
    let code = "std::fs::metadata(package.join(\"schema.txt\")).unwrap().len().to_string()";
    check(code, |it| it.write("mid/schema.txt", "all the users"), "13");
    let code = "extern \"C\" { fn scandir(folder: *const u8, all: *mut *mut u8, _: usize, _: usize) -> i32; }\n    \
        let folder = std::ffi::CString::new(package.join(\"queries\").to_str().unwrap()).unwrap();\n    \
        unsafe { scandir(folder.as_ptr().cast(), &mut std::ptr::null_mut(), 0, 0) }.to_string()";
    check(code, |it| it.write("mid/queries/2.sql", ""), "4");
}

/// How a program asks the kernel for its own number, without any function in between.
const ASKS_THE_KERNEL: &str = match (cfg!(target_os = "macos"), cfg!(target_arch = "aarch64")) {
    (true, true) => "\"svc #0x80\", inout(\"x16\") 20usize => _, out(\"x0\") pid, out(\"x1\") _",
    (false, true) => "\"svc #0\", in(\"x8\") 172usize, out(\"x0\") pid",
    (true, false) => {
        "\"syscall\", inout(\"rax\") 0x2000014usize => pid, out(\"rcx\") _, out(\"r11\") _, out(\"rdx\") _"
    }
    (false, false) => "\"syscall\", inout(\"rax\") 39usize => pid, out(\"rcx\") _, out(\"r11\") _",
};

/// We would not know when the answer is another one.
#[test]
fn what_nobody_can_follow() {
    let kernel =
        format!("let pid: usize;\n    unsafe {{ std::arch::asm!({ASKS_THE_KERNEL}) }};\n    (pid > 0).to_string()");
    for code in [
        &*kernel,
        "extern \"C\" { fn getuid() -> u32; }\n    unsafe { getuid() }.to_string()",
        "extern \"C\" { fn tempnam(folder: usize, start: usize) -> usize; }\n    \
         (unsafe { tempnam(0, 0) } > 0).to_string()",
        "std::env::args().count().to_string()",
    ] {
        let desk = finding(code);
        for name in ["one", "two"] {
            assert!(desk.worktree(name).build("build -p tool").has("mid"), "{name}, {code}");
        }
    }
}

#[test]
fn where_a_link_leads_to() {
    let desk = finding(
        "let file = std::fs::canonicalize(package.join(\"current\")).unwrap();\n    \
         file.file_name().unwrap().to_str().unwrap().to_owned()",
    );
    desk.write("mid/other.txt", "orders");
    symlink("schema.txt", desk.path("repository/mid/current")).unwrap();
    desk.commit();
    let [one, two, same] = ["one", "two", "same"].map(|it| desk.worktree(it));
    one.build("build -p tool");
    fs::remove_file(two.path.join("mid/current")).unwrap();
    symlink("other.txt", two.path.join("mid/current")).unwrap();
    assert_eq!(two.build("build -p tool"), ["mid", "tool"]);
    assert!(two.output("tool").contains("other.txt"));
    assert_eq!(same.build("build -p tool"), [""; 0]);
}

/// The answer is another one every time, so there is nothing to share.
#[test]
fn what_time_it_is() {
    let desk = finding("format!(\"{:?}\", std::time::SystemTime::now()).split_off(20)");
    for name in ["one", "two"] {
        let compiled = desk.worktree(name).build("build -p tool");
        assert!(compiled.has("mid") && compiled.has("tool"), "{compiled:?}");
    }
    let desk = finding("format!(\"{}\", std::time::Instant::now().elapsed().as_secs())");
    desk.worktree("one").build("build -p tool");
    assert_eq!(
        desk.worktree("two").build("build -p tool"),
        [""; 0],
        "to measure how long something takes is all right"
    );
}

/// Nobody can say what somebody else would get, so there is nothing to share either.
#[test]
fn what_it_gets_from_the_network_or_from_all_the_variables() {
    for code in [
        "std::net::TcpStream::connect(\"127.0.0.1:1\").is_ok().to_string()",
        // Every Mac has it. If there were nothing, that would be an answer like any other.
        "std::os::unix::net::UnixStream::connect(\"/var/run/mDNSResponder\").is_ok().to_string()",
        "std::env::vars_os().count().to_string()",
    ] {
        let desk = finding(code);
        for name in ["one", "two"] {
            // Some versions of rustc make the same library of it, and then the program with it is for everybody.
            let compiled = desk.worktree(name).build("build -p tool");
            assert!(compiled.has("mid"), "{name}, {code}: {compiled:?}");
        }
    }
}

#[test]
fn a_program_that_it_runs_can_look_at_anything() {
    let asks_cargo = "std::process::Command::new(std::env::var(\"CARGO\").unwrap())\n        \
        .arg(\"locate-project\").output().unwrap();\n    ";
    for before in ["", asks_cargo] {
        let code = "let mut cat = std::process::Command::new(\"cat\");\n    \
            String::from_utf8(cat.arg(package.join(\"schema.txt\")).output().unwrap().stdout).unwrap()";
        let desk = finding(&(before.to_owned() + code));
        let (one, two) = (desk.worktree("one"), desk.worktree("two"));
        one.build("build -p tool");
        two.write("mid/schema.txt", "orders");
        assert_eq!(two.build("build -p tool"), ["mid", "tool"], "{before}");
        assert!(two.output("tool").contains("orders"));
    }
}

/// Some macros ask for that, to find out what a crate is called there. Cargo looks for it in every folder above.
#[test]
fn what_cargo_says_about_the_workspace() {
    let code = "let mut cargo = std::process::Command::new(std::env::var(\"CARGO\").unwrap());\n    \
        cargo.args([\"locate-project\", \"--workspace\", \"--message-format=plain\"]);\n    \
        let found = cargo.current_dir(package.join(\"queries\")).output().unwrap().stdout;\n    \
        String::from_utf8(found).unwrap().ends_with(\"queries/Cargo.toml\\n\").to_string()";
    check(code, |it| it.write("mid/queries/Cargo.toml", "[workspace]\n"), "true");
}

#[test]
fn a_variable_that_it_reads() {
    let desk = finding("std::env::var(\"FLAVOUR\").unwrap_or(\"none\".into())");
    let build = |name: &str, flavour: Option<&str>| {
        let worktree = desk.worktree(name);
        let mut cargo = worktree.cargo("build -p tool");
        flavour.map(|it| cargo.env("FLAVOUR", it));
        let built = worktree.run(cargo);
        assert!(built.success, "{}", built.said);
        assert_eq!(worktree.prints(), format!("3 {}\n", flavour.unwrap_or("none")));
        built.compiled
    };
    assert!(build("one", None).has("mid"));
    assert_eq!(build("two", Some("salado")), ["mid", "tool"]);
    assert_eq!(build("three", Some("salado")), [""; 0]);
    assert_eq!(build("four", None), [""; 0]);
    assert!(!desk.is_written_in("cache/store/records", "salado"), "values can be secrets");
}

/// Then the library has no machine code, and in what there is in its place nobody finds the bytes of a text.
#[test]
fn where_the_crate_is_also_if_the_program_is_optimized_as_a_whole() {
    let desk = finding("package.display().to_string()");
    // Unlike a constant, others do not see what this has inside.
    let mid = "#[inline(never)]\npub fn found() -> &'static str {\n    mac::found!()\n}\n\n\
        pub fn next(x: u64) -> u64 {\n    leaf::add(x, mac::one!())\n}\n";
    desk.write("mid/src/lib.rs", mid);
    desk.write("tool/src/main.rs", "fn main() {\n    println!(\"{} {}\", mid::next(2), mid::found());\n}\n");
    desk.commit();
    let mut hidden = 0;
    for (name, lto) in [("one", "fat"), ("another", "fat"), ("a-third", "thin"), ("the-last-one", "thin")] {
        let worktree = desk.worktree(name);
        let compiled = worktree.build_as_a_whole("build -p tool", lto);
        let place = worktree.path.join("mid").display().to_string();
        assert_eq!(worktree.output("tool"), format!("3 {place}\n"), "{name}");
        assert!(compiled.has("mid"), "{name}: {compiled:?}");
        let entry = Journal::new(&desk.path("cache")).entries().into_iter().rfind(|it| it.what == "mid").unwrap();
        assert_eq!(entry.unshared.as_deref(), Some("it has its own directory inside"));
        let is_library = |it: &&PathBuf| {
            it.extension().is_some_and(|it| it == "rlib") && it.file_name().unwrap().to_str().unwrap().contains("mid")
        };
        let library = files(worktree.path.join("target/debug")).iter().find(is_library).unwrap().display().to_string();
        hidden += usize::from(!desk.is_written_in(&library, &place));
    }
    assert!(hidden > 0, "it is there byte by byte in all of them, so this tests nothing");
}

#[test]
fn what_it_changes_changes_in_every_worktree() {
    for (code, place, is_there) in [
        ("std::fs::write(package.join(\"new\"), \"export {}\")", "mid/new", true),
        ("std::fs::create_dir(package.join(\"new\"))", "mid/new", true),
        ("std::os::unix::fs::symlink(\"schema.txt\", package.join(\"new\"))", "mid/new", true),
        ("std::fs::rename(package.join(\"schema.txt\"), package.join(\"new\"))", "mid/schema.txt", false),
        ("std::fs::remove_file(package.join(\"schema.txt\"))", "mid/schema.txt", false),
    ] {
        let desk = finding(&format!("{code}.unwrap();\n    String::new()"));
        for name in ["one", "two"] {
            let worktree = desk.worktree(name);
            worktree.build("build -p tool");
            assert_eq!(worktree.path.join(place).exists(), is_there, "{name}: {code}");
        }
    }
}

/// We do not notice any of these, and the documentation of the cache says so. Whoever finds a way to takes them from
/// there and from here.
#[test]
fn what_nobody_sees_is_for_everybody() {
    let desk = finding(
        "let chance = std::collections::HashSet::from([1, 2, 3, 4, 5, 6, 7, 8, 9]);\n    \
        let date = std::fs::metadata(package.join(\"schema.txt\")).unwrap().modified().unwrap();\n    \
        format!(\"{chance:?} {date:?} {}\", package.as_os_str().len())",
    );
    let [one, another] = ["one", "another"].map(|it| desk.worktree(it));
    one.build("build -p tool");
    assert_eq!(another.build("build -p tool"), [""; 0]);
    assert_eq!(another.prints(), one.prints());
}

/// `rust-embed` writes it next to each file, and a server says it to browsers. If that is the date of another worktree,
/// or the one of before somebody went back to a version, they can stay with what they have.
#[test]
fn when_a_file_was_changed_that_is_put_into_a_program_with_that() {
    let desk = finding(
        "let file = package.join(\"schema.txt\");\n    \
        let date = std::fs::metadata(&file).unwrap().modified().unwrap();\n    \
        format!(\"{} {date:?}\", std::fs::read_to_string(file).unwrap())",
    );
    let uses = "[dependencies]\nleaf = { path = '../leaf' }\nmac = { package = 'rust-embed-impl', path = '../mac' }";
    desk.write("mac/Cargo.toml", &package("rust-embed-impl", "[lib]\nproc-macro = true"));
    desk.write("mid/Cargo.toml", &package("mid", uses));
    desk.commit();
    // If somebody says that a file was changed before it was made, a Mac says that it was made then too.
    let [one, same, another] = [("one", 1), ("same", 1), ("another", 2)].map(|(name, day)| {
        let (worktree, date) = (desk.worktree(name), UNIX_EPOCH + Duration::from_secs(day * 24 * 60 * 60));
        File::open(worktree.path.join("mid/schema.txt")).unwrap().set_modified(date).unwrap();
        worktree
    });
    one.build("build -p tool");
    assert_eq!(same.build("build -p tool"), [""; 0]);
    assert_eq!(another.build("build -p tool"), ["mid", "tool"]);
    assert_eq!(same.output("tool"), one.output("tool"));
    assert_ne!(another.output("tool"), one.output("tool"));
    one.build("check -p tool");
    assert_eq!(another.build("check -p tool"), [""; 0], "what is only checked has no dates");
}

/// The crate that uses a macro of another one only has the metadata of the crate in between, and the native code
/// of a macro leaves no trace in there.
///
/// `make` makes the worktrees.
fn check_a_macro_that_comes_through_another_crate(make: impl for<'a> Fn(&'a Desk, &str) -> Worktree<'a>) {
    let macros = "use proc_macro::TokenStream;\n\nextern \"C\" { fn answer() -> u64; }\n\n\
        #[proc_macro]\npub fn one(_: TokenStream) -> TokenStream {\n    \
        format!(\"{}u64\", unsafe { answer() }).parse().unwrap()\n}\n";
    let desk = Desk::with(&[
        ("mac/build.rs", WITH_C),
        ("mac/native.c", "unsigned long long answer(void) { return 41; }\n"),
        ("mac/src/lib.rs", macros),
        ("mid/src/lib.rs", "pub use mac::one;\npub fn next(x: u64) -> u64 {\n    leaf::add(x, 1)\n}\n"),
        ("generated/Cargo.toml", &package("generated", "[dependencies]\nmid = { path = '../mid' }")),
        ("generated/build.rs", "fn main() {}"),
        ("generated/src/lib.rs", "pub const TABLE: u64 = mid::one!();\n"),
    ]);
    let [one, two, same] = ["one", "two", "same"].map(|it| make(&desk, it));
    one.build("build -p tool");
    two.write("mac/native.c", "unsigned long long answer(void) { return 42; }\n");
    two.build("build -p tool");
    assert!(one.output("tool").contains(" 41 "));
    assert!(two.output("tool").contains(" 42 "));
    assert_eq!(same.build("build -p tool"), [""; 0]);
}

#[test]
fn a_macro_that_comes_through_another_crate() {
    check_a_macro_that_comes_through_another_crate(Desk::worktree);
}

/// The compiler loads it by its path without links, which is another one in each worktree.
#[test]
fn a_macro_that_is_behind_a_link() {
    check_a_macro_that_comes_through_another_crate(Desk::worktree_with_a_link);
}
