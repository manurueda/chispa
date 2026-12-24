//! Worktrees with odd names in them, links, and files that several of them share on the disk. Whatever there is, a
//! program is the one that plain Cargo makes, and we write nowhere else.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use chispa_cache::RELINK_VARIABLE;

use crate::desk::{Built, Compiled, Desk, Worktree, files, shares_everything};

const TOOL: &str = "[package]\nname = 'tool'\nversion = '0.1.0'\nedition = '2021'\n\n[dependencies]\n\
    leaf = { path = '../leaf' }\n";

/// A program that prints what is in a library, and nothing else.
fn desk(library: &str, more: &[(&str, &str)]) -> Desk {
    let small = [
        ("Cargo.toml", "[workspace]\nmembers = ['leaf', 'tool']\nresolver = '2'\n"),
        ("leaf/src/lib.rs", library),
        ("tool/Cargo.toml", TOOL),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{:?}\", leaf::words());\n}\n"),
    ];
    Desk::with(&[&small, more].concat())
}

/// A build for whoever wants a quick answer, in which we leave more next to the programs.
fn quick(worktree: &Worktree) -> Built {
    worktree.run(worktree.cargo("build").env(RELINK_VARIABLE, worktree.path.join("target/relink")))
}

#[track_caller]
fn compiled(worktree: &Worktree) -> Compiled {
    let built = quick(worktree);
    assert!(built.success, "{}", built.said);
    built.compiled
}

/// How every file below a folder is: its name, when it was written, and what is in it.
fn all(folder: &Path) -> Vec<(PathBuf, SystemTime, Vec<u8>)> {
    let mut files = files(folder.into());
    files.sort_unstable();
    let how = |it: PathBuf| (fs::metadata(&it).unwrap().modified().unwrap(), fs::read(&it).unwrap(), it);
    files.into_iter().map(how).map(|(time, content, file)| (file, time, content)).collect()
}

#[test]
fn whatever_a_file_is_called_its_content_counts() {
    // An accent can be a letter of its own, and a Mac finds a file with another case too.
    let understood =
        ["a b", "A b", "a'\"b", "a\\ b", "a: b", "# env-dep:A", "$A", "-C", "e\u{301}", "\u{ea}", "x/../y", "<a>"];
    // Cargo does not notice when the first one changes, and we use the name of the second one for something else.
    let odd = [["n\n\nm"], ["<profile>"]];
    let desk = desk("", &[("leaf/src/x/z", "")]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let write = |worktree: &Worktree, names: &[&str], content: &str| {
        for name in names {
            worktree.write(&format!("leaf/src/{name}"), content);
        }
    };
    let check = |worktree: &Worktree, names: &[&str]| {
        worktree.build("build");
        let read = |it: &&str| fs::read_to_string(worktree.path.join("leaf/src").join(it)).unwrap();
        let expected: Vec<_> = names.iter().map(read).collect();
        assert_eq!(worktree.output("tool"), format!("{expected:?}\n"), "{names:?}");
    };
    for names in [&understood[..], &odd[0], &odd[1]] {
        let all: String = names.iter().map(|it| format!("include_str!({it:?}), ")).collect();
        let library = format!("pub fn words() -> Vec<&'static str> {{\n    vec![{all}]\n}}\n");
        for (worktree, content) in [(&one, "in one"), (&two, "in two")] {
            worktree.write("leaf/src/lib.rs", &library);
            write(worktree, names, content);
            check(worktree, names);
        }
    }
    let library = |name: &str| format!("pub fn words() -> [&'static str; 1] {{\n    [include_str!({name:?})]\n}}\n");
    for name in understood {
        two.write("leaf/src/lib.rs", &library(name));
        write(&two, &[name], "before");
        check(&two, &[name]);
        write(&two, &[name], "after");
        check(&two, &[name]);
    }
}

/// What the compiler says about the code can have a text in it that looks like a directory of ours.
#[test]
fn a_text_that_looks_like_a_name_of_ours_stays_as_it_is() {
    let library = "pub fn words() -> String {\n    let unused = \"<workspace> <profile> <repository>\";\n    \
         format!(\"{}{}\", env!(\"CARGO_PKG_DESCRIPTION\"), \"<profile>\")\n}\n";
    let manifest =
        "[package]\nname = 'leaf'\nversion = '0.1.0'\nedition = '2021'\ndescription = 'in <profile> <workspace>'\n";
    let desk = desk(library, &[("leaf/Cargo.toml", manifest)]);
    let build = |name: &str| {
        let worktree = desk.worktree(name);
        let built = worktree.run(worktree.cargo("build"));
        assert_eq!(worktree.output("tool"), "\"in <profile> <workspace><profile>\"\n");
        let said: Vec<_> = built.said.lines().filter(|it| it.contains("let unused")).map(str::to_owned).collect();
        (built.compiled.has("leaf"), said)
    };
    let (_, first) = build("one");
    assert!(first[0].contains("<workspace> <profile> <repository>"), "{first:?}");
    assert_eq!(build("two"), (!shares_everything(), first));
}

#[test]
fn what_a_link_leads_to_counts() {
    let library = "#[path = \"linked.rs\"]\nmod linked;\npub fn words() -> [&'static str; 2] {\n    \
         [linked::WORD, include_str!(\"folder/word\")]\n}\n";
    let word = |it: &str| format!("pub const WORD: &str = {it:?};\n");
    let desk = desk(library, &[("shared/a.rs", &word("a")), ("shared/b.rs", &word("b")), ("../outside/word", "1")]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let link = |worktree: &Worktree, to: &str, at: &str| {
        let _ = fs::remove_file(worktree.path.join(at));
        symlink(to, worktree.path.join(at)).unwrap();
    };
    let outside = desk.path("outside");
    for worktree in [&one, &two] {
        link(worktree, "../../shared/a.rs", "leaf/src/linked.rs");
        link(worktree, outside.to_str().unwrap(), "leaf/src/folder");
        worktree.build("build");
        assert_eq!(worktree.output("tool"), "[\"a\", \"1\"]\n");
    }
    fs::write(outside.join("word"), "2").unwrap();
    for worktree in [&one, &two] {
        worktree.build("build");
        assert_eq!(worktree.output("tool"), "[\"a\", \"2\"]\n");
    }
    // Cargo goes by the date of what is there.
    two.write("shared/b.rs", &word("b"));
    link(&two, "../../shared/b.rs", "leaf/src/linked.rs");
    two.build("build");
    assert_eq!(two.output("tool"), "[\"b\", \"2\"]\n");

    // To itself, and then nobody can read it.
    link(&two, "linked.rs", "leaf/src/linked.rs");
    let built = two.run(two.cargo("build"));
    assert!(!built.success && built.said.contains("linked.rs"), "{}", built.said);
    two.write("shared/a.rs", &word("a"));
    link(&two, "../../shared/a.rs", "leaf/src/linked.rs");
    two.build("build");
    assert_eq!(two.output("tool"), "[\"a\", \"2\"]\n");
    assert_eq!(one.build("build"), [""; 0]);
}

/// Some have them on another disk, and some use one for several worktrees.
#[test]
fn the_target_directory_can_be_a_link() {
    let desk = desk("pub fn words() -> u8 {\n    1\n}\n", &[]);
    let worktrees = [("one", "far/own"), ("two", "far/shared"), ("three", "far/shared")].map(|(name, target)| {
        let worktree = desk.worktree(name);
        fs::create_dir_all(desk.path(target)).unwrap();
        symlink(desk.path(target), worktree.path.join("target")).unwrap();
        worktree
    });
    for round in 2..4 {
        for (at, worktree) in worktrees.iter().enumerate() {
            assert!(quick(worktree).success);
            worktree.write("leaf/src/lib.rs", &format!("pub fn words() -> u8 {{\n    {round}{at}\n}}\n"));
            assert!(quick(worktree).success);
            assert_eq!(worktree.output("tool"), format!("{round}{at}\n"));
        }
    }
}

/// Gives another worktree the files of this one, as those who do not want to compile everything again do. `how` says
/// whether they are copies or the same files.
fn give(from: &Worktree, to: &Worktree, how: &str) {
    let _ = fs::remove_dir_all(to.path.join("target"));
    let status = Command::new("cp").arg(how).arg(from.path.join("target")).arg(&to.path).status().unwrap();
    assert!(status.success());
}

/// A library of which others see the same whatever this is.
fn answers(number: u8) -> String {
    format!("pub fn words() -> u8 {{\n    std::hint::black_box({number})\n}}\n")
}

#[test]
fn whoever_gets_a_copy_of_a_target_directory_builds_in_that_one() {
    let desk = desk(&answers(1), &[]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    compiled(&one);
    one.write("leaf/src/lib.rs", &answers(2));
    compiled(&one);
    assert_eq!(one.output("tool"), "2\n");
    give(&one, &two, "-Rp");
    let before = all(&one.path.join("target"));
    for number in [2, 3, 4] {
        two.write("leaf/src/lib.rs", &answers(number));
        compiled(&two);
        assert_eq!(two.output("tool"), format!("{number}\n"));
    }
    assert!(all(&one.path.join("target")) == before, "somebody has written where the copy comes from");
}

/// Whoever writes in one of them changes both, until somebody puts another file in its place.
#[test]
fn two_worktrees_can_have_the_same_files_on_the_disk() {
    let desk = desk(&answers(1), &[]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let source = |it: &Worktree| it.path.join("leaf/src/lib.rs");
    let check = |worktree: &Worktree, number: u8| {
        compiled(worktree);
        assert_eq!(worktree.output("tool"), format!("{number}\n"));
    };
    fs::remove_file(source(&two)).unwrap();
    fs::hard_link(source(&one), source(&two)).unwrap();
    for number in [1, 2] {
        fs::write(source(&one), answers(number)).unwrap();
        check(&one, number);
        check(&two, number);
    }
    // What Cargo and we left there too. If the sources were the same as well, Cargo would believe that `two` has been
    // built when it was `one`.
    give(&one, &two, "-Rpl");
    for number in [3, 4] {
        for worktree in [&one, &two] {
            fs::remove_file(source(worktree)).unwrap();
            fs::write(source(worktree), answers(number)).unwrap();
            check(worktree, number);
        }
    }
    // One of them goes back to what the other has now.
    one.write("leaf/src/lib.rs", &answers(5));
    check(&one, 5);
    two.write("leaf/src/lib.rs", &answers(5));
    check(&two, 5);
}

/// Nobody but us writes the files that only we read. If one of them is a link, somebody wants us to write where it leads.
#[test]
fn nothing_is_written_through_a_link_in_the_place_of_a_file_of_ours() {
    let desk = desk(&answers(1), &[]);
    let one = desk.worktree("one");
    compiled(&one);
    one.write("leaf/src/lib.rs", &answers(2));
    compiled(&one);
    let target = one.path.join("target");
    let is_ours = |it: &PathBuf| {
        let name = it.file_name().unwrap().to_string_lossy().into_owned();
        let only_we = [".chispa", ".summaries", ".linked", ".watched", ".lender"];
        name.contains("chispa")
            || it.starts_with(target.join("relink"))
            || only_we.iter().any(|end| name.ends_with(end))
    };
    let ours: Vec<_> = files(target.clone()).into_iter().filter(is_ours).collect();
    assert!(ours.len() > 3, "{ours:?}");
    // These are only there while somebody compiles.
    let passing = ours.iter().filter(|it| it.extension().is_some_and(|it| it == "chispa"));
    let passing = passing.flat_map(|it| ["watched", "lender"].map(|end| it.with_extension(end)));
    let places: Vec<_> = ours.iter().cloned().chain(passing).collect();
    fs::create_dir(desk.path("theirs")).unwrap();
    for (at, place) in places.iter().enumerate() {
        let theirs = desk.path("theirs").join(at.to_string());
        fs::write(&theirs, "not ours").unwrap();
        let _ = fs::remove_file(place);
        symlink(theirs, place).unwrap();
    }
    for number in [3, 4] {
        one.write("leaf/src/lib.rs", &answers(number));
        compiled(&one);
        assert_eq!(one.output("tool"), format!("{number}\n"));
    }
    for (at, place) in places.iter().enumerate() {
        let theirs = fs::read_to_string(desk.path("theirs").join(at.to_string()));
        assert_eq!(theirs.ok().as_deref(), Some("not ours"), "somebody wrote through {}", place.display());
    }
}
