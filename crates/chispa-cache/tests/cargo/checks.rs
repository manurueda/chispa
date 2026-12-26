//! Whoever confirms an answer compiles some of what is in the cache again, and compares.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use chispa_cache::{Entry, Journal, Outcome};

use super::linked::shares_programs;
use super::review::review;
use crate::desk::{Built, Desk, WITH_NATIVE, Worktree, package, shares_everything};

/// What a file with `mac` in it looks like if its macro is what this code makes.
fn macros(code: &str) -> String {
    format!(
        "use proc_macro::TokenStream;\n\n\
         extern \"C\" {{ fn getrlimit(what: i32, limits: *mut [u64; 2]) -> i32; }}\n\n\
         /// Nobody sees that somebody asks this, and it is not the same for everybody.\n\
         #[allow(dead_code)]\nfn leaves_cores() -> bool {{\n    let mut limits = [0; 2];\n    \
         assert_eq!(unsafe {{ getrlimit(4, &mut limits) }}, 0);\n    limits[0] > 0\n}}\n\n\
         #[proc_macro]\npub fn found(_: TokenStream) -> TokenStream {{\n    {code}\n}}\n\n\
         #[proc_macro]\npub fn one(_: TokenStream) -> TokenStream {{\n    \"1u64\".parse().unwrap()\n}}\n"
    )
}

/// `mid` has what the macro makes in the code of a function, and `tool` prints it.
fn desk(code: &str) -> Desk {
    Desk::with(&[
        ("mac/src/lib.rs", &macros(code)),
        (
            "mid/src/lib.rs",
            "pub fn found() -> u64 {\n    mac::found!()\n}\n\npub fn next(x: u64) -> u64 {\n    leaf::add(x, mac::one!())\n}\n",
        ),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{} {}\", mid::next(2), mid::found());\n}\n"),
    ])
}

/// What nobody can see that `mid` depends on.
const HIDDEN: &str = "format!(\"{}u64\", u64::from(leaves_cores())).parse().unwrap()";

/// The same command where a program that breaks may leave its memory in a file, or not.
fn with_core(cargo: &Command, leaves_cores: bool) -> Command {
    let mut shell = Command::new("/bin/sh");
    shell
        .arg("-c")
        .arg(format!("ulimit -S -c {}; exec \"$0\" \"$@\"", u8::from(leaves_cores)))
        .arg(cargo.get_program());
    shell.args(cargo.get_args()).current_dir(cargo.get_current_dir().unwrap());
    for (name, value) in cargo.get_envs() {
        match value {
            Some(value) => shell.env(name, value),
            None => shell.env_remove(name),
        };
    }
    shell
}

/// Builds as whoever confirms an answer, and checks so many of each hundred.
fn confirm(worktree: &Worktree, leaves_cores: bool, checks: &str) -> Built {
    let mut cargo = worktree.cargo("build -p tool");
    cargo.env("CHISPA_PRIORITY", "background").env("CHISPA_CHECKS", checks);
    worktree.run(with_core(&cargo, leaves_cores))
}

/// The checks in the journal, with the crates in alphabetical order.
fn checks(desk: &Desk) -> Vec<Entry> {
    let mut checks = Journal::new(&desk.path("cache")).entries();
    checks.retain(|it| [Outcome::Checked, Outcome::Restless, Outcome::Wrong].contains(&it.outcome));
    checks.sort_by(|one, other| one.what.cmp(&other.what));
    checks
}

/// The crates of those that went like this.
fn went(desk: &Desk, outcome: Outcome) -> Vec<String> {
    checks(desk).into_iter().filter(|it| it.outcome == outcome).map(|it| it.what).collect()
}

/// What is in a folder of the cache, if it is there.
fn inside(desk: &Desk, folder: &str) -> Vec<PathBuf> {
    fs::read_dir(desk.path("cache").join(folder)).into_iter().flatten().map(|it| it.unwrap().path()).collect()
}

#[track_caller]
fn nothing_is_left_behind(desk: &Desk) {
    let left =
        inside(desk, "").into_iter().filter(|it| it.file_name().unwrap().to_str().unwrap().starts_with("cleared"));
    assert_eq!(left.collect::<Vec<_>>(), [""; 0].map(PathBuf::from));
}

#[test]
fn what_is_right_is_compiled_again_and_used() {
    if !shares_everything() {
        return;
    }
    // One of them makes a static library too, with the objects of all that it uses, and a dynamic one.
    let mid = "[lib]\ncrate-type = ['lib', 'staticlib', 'cdylib']\n\n\
        [dependencies]\nleaf = { path = '../leaf' }\nmac = { path = '../mac' }";
    let desk = Desk::with(&[("mid/Cargo.toml", &package("mid", mid))]);
    desk.worktree("one").build("build");
    let two = desk.worktree("two");
    let mut cargo = two.cargo("build");
    let built = two.run(cargo.env("CHISPA_PRIORITY", "background").env("CHISPA_CHECKS", "100"));
    assert!(built.success, "{}", built.said);
    // `here` and the program with it are not for another worktree, so there is nothing to check.
    let checked = ["build_script_build", "generated", "leaf", "mac", "mid", "tool"];
    assert_eq!(went(&desk, Outcome::Checked), checked);
    assert_eq!(checks(&desk).len(), checked.len(), "{:?}", checks(&desk));
    assert_eq!(built.compiled, crate::desk::ALL, "each of them once");
    assert!(two.output("app").contains("two") && !two.output("tool").is_empty());
    nothing_is_left_behind(&desk);
    assert!(inside(&desk, "wrong").is_empty());
}

/// What rustc makes from what it remembers has another form, and does the same.
#[test]
fn what_was_made_of_an_edit_is_right_too() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    one.build("build");
    let edits = [
        ("leaf/src/lib.rs", "a.checked_add(b)", "b.checked_add(a)"),
        ("leaf/src/lib.rs", "file!()", "let _unused = 1;\n    file!()"),
        (
            "leaf/src/parser.rs",
            "pub fn largest",
            "/// One.\npub struct One;\n\nimpl One {\n    pub fn new() -> Self {\n        One\n    }\n}\n\npub fn largest",
        ),
        ("leaf/src/parser.rs", "xs.iter().copied().max()", "xs.iter().max().copied()"),
        ("mid/src/lib.rs", "leaf::add(x, mac::one!())", "leaf::add(mac::one!(), x)"),
        ("mac/src/lib.rs", "\"1u64\".parse().unwrap()", "\"1_u64\".parse().unwrap()"),
    ];
    for (at, (file, from, to)) in edits.into_iter().enumerate() {
        one.edit(file, from, to);
        one.build("build");
        let other = desk.worktree(&format!("other-{at}"));
        edits[..=at].iter().for_each(|(file, from, to)| other.edit(file, from, to));
        let mut cargo = other.cargo("build");
        let built = other.run(cargo.env("CHISPA_PRIORITY", "background").env("CHISPA_CHECKS", "100"));
        assert!(built.success, "{}", built.said);
    }
    assert!(!shares_programs() || went(&desk, Outcome::Checked).len() > 20, "{:?}", checks(&desk));
    let odd: Vec<_> = checks(&desk).into_iter().filter(|it| it.outcome != Outcome::Checked).collect();
    assert!(odd.is_empty() && inside(&desk, "wrong").is_empty(), "{odd:#?}");
}

#[test]
fn a_wrong_result_is_found_and_the_package_is_not_shared_any_more() {
    if !shares_everything() {
        return;
    }
    let desk = desk(HIDDEN);
    let [one, wrong, two, three, theirs] = ["one", "wrong", "two", "three", "theirs"].map(|it| desk.worktree(it));
    assert!(confirm(&one, false, "0").success);
    assert_eq!(one.prints(), "3 0\n");
    assert!(confirm(&wrong, true, "0").success);
    assert_eq!(wrong.prints(), "3 0\n", "this is what the checks are for");

    let built = confirm(&two, true, "100");
    assert!(built.success, "{}", built.said);
    assert_eq!(two.prints(), "3 1\n");
    assert_eq!(went(&desk, Outcome::Wrong), ["mid"], "{:?}", checks(&desk));
    // Compiled by itself, and twice aside to be sure.
    assert_eq!(built.compiled, ["build_script_build", "generated", "leaf", "mac", "mid", "mid", "mid", "tool"]);
    nothing_is_left_behind(&desk);

    // From now on nobody gets one, whoever asks.
    let built = three.run(three.cargo("build -p tool"));
    assert_eq!(built.compiled, ["mid", "tool"]);
    let journal = Journal::new(&desk.path("cache")).entries();
    let last = journal.iter().rfind(|it| it.what == "mid").unwrap();
    assert_eq!(last.unshared.as_deref(), Some("the cache was wrong about this package before"));
    // Whoever is under review takes the rest from there.
    review(&theirs);
    assert_eq!(theirs.build("build -p tool"), ["mid", "tool"]);

    // Cargo does not know it, so somebody has to tell it.
    assert_eq!(confirm(&wrong, true, "0").compiled, [""; 0]);
    assert_eq!(wrong.prints(), "3 0\n");
    chispa_cache::forget_wrong(&desk.path("cache"), &wrong.path.join("target")).unwrap();
    assert_eq!(confirm(&wrong, true, "0").compiled, ["mid", "tool"]);
    assert_eq!(wrong.prints(), "3 1\n");

    let found = chispa_cache::wrong(&desk.path("cache")).unwrap();
    let [found] = &found[..] else { panic!("{found:?}") };
    assert_eq!((&*found.package, &*found.version), ("mid", "0.1.0"));
    let (folder, report) = (found.report.parent().unwrap(), fs::read_to_string(&found.report).unwrap());
    assert_eq!(fs::metadata(folder).unwrap().permissions().mode() & 0o777, 0o700, "nobody else can open it");
    for part in ["mid 0.1.0", ".rlib is not the same", "mid/src/lib.rs", "<profile>/"] {
        assert!(report.contains(part), "{part}: {report}");
    }
    assert!(!report.contains(desk.path("").to_str().unwrap()), "{report}");
    for version in ["kept", "made"] {
        let library = fs::read_dir(folder.join(version)).unwrap().map(|it| it.unwrap().path());
        assert!(library.into_iter().any(|it| it.extension().is_some_and(|it| it == "rlib")), "{version}");
    }
}

/// What others see of a crate has no code, so it is the metadata that tell.
#[test]
fn a_wrong_constant_is_found_too() {
    if !shares_everything() {
        return;
    }
    let desk = desk(HIDDEN);
    for file in ["mid/src/lib.rs", "tool/src/main.rs"] {
        let text = fs::read_to_string(desk.path("repository").join(file)).unwrap();
        let text =
            text.replace("pub fn found() -> u64 {\n    mac::found!()\n}", "pub const FOUND: u64 = mac::found!();");
        desk.write(file, &text.replace("mid::found()", "mid::FOUND"));
    }
    desk.commit();
    assert!(confirm(&desk.worktree("one"), false, "0").success);
    let two = desk.worktree("two");
    assert!(confirm(&two, true, "100").success);
    assert_eq!(two.prints(), "3 1\n");
    assert_eq!(went(&desk, Outcome::Wrong), ["mid"], "{:?}", checks(&desk));
}

#[test]
fn what_does_not_compile_any_more_is_wrong() {
    if !shares_everything() {
        return;
    }
    let desk = desk("assert!(!leaves_cores(), \"only for whoever leaves none\");\n    \"0u64\".parse().unwrap()");
    assert!(confirm(&desk.worktree("one"), false, "0").success);
    let built = confirm(&desk.worktree("two"), true, "100");
    assert!(!built.success && built.said.contains("only for whoever leaves none"), "{}", built.said);
    assert_eq!(went(&desk, Outcome::Wrong), ["mid"], "{:?}", checks(&desk));
    let report = fs::read_to_string(&chispa_cache::wrong(&desk.path("cache")).unwrap()[0].report).unwrap();
    assert!(report.contains("rustc does not accept it now"), "{report}");
}

#[test]
fn nobody_is_to_blame_for_what_never_comes_out_the_same() {
    if !shares_everything() {
        return;
    }
    let chance = "use std::hash::{BuildHasher, RandomState};\n    \
        format!(\"{}u64\", RandomState::new().hash_one(1)).parse().unwrap()";
    let desk = desk(chance);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    assert!(confirm(&one, false, "0").success);
    let built = confirm(&two, false, "100");
    assert!(built.success, "{}", built.said);
    assert_eq!(two.prints(), one.prints(), "it is used as always");
    assert_eq!(went(&desk, Outcome::Restless), ["mid"], "{:?}", checks(&desk));
    assert!(went(&desk, Outcome::Wrong).is_empty() && inside(&desk, "wrong").is_empty());
    nothing_is_left_behind(&desk);
}

/// Whoever checks waits longer than anybody else, and in the meantime somebody compiles that library again.
#[test]
fn nobody_is_to_blame_for_a_library_that_changes_in_the_meantime() {
    let desk = Desk::with(&[("leaf/build.rs", WITH_NATIVE), ("leaf/native/README", "")]);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    for worktree in [&one, &two] {
        fs::copy(desk.native(41), worktree.path.join("leaf/native/libnative.a")).unwrap();
    }
    one.build("build -p leaf");
    let mut cargo = two.cargo("build -p leaf");
    let new = desk.native(42);
    cargo.env("BEFOREHAND", format!("test $0 != leaf || cp '{}' leaf/native/libnative.a", new.display()));
    let built = two.run(cargo.env("CHISPA_PRIORITY", "background").env("CHISPA_CHECKS", "100"));
    assert!(built.success && built.compiled.has("leaf"), "{built:?}");
    assert!(went(&desk, Outcome::Wrong).is_empty() && inside(&desk, "wrong").is_empty(), "{:?}", checks(&desk));
}

#[test]
fn nothing_is_said_if_nobody_could_compare() {
    if !shares_everything() {
        return;
    }
    let desk = Desk::new();
    desk.worktree("one").build("build -p tool");
    let two = desk.worktree("two");
    let mut cargo = two.cargo("build -p tool");
    // The compiler crashes with this one.
    cargo.env("BEFOREHAND", "test \"$0\" != leaf");
    let built = two.run(cargo.env("CHISPA_PRIORITY", "background").env("CHISPA_CHECKS", "100"));
    assert!(built.success, "{}", built.said);
    assert_eq!(went(&desk, Outcome::Checked), ["build_script_build", "generated", "mac", "mid", "tool"]);
    assert_eq!(checks(&desk).len(), 5, "{:?}", checks(&desk));
    two.output("tool");
    nothing_is_left_behind(&desk);
}

#[test]
fn whoever_waits_for_an_answer_does_not_wait_for_this() {
    let desk = Desk::new();
    desk.worktree("one").build("build -p tool");
    for (at, (priority, checks)) in [("answer", "100"), ("awaited", "100"), ("background", "0")].into_iter().enumerate()
    {
        let worktree = desk.worktree(&format!("other-{at}"));
        let mut cargo = worktree.cargo("build -p tool");
        let built = worktree.run(cargo.env("CHISPA_PRIORITY", priority).env("CHISPA_CHECKS", checks));
        assert_eq!(built.compiled, [""; 0], "{priority}");
    }
    assert_eq!(checks(&desk), []);
}
