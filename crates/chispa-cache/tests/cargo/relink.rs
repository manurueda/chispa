//! What is not compiled again after an edit, for whoever only wants a quick answer.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_cache::{Journal, RELINK_VARIABLE, clear, undo_relinks};
use chispa_store::Digest;

use crate::desk::{Built, Compiled, Desk, Worktree, files, links_again, package, wait_for};

/// Where a worktree remembers what its crates have shown.
pub(super) fn remembered(worktree: &Worktree) -> PathBuf {
    worktree.path.join("target/relink")
}

fn quick(worktree: &Worktree) -> Built {
    quickly(worktree, "build -p tool")
}

pub(super) fn quickly(worktree: &Worktree, args: &str) -> Built {
    worktree.run(worktree.cargo(args).env(RELINK_VARIABLE, remembered(worktree)))
}

/// The same, if it has to work.
#[track_caller]
pub(super) fn compiled(worktree: &Worktree) -> Compiled {
    let built = quick(worktree);
    assert!(built.success, "{}", built.said);
    built.compiled
}

#[test]
fn an_edit_that_others_do_not_see_is_only_linked_again() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    compiled(&one);
    let first = one.output("tool");
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert_eq!(compiled(&one), ["leaf"], "the program has the same objects, and we link them");
    assert!(one.output("tool").starts_with("43 "));
    // Now everything below is in another line.
    one.edit("leaf/src/lib.rs", "a.checked_add(b + 40)", "let c = b + 1;\n    a.checked_add(c)");
    assert_eq!(compiled(&one), ["leaf"]);
    assert!(one.output("tool").starts_with("4 "));
    one.edit("leaf/src/lib.rs", "let c = b + 1;\n    a.checked_add(c)", "a.checked_add(b)");
    assert_eq!(compiled(&one), [""; 0], "all of it is known");
    assert_eq!(one.output("tool"), first);
    // The crate in the middle too.
    one.edit("mid/src/lib.rs", "leaf::add(x, ", "leaf::add(x + 1, ");
    assert_eq!(compiled(&one), ["mid"]);
    assert!(one.output("tool").starts_with("4 "));
}

/// `tool` only knows `mid`. Before 1.100 Cargo does not even say in which folder `leaf` is.
#[test]
fn an_edit_in_a_crate_that_the_program_does_not_name() {
    let manifest = package("tool", "[dependencies]\nmid = { path = '../mid' }");
    let main = "fn main() {\n    println!(\"{}\", mid::next(2));\n}\n";
    let desk = Desk::with(&[("tool/Cargo.toml", &manifest), ("tool/src/main.rs", main)]);
    let one = desk.worktree("one");
    compiled(&one);
    for (from, to, expected) in [("add(b)", "add(b + 40)", "43\n"), ("add(b + 40)", "add(b + 50)", "53\n")] {
        one.edit("leaf/src/lib.rs", from, to);
        assert_eq!(compiled(&one), ["leaf"]);
        assert_eq!(one.output("tool"), expected);
    }
}

#[test]
fn a_program_that_changes_is_compiled() {
    let main = "fn main() {\n    println!(\"{} {}{}\", mid::next(2), include_str!(\"text\"), env!(\"CARGO_PKG_VERSION\"));\n    \
        let unused = 1;\n}\n";
    let desk = Desk::with(&[("tool/src/main.rs", main), ("tool/src/text", "one")]);
    let one = desk.worktree("one");
    compiled(&one);
    let leaf = one.read("leaf/src/lib.rs");
    let edit =
        |step: u64| one.write("leaf/src/lib.rs", &leaf.replace("checked_add(b)", &format!("checked_add(b + {step})")));
    edit(1);
    let built = quick(&one);
    assert_eq!(built.compiled, ["leaf"]);
    assert!(built.said.contains("unused variable"), "what the compiler said is said again: {}", built.said);
    assert_eq!(one.output("tool"), "4 one0.1.0\n");
    for (step, file, from, to) in [
        (2, "tool/src/main.rs", "{} {}{}", "{} {}, {}"),
        (4, "tool/src/text", "one", "two"),
        (6, "tool/Cargo.toml", "0.1.0", "0.1.1"),
    ] {
        edit(step);
        one.edit(file, from, to);
        assert_eq!(compiled(&one), ["leaf", "tool"], "{file}");
        edit(step + 1);
        assert_eq!(compiled(&one), ["leaf"], "after {file}");
    }
    assert_eq!(one.output("tool"), "10 two, 0.1.1\n");
}

/// A crate that is not in the workspace, which for us is like one that Cargo has downloaded, and a program that uses
/// it.
pub(super) fn with_a_download() -> Desk {
    let desk = Desk::with(&[
        (
            "tool/Cargo.toml",
            &package("tool", "[dependencies]\nleaf = { path = '../leaf' }\nfar = { path = '../../far' }"),
        ),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{} {}\", leaf::add(1, 2), far::away(&[3]));\n}\n"),
    ]);
    // Next to all the worktrees, so it is the same for them.
    desk.write("../far/Cargo.toml", &package("far", ""));
    desk.write("../far/src/lib.rs", "pub fn away(xs: &[u64]) -> String {\n    format!(\"{xs:?}\")\n}\n");
    desk
}

/// The parts that programs can share, and whether they are ready.
pub(super) fn parts(desk: &Desk) -> Vec<bool> {
    let names = |folder: PathBuf| std::fs::read_dir(folder).into_iter().flatten().flatten().map(|it| it.path());
    let is_ready = |part: PathBuf| names(part).any(|it| it.to_string_lossy().contains("/places-"));
    names(desk.path("cache/parts")).filter(|it| it.is_dir()).map(is_ready).collect()
}

#[test]
fn what_nobody_edits_is_linked_once_for_all_the_programs() {
    if !links_again() {
        return;
    }
    let desk = with_a_download();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    compiled(&one);
    compiled(&two);
    assert!(parts(&desk).is_empty(), "the first program goes to the store, so it has to be as rustc wants it");
    let edit = |worktree: &Worktree| {
        worktree.edit("leaf/src/lib.rs", "a.checked_add(", "a.checked_add(1 + ");
        let compiled = compiled(worktree);
        worktree.output("tool");
        (compiled, std::fs::metadata(worktree.path.join("target/debug/tool")).unwrap().len())
    };
    let (compiled, whole) = edit(&one);
    assert_eq!(compiled, ["leaf"]);
    wait_for(|| parts(&desk) == [true]);
    let (compiled, small) = edit(&one);
    assert_eq!(compiled, ["leaf"]);
    assert!(small < whole / 2, "{small} of {whole}: the rest is not in the program any more");
    // The library is in the store after each of these edits, because the other one made them before.
    let (compiled, first) = edit(&two);
    assert_eq!(compiled, [""; 0]);
    assert!(first < whole / 2, "somebody has made what it shares");
    assert_eq!(edit(&two).0, [""; 0]);
    assert_eq!(parts(&desk), [true]);
}

#[test]
fn a_program_that_came_from_the_store_is_only_linked_too() {
    let desk = Desk::new();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    compiled(&one);
    assert_eq!(compiled(&two), [""; 0]);
    for (from, to, said) in [("b)", "b + 40)", "43 "), ("b + 40)", "b + 41)", "44 ")] {
        two.edit("leaf/src/lib.rs", &format!("a.checked_add({from}"), &format!("a.checked_add({to}"));
        assert_eq!(compiled(&two), ["leaf"], "the compiler has never made the program here");
        assert!(two.output("tool").starts_with(said));
    }
}

/// The same as [`with_a_download`] with another profile, and the program says who has called it. If it has no debug
/// information that has no lines, not even those of the standard library. Nothing where only the compiler links.
fn with_a_profile(profile: &str) -> Option<Desk> {
    if !links_again() {
        return None;
    }
    let desk = with_a_download();
    let manifest = fs::read_to_string(desk.path("repository/Cargo.toml")).unwrap();
    desk.write("Cargo.toml", &format!("{manifest}\n[profile.dev]\n{profile}\n"));
    let main = "fn main() {\n    println!(\"{} {}\", leaf::add(1, 2), far::away(&[3]));\n    \
        println!(\"{}\", std::backtrace::Backtrace::force_capture());\n}\n";
    desk.write("tool/src/main.rs", main);
    desk.commit();
    Some(desk)
}

/// Adds one more to what the program says, and builds it.
#[track_caller]
fn compiled_with_one_more(worktree: &Worktree) -> Compiled {
    worktree.edit("leaf/src/lib.rs", "a.checked_add(", "a.checked_add(1 + ");
    compiled(worktree)
}

/// How many bytes the program has, and whether it says the lines of the standard library, as the one of plain Cargo.
#[track_caller]
fn size_and_lines(worktree: &Worktree) -> (u64, bool) {
    let has_lines = worktree.output("tool").contains("/library/std/src/");
    (fs::metadata(worktree.path.join("target/debug/tool")).unwrap().len(), has_lines)
}

/// Cargo asks for `strip` if there is no debug information, because the standard library always has some.
#[test]
fn a_program_without_debug_information_is_only_linked_too() {
    let Some(desk) = with_a_profile("debug = 0") else { return };
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    compiled(&one);
    assert!(!size_and_lines(&one).1, "this is what rustc makes");
    assert_eq!(compiled(&two), [""; 0]);
    for worktree in [&one, &two] {
        for _ in 0..2 {
            let compiled = compiled_with_one_more(worktree);
            assert!(!compiled.has("tool"), "{compiled:?}");
            assert!(!size_and_lines(worktree).1);
        }
    }
    // Here rustc has never linked anything.
    let three = desk.worktree("three");
    assert_eq!(compiled_with_one_more(&three), [""; 0]);
    assert!(!size_and_lines(&three).1);
}

#[test]
fn what_programs_without_debug_information_share_has_none() {
    let Some(desk) = with_a_profile("debug = 0") else { return };
    let one = desk.worktree("one");
    compiled(&one);
    assert_eq!(compiled_with_one_more(&one), ["leaf"]);
    let (whole, _) = size_and_lines(&one);
    wait_for(|| parts(&desk) == [true]);
    assert_eq!(compiled_with_one_more(&one), ["leaf"]);
    let (small, has_lines) = size_and_lines(&one);
    assert!(small < whole / 2 && !has_lines, "{small} of {whole}");
    // If the program changes rustc links it, and it uses the same.
    one.edit("tool/src/main.rs", "fn main() {", "fn main() {\n    println!(\"Hello.\");");
    assert_eq!(compiled(&one), ["tool"]);
    let (small, has_lines) = size_and_lines(&one);
    assert!(small < whole / 2 && !has_lines, "{small} of {whole}");
    assert_eq!(compiled_with_one_more(&one), ["leaf"]);
    assert!(!size_and_lines(&one).1);
    assert_eq!(parts(&desk), [true], "there is only one for all of them");
}

/// rustc has another program for that, and if it does not work it only warns. Here it stays because somebody wants it
/// to.
#[test]
fn debug_information_that_rustc_leaves_in_a_program_stays_there() {
    let Some(desk) = with_a_profile("debug = 0") else { return };
    desk.write(".cargo/config.toml", "[build]\nrustflags = ['-Cstrip=none']\n");
    desk.commit();
    let one = desk.worktree("one");
    compiled(&one);
    for _ in 0..2 {
        assert!(size_and_lines(&one).1);
        assert_eq!(compiled_with_one_more(&one), ["leaf", "tool"]);
    }
    assert!(size_and_lines(&one).1 && parts(&desk).is_empty());
}

/// We only leave debug information out if we have seen that rustc does, and the second name of the program tells.
#[test]
fn a_program_that_nobody_has_seen_is_linked_by_the_compiler_until_somebody_sees_it() {
    let Some(desk) = with_a_profile("debug = 0") else { return };
    let one = desk.worktree("one");
    compiled(&one);
    let seen = files(one.path.join("target")).into_iter().filter(|it| it.to_string_lossy().contains(".kept/tool"));
    assert_eq!(seen.map(fs::remove_file).filter(Result::is_ok).count(), 1);
    one.edit("tool/src/main.rs", "fn main() {", "fn main() {\n    println!(\"Hello.\");");
    assert_eq!(compiled(&one), ["tool"]);
    assert_eq!(compiled_with_one_more(&one), ["leaf", "tool"]);
    for _ in 0..2 {
        assert!(!size_and_lines(&one).1);
        assert_eq!(compiled_with_one_more(&one), ["leaf"]);
    }
}

/// No word of the linker does the same as rustc, which leaves only the names that other programs could look for.
#[test]
fn a_program_without_names_is_linked_by_the_compiler_and_the_journal_says_why() {
    let Some(desk) = with_a_profile("strip = 'symbols'") else { return };
    let one = desk.worktree("one");
    let why = || Journal::new(&desk.path("cache")).entries().pop().unwrap().why.unwrap();
    compiled(&one);
    assert_eq!(why(), "nobody had compiled this yet");
    assert_eq!(compiled_with_one_more(&one), ["leaf", "tool"]);
    assert_eq!(why(), "the library leaf changed, and only the compiler can link with -Cstrip=symbols");
    assert!(!size_and_lines(&one).1);
}

/// It does if we cannot put ourselves in between, as with a full disk.
#[test]
fn a_program_that_the_compiler_links_by_itself_does_not_go_back_to_what_it_was() {
    if !links_again() {
        return;
    }
    let desk = with_a_download();
    let one = desk.worktree("one");
    compiled(&one);
    let linkers = desk.path("cache/linkers");
    fs::remove_dir_all(&linkers).unwrap();
    fs::write(&linkers, "nobody can put us in between").unwrap();
    one.edit("tool/src/main.rs", "fn main() {", "fn main() {\n    println!(\"Hello.\");");
    assert_eq!(compiled(&one), ["tool"]);
    assert!(one.output("tool").contains("Hello."));
    let compiled = compiled_with_one_more(&one);
    assert!(one.output("tool").contains("Hello."));
    assert_eq!(compiled, ["leaf", "tool"]);
}

/// The compiler gives the linker the paths without links of some of the libraries.
#[test]
fn a_program_behind_a_link_gets_the_libraries_of_its_own_worktree() {
    let desk = Desk::with(&[
        ("mid/src/lib.rs", "pub fn next(x: u64) -> u64 {\n    leaf::add(x, 1)\n}\n"),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{}\", mid::next(2));\n}\n"),
    ]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree_with_a_link(it));
    compiled(&one);
    two.edit("mid/src/lib.rs", "leaf::add(x, ", "leaf::add(x + 1, ");
    assert_eq!(compiled(&two), ["mid"]);
    assert_eq!(two.output("tool"), "4\n");
    // They do not need each other.
    fs::remove_dir_all(one.path.join("target").canonicalize().unwrap()).unwrap();
    two.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert_eq!(compiled(&two), ["leaf"]);
    assert_eq!(two.output("tool"), "44\n");
}

#[test]
fn a_program_whose_objects_are_gone_is_compiled() {
    if !links_again() {
        return;
    }
    let desk = Desk::new();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    compiled(&one);
    assert_eq!(compiled(&two), [""; 0]);
    let objects = files(two.path.join("target")).into_iter().find(|it| it.to_string_lossy().ends_with(".objects.a"));
    let name = Digest::of_file(&objects.unwrap()).unwrap().to_string();
    let gone = files(desk.path("cache")).into_iter().filter(|it| it.to_string_lossy().replace('/', "").contains(&name));
    assert_eq!(gone.map(|it| std::fs::remove_file(it).unwrap()).count(), 1);
    two.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert_eq!(compiled(&two), ["leaf", "tool"]);
    two.edit("leaf/src/lib.rs", "b + 40", "b + 41");
    assert_eq!(compiled(&two), ["leaf"], "now they are here");
    assert!(two.output("tool").starts_with("44 "));
}

#[test]
fn whoever_chooses_a_linker_keeps_it() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    let quick = |worktree: &Worktree| {
        let mut cargo = worktree.cargo("build -p tool");
        let built = worktree.run(cargo.env(RELINK_VARIABLE, remembered(worktree)).env("RUSTFLAGS", "-Clinker=cc"));
        assert!(built.success, "{}", built.said);
        built.compiled
    };
    quick(&one);
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert_eq!(quick(&one), ["leaf", "tool"]);
    assert!(one.output("tool").starts_with("43 "));
}

#[test]
fn a_program_goes_on_working_without_the_cache() {
    if !links_again() {
        return;
    }
    let desk = with_a_download();
    let one = desk.worktree("one");
    compiled(&one);
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    compiled(&one);
    wait_for(|| parts(&desk) == [true]);
    one.edit("leaf/src/lib.rs", "a.checked_add(b + 40)", "a.checked_add(b + 41)");
    compiled(&one);
    let first = one.output("tool");
    std::fs::remove_dir_all(desk.path("cache")).unwrap();
    assert_eq!(one.output("tool"), first);
}

#[test]
fn an_edit_that_others_see_is_compiled_above() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    compiled(&one);
    one.edit("leaf/src/lib.rs", "pub fn add(a: u64, b: u64)", "#[inline]\npub fn add(a: u64, b: u64)");
    assert_eq!(compiled(&one), ["leaf", "mid", "tool"]);
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert_eq!(compiled(&one), ["leaf", "mid", "tool"]);
    assert!(one.output("tool").starts_with("43 "));
    one.edit("leaf/src/parser.rs", "iter().copied().max()", "iter().copied().min()");
    assert_eq!(compiled(&one), ["leaf"], "and this one goes on being for nobody else");
    one.output("tool");
}

/// Somebody makes a worktree, changes something, and only then builds.
#[test]
fn what_a_new_worktree_changes_is_not_compiled_above_either() {
    let desk = Desk::new();
    let [one, two, three] = ["one", "two", "three"].map(|it| desk.worktree(it));
    compiled(&one);
    let edit = |worktree: &Worktree, to: &str| worktree.edit("leaf/src/lib.rs", "a.checked_add(b)", to);
    edit(&two, "a.checked_add(b + 40)");
    assert_eq!(compiled(&two), ["leaf"]);
    assert!(two.output("tool").starts_with("43 "));
    // And from there on it goes on as in the first one.
    two.edit("leaf/src/lib.rs", "b + 40", "b + 41");
    assert_eq!(compiled(&two), ["leaf"]);
    // What others see is the same after the edit of another, too.
    edit(&three, "a.checked_add(b + 41)");
    assert_eq!(compiled(&three), [""; 0]);
    assert!(three.output("tool").starts_with("44 "));
}

#[test]
fn what_has_a_directory_inside_is_only_shown_there() {
    let desk = Desk::with(&[
        ("here/src/lib.rs", "pub const DIR: &str = env!(\"CARGO_MANIFEST_DIR\");\n\npub fn two() -> u8 {\n    2\n}\n"),
        ("app/src/main.rs", "fn main() {\n    println!(\"{} {}\", here::DIR, here::two());\n}\n"),
    ]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let quick = |worktree: &Worktree| {
        let built = worktree.run(worktree.cargo("build -p app").env(RELINK_VARIABLE, remembered(worktree)));
        assert!(built.success, "{}", built.said);
        worktree.output("app")
    };
    assert_eq!(quick(&one), format!("{} 2\n", one.path.join("here").display()));
    for worktree in [&two, &one] {
        worktree.edit("here/src/lib.rs", "    2\n", "    1 + 1\n");
        assert_eq!(quick(worktree), format!("{} 2\n", worktree.path.join("here").display()));
    }
}

/// Many projects have a small library that knows where it is, and a lot above it that does not care.
#[test]
fn a_directory_that_others_do_not_see_does_not_have_them_compiled() {
    let depends =
        "[dependencies]\nleaf = { path = '../leaf' }\nmac = { path = '../mac' }\nhere = { path = '../here' }\n";
    let desk = Desk::with(&[
        ("here/src/lib.rs", "pub fn dir() -> String {\n    env!(\"CARGO_MANIFEST_DIR\").to_owned()\n}\n"),
        ("app/src/main.rs", "fn main() {\n    println!(\"{}\", here::dir());\n}\n"),
        ("mid/Cargo.toml", &package("mid", depends)),
        (
            "mid/src/lib.rs",
            "pub fn next(x: u64) -> String {\n    format!(\"{} {}\", leaf::add(x, mac::one!()), here::dir())\n}\n",
        ),
    ]);
    let [one, two] = ["one", "another"].map(|it| desk.worktree(it));
    let printed =
        |worktree: &Worktree| worktree.output("tool").starts_with(&format!("3 {}/here ", worktree.path.display()));
    compiled(&one);
    assert!(printed(&one));
    assert_eq!(compiled(&two), ["here"]);
    assert!(printed(&two), "{}", two.output("tool"));
}

/// None of these names the directory in the program, and all of them depend on it. Each is in a library of its own,
/// because one that shows the directory would speak for the others.
#[test]
fn what_is_made_of_a_directory_is_never_from_another_worktree() {
    let libraries = [
        ("a_const", "pub const VALUE: usize = LENGTH;\n", "a_const::VALUE"),
        ("a_static", "pub static VALUE: usize = LENGTH;\n", "a_static::VALUE"),
        ("an_array", "pub fn value() -> [u8; LENGTH] {\n    [0; LENGTH]\n}\n", "an_array::value().len()"),
        ("a_field", "pub struct Value([u8; LENGTH]);\n", "std::mem::size_of::<a_field::Value>()"),
        ("an_enum", "pub enum Value {\n    One = LENGTH as isize,\n}\n", "an_enum::Value::One as usize"),
        (
            "a_parameter",
            "pub struct Sized<const N: usize>;\nimpl<const N: usize> Sized<N> {\n    pub const SIZE: usize = N;\n}\n\
             pub type Value = Sized<{ LENGTH }>;\n",
            "a_parameter::Value::SIZE",
        ),
        (
            "a_trait",
            "pub trait Long {\n    const LONG: usize;\n}\nimpl Long for u8 {\n    const LONG: usize = LENGTH;\n}\n",
            "<u8 as a_trait::Long>::LONG",
        ),
        ("inlined", "#[inline]\npub fn value() -> usize {\n    LENGTH\n}\n", "inlined::value()"),
        (
            "generic",
            "pub fn value<T>() -> usize {\n    LENGTH + std::mem::size_of::<T>()\n}\n",
            "generic::value::<()>()",
        ),
    ];
    let named = |line: &str| libraries.map(|(name, ..)| line.replace("NAME", name)).concat();
    let uses = format!("[dependencies]\n{}", named("NAME = { path = '../by/NAME' }\n"));
    let mut files = vec![
        ("Cargo.toml".to_owned(), "[workspace]\nmembers = ['app', 'by/*']\nresolver = '2'\n".to_owned()),
        ("app/Cargo.toml".into(), package("app", &uses)),
        (
            "app/src/main.rs".into(),
            format!(
                "fn main() {{\n    println!(\"{{:?}}\", [{}]);\n}}\n",
                libraries.map(|(.., value)| value).join(", ")
            ),
        ),
    ];
    for (name, source, _) in libraries {
        files.push((format!("by/{name}/Cargo.toml"), package(name, "")));
        let source = source.replace("LENGTH", "env!(\"CARGO_MANIFEST_DIR\").len()");
        files.push((format!("by/{name}/src/lib.rs"), source));
    }
    let desk = Desk::with(&files.iter().map(|(file, text)| (file.as_str(), text.as_str())).collect::<Vec<_>>());
    for name in ["one", "another", "one-more"] {
        let worktree = desk.worktree(name);
        let long = libraries.map(|(name, ..)| worktree.path.join("by").join(name).as_os_str().len());
        for (how, place) in [("build -p app", "debug"), ("build -p app --release", "release")] {
            let built = worktree.run(worktree.cargo(how).env(RELINK_VARIABLE, remembered(&worktree)));
            assert!(built.success, "{}", built.said);
            let printed = Command::new(worktree.path.join("target").join(place).join("app")).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&printed.stdout), format!("{long:?}\n"), "{how} in {name}");
        }
    }
}

#[test]
fn whoever_does_not_ask_for_it_gets_what_rustc_makes() {
    let desk = Desk::new();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    compiled(&one);
    for worktree in [&one, &two] {
        worktree.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    }
    compiled(&one);
    assert_eq!(two.build("build -p tool"), ["mid", "tool"], "what rustc made of the edit is there for everybody");
    two.output("tool");
    // This is what we call the metadata that a library does not show.
    assert_eq!(["one", "two"].map(|it| desk.is_written_in(&format!("{it}/target/debug"), "old.rmeta")), [true, false]);
}

/// Its second function has a copy of the first one for `u64`, which others use too, because rustc does not make it
/// twice.
const COPIES: &str = "pub fn pick<T: From<u8>>() -> T {\n    T::from(1)\n}\n\n\
    pub fn total() -> u64 {\n    pick::<u64>() + 4\n}\n\n\
    pub fn this_file() -> &'static str {\n    file!()\n}\n";

#[test]
fn a_copy_of_a_generic_function_that_is_not_there_any_more() {
    let mid = "pub fn next(x: u64) -> u64 {\n    x + leaf::pick::<u64>() * mac::one!() + leaf::total()\n}\n";
    let desk =
        Desk::with(&[("leaf/src/lib.rs", COPIES), ("mid/src/lib.rs", mid), ("app/src/main.rs", "fn main() {}\n")]);
    let one = desk.worktree("one");
    compiled(&one);
    assert!(!undo_relinks(&remembered(&one)).unwrap(), "there is nothing to put right");
    compiled(&one);
    one.edit("leaf/src/lib.rs", "pick::<u64>() + 4", "7");
    let built = quick(&one);
    assert!(!built.success && built.said.contains("linking"), "{:?} {}", built.compiled, built.said);

    assert!(undo_relinks(&remembered(&one)).unwrap());
    assert_eq!(compiled(&one), ["mid", "tool"]);
    assert!(one.output("tool").starts_with("10 "));
    // Whoever comes after does not go through that.
    let two = desk.worktree("two");
    two.edit("leaf/src/lib.rs", "pick::<u64>() + 4", "7");
    assert_eq!(compiled(&two), ["tool"], "a program is only kept the first time");
    assert!(two.output("tool").starts_with("10 "));
    for worktree in [&one, &two] {
        worktree.edit("leaf/src/lib.rs", "    7\n", "    8\n");
    }
    assert_eq!(compiled(&one), ["leaf"], "and from here on it is as ever");
    assert!(one.output("tool").starts_with("11 "));
    assert_eq!(compiled(&two), [""; 0]);
    assert!(two.output("tool").starts_with("11 "));
}

/// `tool` prints in which line `leaf` has a function, which the metadata of `leaf` say.
fn with_a_line() -> Desk {
    let leaf = "pub fn add(a: u64, b: u64) -> u64 {\n    a + b\n}\n\n\
        pub fn line<T>(_: T) -> u32 {\n    std::panic::Location::caller().line()\n}\n";
    let main = "fn main() {\n    println!(\"{} {}\", mid::next(2), leaf::line(generated::TABLE));\n}\n";
    Desk::with(&[("leaf/src/lib.rs", leaf), ("tool/src/main.rs", main), ("app/src/main.rs", "fn main() {}\n")])
}

/// Then it is in another line, and `leaf` shows the same.
const A_LINE_MORE: (&str, &str) = ("    a + b\n", "    let c = b;\n    a + c\n");

/// rustc says that its metadata are ready, and then it takes them back from there, for its library and for what it
/// remembers. If it found what others have seen, it would go on giving them to everybody, as if they were its own.
#[test]
fn what_others_have_seen_never_gets_into_what_rustc_makes() {
    let (desk, (before, after)) = (with_a_line(), A_LINE_MORE);
    let [one, two, three] = ["one", "two", "three"].map(|it| desk.worktree(it));
    [&two, &three].iter().for_each(|it| it.edit("leaf/src/lib.rs", before, after));
    compiled(&one);
    one.edit("leaf/src/lib.rs", before, after);
    let mut cargo = one.cargo("build -p tool");
    let built = one.run(cargo.env(RELINK_VARIABLE, remembered(&one)).env("HALFWAY", "sleep 0.5"));
    assert!(built.success, "{}", built.said);
    assert_eq!(built.compiled, ["leaf"]);
    two.build("build -p tool");
    assert_eq!(two.output("tool"), "3 7\n");

    // The same again, when only rustc remembers it.
    one.edit("leaf/src/lib.rs", after, before);
    compiled(&one);
    fs::remove_dir_all(desk.path("cache/edits/records")).unwrap();
    fs::create_dir(desk.path("cache/edits/records")).unwrap();
    one.edit("leaf/src/lib.rs", before, after);
    assert_eq!(compiled(&one), ["leaf"]);
    three.build("build -p tool");
    assert_eq!(three.output("tool"), "3 7\n");
}

/// After that, the library is not what rustc made. If what it made is not in the store by then, others would take the
/// one that there is for it.
#[test]
fn a_library_that_cannot_be_stored_borrows_nothing() {
    let (desk, (before, after)) = (with_a_line(), A_LINE_MORE);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    compiled(&one);
    [&one, &two].iter().for_each(|it| it.edit("leaf/src/lib.rs", before, after));
    let store = desk.path("cache/edits/blobs");
    let (count, store) = (files(store.clone()).len(), store.display());
    let once = |what: &str, then: &str| {
        format!("test $0 != leaf || {{ for i in $(seq 3000); do {what} && break; sleep 0.01; done; {then}; }}")
    };
    // First its metadata are there, and then there is no room for its library.
    let is_stored = format!("test $(find '{store}' -type f ! -name '.*' | wc -l) -gt {count}");
    // We are done with it when others hear of its metadata.
    let is_over = "grep -q mid \"$CHISPA_COMPILED\"";
    let mut cargo = one.cargo("build -p tool");
    cargo.env("HALFWAY", once(&is_stored, &format!("chmod -R a-w '{store}'")));
    cargo.env("MEANWHILE", once(is_over, &format!("chmod -R u+w '{store}'")));
    let built = one.run(cargo.env(RELINK_VARIABLE, remembered(&one)));
    assert!(built.success, "{}", built.said);
    assert_eq!(built.compiled, ["leaf", "mid", "tool"]);
    two.build("build -p tool");
    assert_eq!(two.output("tool"), "3 7\n");
}

#[test]
fn what_others_have_seen_may_not_be_in_the_store_any_more() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    compiled(&one);
    clear(&desk.path("cache")).unwrap();
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert_eq!(compiled(&one), ["leaf", "mid", "tool"]);
    assert!(one.output("tool").starts_with("43 "));
}

#[test]
fn an_edit_that_does_not_compile_changes_nothing() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    compiled(&one);
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(\"b\")");
    assert!(!quick(&one).success);
    one.edit("leaf/src/lib.rs", "a.checked_add(\"b\")", "a.checked_add(b + 1)");
    assert_eq!(compiled(&one), ["leaf"]);
    assert!(one.output("tool").starts_with("4 "));
}

/// A unit test at the end of `leaf`.
const TEST: &str = "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        \
    assert_eq!(super::add(1, 2), 3);\n    }\n}\n";

/// The place and the time of every library and program. Whoever links them or runs them looks at that.
fn stamps(worktree: &Worktree) -> BTreeMap<PathBuf, [i64; 3]> {
    let is_one = |it: &PathBuf| {
        // The second one is where an older Cargo has them all.
        let is_made = |it: &Path| ["out", "deps", "target/debug"].iter().any(|folder| it.ends_with(folder));
        let is_made = it.parent().is_some_and(is_made);
        let is_hidden = it.file_name().is_some_and(|it| it.to_string_lossy().starts_with('.'));
        let is_library = it.extension().is_none_or(|it| ["dylib", "rlib", "rmeta"].iter().any(|ending| it == *ending));
        is_made && !is_hidden && is_library
    };
    let made = files(worktree.path.join("target/debug")).into_iter().filter(is_one);
    let stamp = |it: &PathBuf| {
        let metadata = std::fs::metadata(it).unwrap();
        // On a Mac, Cargo makes these again in every build, as copies with the same date.
        let inode = if it.parent().unwrap().ends_with("debug") { 0 } else { metadata.ino() as i64 };
        [inode, metadata.mtime(), metadata.mtime_nsec()]
    };
    made.map(|it| (it.clone(), stamp(&it))).collect()
}

/// The names of those that are not as they were.
fn changed(before: &BTreeMap<PathBuf, [i64; 3]>, worktree: &Worktree) -> Vec<String> {
    let after = stamps(worktree);
    let is_other = |it: &&PathBuf| before.get(*it) != after.get(*it);
    let names: BTreeSet<_> = before.keys().chain(after.keys()).filter(is_other).collect();
    names.into_iter().map(|it| it.file_name().unwrap().to_string_lossy().into_owned()).collect()
}

/// Whether Cargo asks for something, if nobody has changed anything.
fn is_asked_again(worktree: &Worktree) -> bool {
    quick(worktree).said.contains("Compiling")
}

/// Builds after an edit that changes nothing of what there is.
#[track_caller]
fn check_that_nothing_happens(worktree: &Worktree, edit: &str) {
    let before = stamps(worktree);
    assert_eq!(compiled(worktree), [""; 0], "{edit}");
    if links_again() {
        assert_eq!(changed(&before, worktree), [""; 0], "{edit}");
        assert!(!is_asked_again(worktree), "{edit}");
    }
}

#[test]
fn an_edit_that_changes_no_code_compiles_and_links_nothing() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    compiled(&one);
    // The first time the program is what rustc made. After an edit, it is what we have linked.
    for (step, output) in [("b + 0", "3 "), ("b + 40", "43 ")] {
        one.edit("leaf/src/lib.rs", "a.checked_add(b", &format!("a.checked_add({step}"));
        assert_eq!(compiled(&one), ["leaf"], "after the rest it is as cheap as ever");
        let leaf = one.read("leaf/src/lib.rs");
        let edits = [
            ("a test", format!("{leaf}{TEST}")),
            ("another test", format!("{leaf}{TEST}{}", TEST.replace("tests", "more"))),
            ("a comment", leaf.replace("mod parser;", "mod parser; // It parses.")),
            ("nothing", leaf.clone()),
        ];
        for (edit, text) in &edits {
            one.write("leaf/src/lib.rs", text);
            check_that_nothing_happens(&one, edit);
        }
        one.edit("leaf/src/parser.rs", "Option<u64> {", "Option<u64> { // If there is any.");
        check_that_nothing_happens(&one, "a comment in another file");
        one.edit("leaf/src/parser.rs", " // If there is any.", "");
        assert!(one.output("tool").starts_with(output));
    }
    // rustc has just linked this one, and it is not in the store.
    one.edit("tool/src/main.rs", "fn main() {", "fn main() {\n    println!(\"Hello.\");");
    assert_eq!(compiled(&one), ["tool"]);
    one.edit("leaf/src/parser.rs", "Option<u64> {", "Option<u64> { // If there is any.");
    check_that_nothing_happens(&one, "a comment below a program that has changed");
    one.edit("leaf/src/lib.rs", "pub fn add", "// It adds.\npub fn add");
    assert_eq!(compiled(&one), ["leaf"], "everything below is in another line");
}

/// Whoever runs the examples of a library does it again when the library is another one.
#[test]
fn an_example_in_the_documentation_is_a_test_of_the_library() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    one.edit("leaf/src/lib.rs", "pub fn add", "/// Adds.\n///\n/// ```\n/// leaf::add(1, 2);\n/// ```\npub fn add");
    one.edit("leaf/src/lib.rs", "pub fn this_file", "/// Its name.\npub fn this_file");
    compiled(&one);
    one.edit("leaf/src/lib.rs", "/// Its name.", "/// Where it is.");
    check_that_nothing_happens(&one, "what the documentation says");
    one.edit("leaf/src/lib.rs", "leaf::add(1, 2)", "leaf::add(1, 3)");
    assert_eq!(compiled(&one), ["leaf"]);
}

#[test]
fn what_an_edit_does_not_change_is_known_in_every_worktree() {
    let desk = Desk::new();
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    compiled(&one);
    let leaf = two.read("leaf/src/lib.rs");
    two.write("leaf/src/lib.rs", &format!("{leaf}{TEST}"));
    assert_eq!(compiled(&two), [""; 0], "nobody has built anything here");
    for worktree in [&one, &two] {
        worktree.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    }
    assert_eq!(compiled(&one), ["leaf"]);
    assert_eq!(compiled(&two), [""; 0], "only this one has a test");
    assert!(two.output("tool").starts_with("43 "));
}

#[test]
fn what_somebody_confirms_does_not_change_what_there_is() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    compiled(&one);
    let leaf = one.read("leaf/src/lib.rs");
    let tested = format!("{leaf}{TEST}");
    one.write("leaf/src/lib.rs", &tested);
    check_that_nothing_happens(&one, "a test");
    // The digest of the new source is inside of this one, so for those above it would be another library.
    assert!(one.build("build -p tool --target-dir target/sure").has("leaf"));
    for (edit, text) in [("no test", &leaf), ("a test that rustc has compiled", &tested)] {
        one.write("leaf/src/lib.rs", text);
        check_that_nothing_happens(&one, edit);
    }
}

/// What each crate has read of its sources for quick answers, and when it wrote that down.
fn summaries(worktree: &Worktree) -> BTreeMap<PathBuf, [i64; 2]> {
    let all =
        files(worktree.path.join("target")).into_iter().filter(|it| it.extension().is_some_and(|it| it == "summaries"));
    all.map(|it| fs::metadata(&it).map(|about| (it, [about.mtime(), about.mtime_nsec()])).unwrap()).collect()
}

/// To read the sources takes longer than all the rest that we do after a compile.
#[test]
fn who_wants_no_quick_answer_does_not_wait_for_what_only_that_needs() {
    let desk = Desk::new();
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    one.build("check -p tool");
    let is_checked = |it: &&PathBuf| it.file_name().is_some_and(|it| it.to_string_lossy().contains("leaf"));
    let checked: Vec<_> = summaries(&one).into_keys().collect();
    assert_eq!(checked.iter().find(is_checked), None, "nobody runs what is only checked, only macros and scripts");
    two.build("build -p tool");
    let first = summaries(&two);
    assert!(!first.is_empty(), "new worktrees start with this");
    two.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert!(two.build("build -p tool").has("leaf"));
    assert_eq!(summaries(&two), first);
}

#[test]
fn what_an_edit_with_plain_cargo_shows_is_known_for_quick_answers() {
    // Without macros, so that all of it is shared on Linux too.
    let desk = Desk::with(&[
        ("mid/Cargo.toml", &package("mid", "[dependencies]\nleaf = { path = '../leaf' }")),
        ("mid/src/lib.rs", "pub fn next(x: u64) -> u64 {\n    leaf::add(x, 1)\n}\n"),
    ]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    one.build("build -p tool");
    for worktree in [&one, &two] {
        worktree.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    }
    assert!(one.build("build -p tool").has("leaf"));
    assert!(!compiled(&two).has("leaf"), "it is in the store");
    two.edit("leaf/src/lib.rs", "a.checked_add(b + 40)", "a.checked_add(b + 50)");
    let compiled = compiled(&two);
    assert!(compiled.has("leaf") && !compiled.has("mid"), "that one goes on with what it has seen: {compiled:?}");
    assert!(two.output("tool").starts_with("53 "));
}

#[test]
fn a_crate_that_knows_where_it_is_has_a_result_in_each_worktree() {
    let desk = Desk::new();
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let here = one.read("here/src/lib.rs");
    let tested = format!("{here}{TEST}");
    for (worktree, first, second) in [(&one, &here, &tested), (&two, &tested, &here)] {
        worktree.write("here/src/lib.rs", first);
        assert!(quickly(worktree, "build -p app").compiled.has("here"));
        worktree.write("here/src/lib.rs", second);
        assert_eq!(quickly(worktree, "build -p app").compiled, [""; 0]);
    }
}

/// Whoever moves a worktree takes along all that was built in it. The source has another date, so Cargo asks for the
/// program again.
#[test]
fn a_program_that_knows_where_it_is_is_another_one_when_somebody_moves_its_worktree() {
    let desk = Desk::new();
    let mut worktree = desk.worktree("before");
    let main = "fn main() {\n    println!(\"{}\", env!(\"CARGO_MANIFEST_DIR\"));\n}\n";
    worktree.write("tool/src/main.rs", main);
    assert!(compiled(&worktree).has("tool"));
    let after = desk.path("after");
    fs::rename(&worktree.path, &after).unwrap();
    worktree.path = after;
    worktree.write("tool/src/main.rs", main);
    assert!(compiled(&worktree).has("tool"));
    assert_eq!(worktree.output("tool"), format!("{}\n", worktree.path.join("tool").display()));
}

/// Two worktrees can make the same program in another way: only one of them is named inside.
#[test]
fn a_program_that_is_right_stays_whatever_others_have_made() {
    let desk = Desk::new();
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let main = format!("fn main() {{\n    println!(\"{{}} {{}}\", mid::next(2), {:?});\n}}\n", one.path);
    for worktree in [&one, &two] {
        worktree.write("tool/src/main.rs", &main);
        assert!(compiled(worktree).has("tool"));
    }
    one.edit("leaf/src/parser.rs", "Option<u64> {", "Option<u64> { // If there is any.");
    check_that_nothing_happens(&one, "a comment");
}

/// Many libraries have a way for a compiler that takes what is not finished, and a stable one does not.
#[test]
fn a_feature_for_another_compiler_does_not_matter() {
    let desk = Desk::new();
    let edit = |worktree: &Worktree, bootstrap: Option<&str>| {
        let build = || {
            let mut cargo = worktree.cargo("build -p tool");
            cargo.env(RELINK_VARIABLE, remembered(worktree)).envs(bootstrap.map(|it| ("RUSTC_BOOTSTRAP", it)));
            worktree.run(cargo).compiled
        };
        worktree.edit("leaf/src/lib.rs", "mod parser;", "#![cfg_attr(fast, feature(core_intrinsics))]\nmod parser;");
        build();
        worktree.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
        build()
    };
    assert_eq!(edit(&desk.worktree("one"), None), ["leaf"]);
    // With this it takes all of them.
    assert_eq!(edit(&desk.worktree("two"), Some("1")), ["leaf", "mid", "tool"]);
}

/// Then the small functions of a crate are also in those that use it.
#[test]
fn with_optimizations_others_see_all_the_code() {
    let members = "['leaf', 'mid', 'mac', 'generated', 'here', 'app', 'tool']";
    let workspace = format!("[workspace]\nmembers = {members}\nresolver = '2'\n\n[profile.dev]\nopt-level = 1\n");
    let desk = Desk::with(&[("Cargo.toml", &workspace)]);
    let one = desk.worktree("one");
    compiled(&one);
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert_eq!(compiled(&one), ["leaf", "mid", "tool"]);
    assert!(one.output("tool").starts_with("43 "));
    one.edit("leaf/src/lib.rs", "mod parser;", "mod parser; // It parses.");
    check_that_nothing_happens(&one, "a comment");
}

#[test]
fn a_crate_with_a_feature_is_another_one() {
    let leaf = "mod parser;\n\npub fn is_odd() -> bool {\n    cfg!(feature = \"odd\")\n}\n";
    let desk = Desk::with(&[
        ("leaf/Cargo.toml", &package("leaf", "[features]\nodd = []")),
        ("leaf/src/lib.rs", leaf),
        (
            "tool/Cargo.toml",
            &package("tool", "[features]\nodd = ['leaf/odd']\n\n[dependencies]\nleaf = { path = '../leaf' }"),
        ),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{}\", leaf::is_odd());\n}\n"),
    ]);
    let one = desk.worktree("one");
    let ask = |features: &str| {
        let built = quickly(&one, &format!("build -p tool{features}"));
        assert!(built.success, "{}", built.said);
        one.prints()
    };
    for edit in ["mod parser;", "mod parser; // It parses."] {
        one.edit("leaf/src/lib.rs", "mod parser;", edit);
        assert_eq!([ask(""), ask(" --features odd")], ["false\n", "true\n"], "{edit}");
    }
}

#[test]
fn a_crate_with_macros_and_one_that_uses_them_are_like_the_rest() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    compiled(&one);
    one.write("mac/src/lib.rs", &(one.read("mac/src/lib.rs") + "\n#[cfg(test)]\nmod tests {}\n"));
    check_that_nothing_happens(&one, "a test of a macro");
    one.edit("mac/src/lib.rs", "    \"1u64\"", "    // It has a type.\n    \"1u64\"");
    check_that_nothing_happens(&one, "more lines in a macro");
    one.edit("mid/src/lib.rs", "mac::one!())", "mac::one!()) // One more.");
    check_that_nothing_happens(&one, "a comment after a macro");
}

/// Those of two worktrees are the same but for a path as long as the other one.
#[test]
fn macros_that_write_where_they_are_are_others_in_each_worktree() {
    let macros = "use proc_macro::TokenStream;\n\n#[proc_macro]\npub fn one(_: TokenStream) -> TokenStream {\n    \
        format!(\"{:?}\", env!(\"CARGO_MANIFEST_DIR\")).parse().unwrap()\n}\n";
    let desk = Desk::with(&[
        ("mac/src/lib.rs", macros),
        ("mid/src/lib.rs", "pub fn place() -> &'static str {\n    mac::one!()\n}\n"),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{}\", mid::place());\n}\n"),
        ("app/src/main.rs", "fn main() {}\n"),
    ]);
    for name in ["one", "two"] {
        let worktree = desk.worktree(name);
        compiled(&worktree);
        assert_eq!(worktree.output("tool"), format!("{}\n", worktree.path.join("mac").display()));
    }
}

#[test]
fn only_the_tests_that_change_are_compiled() {
    let mid = "pub fn next(x: u64) -> u64 {\n    leaf::add(x, mac::one!())\n}\n\n\
        #[test]\nfn goes_on() {\n    assert_eq!(next(1), 2);\n}\n";
    let desk = Desk::with(&[("mid/src/lib.rs", mid)]);
    let one = desk.worktree("one");
    let build = || {
        let built = quickly(&one, "test --no-run -p leaf -p mid");
        assert!(built.success, "{}", built.said);
        built.compiled
    };
    build();
    let before = stamps(&one);
    one.write("leaf/src/lib.rs", &(one.read("leaf/src/lib.rs") + TEST));
    assert_eq!(build(), ["leaf"], "with its tests, and not without them");
    let changed = changed(&before, &one);
    let is_right = matches!(changed.as_slice(), [test] if test.starts_with("leaf-"));
    assert!(is_right || !links_again(), "{changed:?}");
}

#[test]
fn a_warning_is_said_again_while_it_shows_what_there_is() {
    let leaf = "pub fn add(a: u64, b: u64) -> u64 {\n    let odd = 1; // One.\n    a + b\n}\n\n\
        pub fn this_file() -> &'static str {\n    file!()\n}\n";
    let desk = Desk::with(&[("leaf/src/lib.rs", leaf)]);
    let one = desk.worktree("one");
    let says = |built: &Built, comment: &str| built.said.contains("`odd`") && built.said.contains(comment);
    assert!(says(&quick(&one), "// One."));
    one.write("leaf/src/lib.rs", &format!("{leaf}{TEST}"));
    let built = quick(&one);
    assert_eq!(built.compiled, [""; 0]);
    assert!(says(&built, "// One."), "{}", built.said);
    one.edit("leaf/src/lib.rs", "// One.", "// Two.");
    let built = quick(&one);
    assert_eq!(built.compiled, ["leaf"]);
    assert!(says(&built, "// Two."), "{}", built.said);
}

#[test]
fn a_source_that_a_macro_reads_counts_as_it_is_written() {
    let macros = "use proc_macro::TokenStream;\n\n\
        #[proc_macro]\npub fn one(_: TokenStream) -> TokenStream {\n    \"1u64\".parse().unwrap()\n}\n\n\
        #[proc_macro]\npub fn parser(_: TokenStream) -> TokenStream {\n    \
        let package = std::path::PathBuf::from(std::env::var_os(\"CARGO_MANIFEST_DIR\").unwrap());\n    \
        format!(\"{:?}\", std::fs::read_to_string(package.join(\"src/parser.rs\")).unwrap()).parse().unwrap()\n}\n";
    let manifest = package("leaf", "[dependencies]\nmac = { path = '../mac' }");
    let desk = Desk::with(&[("mac/src/lib.rs", macros), ("leaf/Cargo.toml", &manifest)]);
    let one = desk.worktree("one");
    one.edit("leaf/src/lib.rs", "mod parser;", "pub const PARSER: &str = mac::parser!();\nmod parser;");
    one.edit("tool/src/main.rs", "leaf::this_file()", "leaf::PARSER");
    compiled(&one);
    one.edit("leaf/src/parser.rs", "Option<u64> {", "Option<u64> { // If there is any.");
    assert_eq!(compiled(&one), ["leaf", "mid", "tool"]);
    assert!(one.output("tool").contains("If there is any."));
}

#[test]
fn whoever_wants_to_be_sure_compiles_it() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    let clippy = || one.run(one.clippy("-p leaf", "").env(RELINK_VARIABLE, remembered(&one))).compiled;
    compiled(&one);
    clippy();
    one.build("build -p tool --target-dir target/sure");
    let is_second = |it: &PathBuf| it.parent().unwrap().extension().is_some_and(|it| it == "kept");
    assert!(!files(one.path.join("target/sure")).iter().any(is_second), "Cargo leaves nothing like that");
    one.write("leaf/src/lib.rs", &(one.read("leaf/src/lib.rs") + TEST));
    assert_eq!(compiled(&one), [""; 0]);
    assert!(one.build("build -p tool --target-dir target/sure").has("leaf"));
    assert!(clippy().has("leaf"), "it reads the comments too");
}

#[test]
fn whoever_wants_to_be_sure_gets_the_result_of_the_same_text() {
    let desk = Desk::new();
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let leaf = |worktree: &Worktree| {
        let made = files(worktree.path.join("target/debug"));
        let is_leaf = |it: &PathBuf| {
            let name = it.file_name().unwrap().to_string_lossy();
            name.starts_with("libleaf-") && name.ends_with(".rlib") && !it.parent().unwrap().ends_with(".kept")
        };
        std::fs::read(made.into_iter().find(is_leaf).unwrap()).unwrap()
    };
    one.build("build -p leaf");
    let first = leaf(&one);
    for worktree in [&one, &two] {
        worktree.write("leaf/src/lib.rs", &(worktree.read("leaf/src/lib.rs") + TEST));
        worktree.build("build -p leaf");
    }
    assert_ne!(leaf(&one), first, "it has the digest of the source inside");
    assert!(leaf(&one) == leaf(&two));
}

#[test]
fn cargo_does_not_ask_twice() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    compiled(&one);
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert_eq!(compiled(&one), ["leaf"]);
    assert!(!is_asked_again(&one), "what is above it is older, and it is right");
    one.edit("generated/build.rs", "fn main() {", "fn main() { // It writes a table.");
    assert!(compiled(&one).has("build_script_build"));
    assert!(!is_asked_again(&one), "the script has just run, and has written the same");
    one.edit("leaf/src/parser.rs", "Option<u64> {", "Option<u64> { // If there is any.");
    check_that_nothing_happens(&one, "a comment, when the program has another date");
}
