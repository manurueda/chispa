//! What somebody has compiled is not compiled again, in any worktree, and nobody has to install anything for it.

mod common;

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use chispa_engine::kit::{LEAF, is_before};
use common::Desk;

/// Whether a program of one worktree is good for the others. On Linux nobody can see which libraries it has if Cargo
/// keeps them all together.
fn shares_programs() -> bool {
    cfg!(target_os = "macos") || !is_before(100)
}

/// Elsewhere nobody can look at what tests do, so they run again after any edit in their package.
const WATCHES_TESTS: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

/// Since 1.102 Cargo empties the folder of a program each time that it asks for it. So the same program is another file
/// then, and its tests run again.
fn cargo_empties_folders() -> bool {
    !is_before(102)
}

/// How many compiles went each way so far, of what can be shared.
#[derive(Debug, PartialEq)]
struct Compiles {
    reused: u64,
    done: u64,
}

fn compiles(desk: &Desk) -> Compiles {
    let said = desk.json(&["cache"]);
    let mut all = said["compiles"].as_object().unwrap().clone();
    let shares_programs = shares_programs();
    all.retain(|outcome, _| shares_programs || outcome != "alone");
    let reused = all.remove("reused").map_or(0, |it| it.as_u64().unwrap());
    Compiles { reused, done: all.values().map(|it| it.as_u64().unwrap()).sum() }
}

/// Another worktree of the same project, with the same source.
fn another_worktree(desk: &Desk) -> PathBuf {
    let other = desk.home.path().join("other");
    assert!(desk.git(&["worktree", "add", "-q", other.to_str().unwrap()]).status.success());
    other
}

#[test]
fn another_worktree_reuses_what_this_one_compiled() {
    let desk = Desk::new();
    let other = another_worktree(&desk);
    assert_eq!(desk.chispa(&["test"]).code, Some(0));
    assert_eq!(desk.chispa(&["wait"]).code, Some(0));
    let before = compiles(&desk);
    assert!(before.done > 0, "{before:?}");

    let there = desk.chispa_in(&other, &["test", "--engine", "stock", "--again"]);
    assert_eq!(there.code, Some(0), "{}{}", there.out, there.err);
    let after = compiles(&desk);
    assert!(after.reused > before.reused, "{before:?} {after:?}\n{}", desk.chispa(&["cache"]).out);
    assert_eq!(after.done, before.done, "it compiled something again\n{}", desk.chispa(&["cache"]).out);
}

/// Some give a new worktree the files of another one with other names (`cp -l`). A build script writes in those that
/// are there, so what it leaves in one worktree is in the other one too.
#[test]
fn what_a_build_script_leaves_is_only_for_its_worktree() {
    let desk = Desk::new();
    let script = "fn main() {\n    println!(\"cargo::rerun-if-changed=words.txt\");\n    \
        let out = std::path::PathBuf::from(std::env::var_os(\"OUT_DIR\").unwrap()).join(\"words.txt\");\n    \
        std::fs::write(out, std::fs::read(\"words.txt\").unwrap()).unwrap();\n}\n";
    let library = "pub const WORDS: &str = include_str!(concat!(env!(\"OUT_DIR\"), \"/words.txt\"));\n\n\
        #[test]\nfn they_are_those_of_here() {\n    \
        assert_eq!(WORDS, std::fs::read_to_string(\"words.txt\").unwrap());\n}\n";
    let library = format!("{LEAF}\n{library}");
    for (file, text) in [("build.rs", script), ("words.txt", "one"), ("src/lib.rs", &library)] {
        desk.project.write(&format!("leaf/{file}"), text);
    }
    desk.commit("words");
    let (one, two) = (desk.project.root(), another_worktree(&desk));
    let tests_pass = || {
        let cargo = desk.command("cargo").args(["test", "-p", "leaf", "--offline"]).output().unwrap();
        assert!(cargo.status.success(), "{}", String::from_utf8_lossy(&cargo.stdout));
    };
    tests_pass();
    let copied = Command::new("cp").arg("-Rpl").args([one.join("target"), two.join("target")]).status().unwrap();
    assert!(copied.success());
    fs::write(two.join("leaf/words.txt"), "two").unwrap();
    let there = desk.chispa_in(&two, &["build"]);
    assert_eq!(there.code, Some(0), "{}{}", there.out, there.err);
    // Cargo does not know who has been there, and compiles only this.
    desk.project.write("leaf/src/lib.rs", &format!("{library}\npub fn edit() {{}}\n"));
    tests_pass();
}

/// Whoever builds wants the program, and not only to know that it can be built.
#[test]
fn whoever_builds_has_the_program_in_every_worktree() {
    let desk = Desk::new();
    let other = another_worktree(&desk);
    for (command, program) in [("build", "debug/plain"), ("test --no-run", "chispa/debug/plain")] {
        let words: Vec<_> = command.split(' ').collect();
        for (dir, is_new) in [(desk.project.root(), true), (&other, true), (&other, false)] {
            let program = dir.join("target").join(program);
            assert!(is_new || fs::remove_file(&program).is_ok());
            let said = desk.chispa_in(dir, &words);
            assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
            assert!(program.is_file(), "{command} in {}: {}", dir.display(), said.err);
        }
    }
}

#[test]
fn whoever_confirms_reuses_what_the_engine_compiled() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["test"]).code, Some(0));
    assert_eq!(desk.chispa(&["wait"]).code, Some(0));
    let all = compiles(&desk);
    // Each of them compiles the same things, and only the first one has to do it.
    assert_eq!(all.reused, all.done, "{}", desk.chispa(&["cache"]).out);
}

/// Cargo sees another compiler if what is in its place says another version, and then it compiles everything again.
#[test]
fn whoever_uses_cargo_in_between_does_not_start_again() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["test", "--engine", "stock"]).code, Some(0));
    let cargo = desk.command("cargo").args(["test", "--no-run"]).output().unwrap();
    let said = String::from_utf8(cargo.stderr).unwrap();
    assert!(cargo.status.success() && !said.contains("Compiling"), "{said}");
}

/// Many people only have us between Cargo and rustc. Then nobody confirms anything, and nobody else would do it.
#[test]
fn whoever_only_uses_it_with_cargo_gets_rid_of_what_nobody_needs_too() {
    let desk = Desk::new();
    let ours = |name: &str| desk.home.path().join("chispa").join(name);
    let build = |code: &str| {
        desk.project.write("leaf/src/lib.rs", &format!("{LEAF}{code}"));
        let cargo = desk.command("cargo").args(["build", "--offline"]).env("RUSTC_WRAPPER", "chispa").output().unwrap();
        assert!(cargo.status.success(), "{}", String::from_utf8_lossy(&cargo.stderr));
    };
    build("");
    // Another worktree, which is gone by now, and what somebody was deleting when they were killed.
    let other = another_worktree(&desk);
    assert_eq!(desk.chispa_in(&other, &["explain"]).code, Some(0));
    fs::remove_dir_all(&other).unwrap();
    let cleared = ours("cache/cleared-1-store");
    fs::create_dir(&cleared).unwrap();
    let an_hour_ago = SystemTime::now() - Duration::from_secs(60 * 60);
    let set_back = |it: &Path| File::open(it).unwrap().set_modified(an_hour_ago).unwrap();
    set_back(&cleared);
    let are_there = || [fs::read_dir(ours("state/worktrees")).unwrap().next().is_some(), cleared.exists()];

    build("\npub fn once() {}\n");
    desk.until("nobody of ours is running", || desk.processes().is_empty());
    assert_eq!(are_there(), [true; 2], "somebody has just looked");
    // Nobody looks at that date more than once an hour either.
    let notes = fs::read_dir(ours("state/targets")).unwrap().map(|it| it.unwrap().path());
    notes.chain([ours("state/cleaned")]).for_each(|it| set_back(&it));
    build("\npub fn twice() {}\n");
    desk.until("both are gone", || are_there() == [false; 2]);
}

/// What our engine leaves is not what stock Cargo would have left, so nobody else may take it for that.
#[test]
fn what_our_engine_builds_is_apart_from_what_cargo_does() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["test", "--engine", "quick"]).code, Some(0));
    let is_there = |it: &str| desk.project.root().join(it).exists();
    assert_eq!(["target/chispa/debug", "target/debug"].map(is_there), [true, false]);
    assert!(is_there("target/CACHEDIR.TAG"), "the directory is as Cargo would have made it");
    assert_eq!(desk.git(&["status", "--porcelain"]).stdout, b"");
    assert!(desk.command("cargo").arg("clean").status().unwrap().success());
    assert!(!is_there("target"), "and Cargo takes it away");
}

#[test]
fn our_engine_builds_outside_if_the_project_has_no_place_for_that() {
    let elsewhere = tempfile::tempdir().unwrap();
    let count = |it: &Path| fs::read_dir(it).unwrap().count();
    let ask = |desk: &Desk, target: Option<&Path>| {
        let mut chispa = desk.command("chispa");
        chispa.args(["test", "--engine", "quick"]).envs(target.map(|it| ("CARGO_TARGET_DIR", it)));
        assert!(chispa.output().unwrap().status.success());
        assert_eq!(count(&desk.home.path().join("chispa/cache/quick")), 1);
    };
    let seen = Desk::new();
    seen.project.write(".gitignore", "nothing\n");
    ask(&seen, None);
    assert!(!seen.project.root().join("target").exists(), "Git would see it");

    let moved = Desk::new();
    ask(&moved, Some(elsewhere.path()));
    assert!(!moved.project.root().join("target").exists());
    assert_eq!(count(elsewhere.path()), 0, "everybody may use the same one");

    let linked = Desk::new();
    linked.project.write(".gitignore", "target\n");
    symlink(elsewhere.path(), linked.project.root().join("target")).unwrap();
    ask(&linked, None);
    assert_eq!(count(elsewhere.path()), 0, "another worktree may have the same link");
}

/// When there is no room at all, it goes as soon as nobody uses it. Nothing is lost but time.
#[test]
fn what_we_build_goes_when_there_is_no_room_and_is_built_again() {
    let desk = Desk::new();
    let ask = |args: &[&str]| {
        let said = desk.command("chispa").args(args).env("CHISPA_BUILDS_LIMIT", "0").output().unwrap();
        String::from_utf8(said.stdout).unwrap()
    };
    assert!(ask(&["test"]).contains("PROVISIONAL  passed"));
    assert!(ask(&["wait"]).contains("CONFIRMED  passed"));
    let built = || {
        let count = |it: &str| fs::read_dir(desk.home.path().join("chispa/cache").join(it)).unwrap().count();
        [count("copies"), count("quick"), usize::from(desk.project.root().join("target/chispa").exists())]
    };
    assert_eq!(built(), [1; 3], "it was the first compile, so nobody cleans up in this hour");
    // Whoever compiles something after that starts this. What the one who confirms still has stays.
    desk.until("it is gone", || {
        ask(&["_tidy"]);
        built() == [0; 3]
    });
    assert_eq!(desk.git(&["status", "--porcelain"]).stdout, b"");
    desk.project.write("leaf/notes.txt", "another source");
    assert!(ask(&["test"]).contains("PROVISIONAL  passed"));
    assert!(ask(&["wait"]).contains("CONFIRMED  passed"));
    assert_eq!(built(), [1; 3]);
}

/// How many crates there are of which the cache has what the compiler remembers.
fn sessions(desk: &Desk) -> usize {
    let folders = fs::read_dir(desk.home.path().join("chispa/cache/edits/records")).into_iter().flatten();
    let files = folders.flat_map(|it| fs::read_dir(it.unwrap().path()).unwrap());
    files
        .filter(|it| fs::read_to_string(it.as_ref().unwrap().path()).is_ok_and(|it| it.contains("dep-graph.bin")))
        .count()
}

#[test]
fn the_first_edit_in_another_worktree_starts_from_what_the_compiler_remembers_here() {
    if is_before(88) {
        // What it remembers there is only good where it was.
        return;
    }
    let desk = Desk::new();
    let ask = |dir: &Path| {
        let mut chispa = desk.command("chispa");
        chispa.args(["test", "--lib", "-p", "leaf", "--engine", "quick"]).current_dir(dir);
        let output = chispa.env("CHISPA_SESSION_COST", "0").output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    };
    let resumed = || desk.json(&["cache"])["resumed"].as_u64().unwrap();
    ask(desk.project.root());
    desk.until("somebody keeps what the compiler remembers", || sessions(&desk) > 0);
    let other = another_worktree(&desk);
    fs::write(other.join("leaf/src/lib.rs"), LEAF.replace("a + b", "a + b + 1 - 1")).unwrap();
    assert_eq!(resumed(), 0);
    ask(&other);
    assert_eq!(resumed(), 1);
}

#[test]
fn who_is_already_there_stays() {
    let desk = Desk::new();
    let log = desk.home.path().join("log");
    let script = format!("#!/bin/sh\necho \"$2 $CHISPA_PRIORITY\" >> {}\nexec \"$@\"\n", log.display());
    desk.add_program("other-wrapper", &script);
    let wrapper = desk.home.path().join("bin/other-wrapper").display().to_string();
    desk.project.write(".cargo/config.toml", &format!("[build]\nrustc-wrapper = {wrapper:?}\n"));
    assert_eq!(desk.chispa(&["test"]).code, Some(0));
    assert_eq!(desk.chispa(&["wait"]).code, Some(0));
    let seen = fs::read_to_string(log).unwrap();
    assert!(seen.lines().count() > 2);
    let is_no_answer = |line: &str| line.ends_with(" awaited") || line.ends_with(" background");
    assert!(seen.lines().any(is_no_answer) && !seen.lines().all(is_no_answer), "it hears what is urgent: {seen}");
    assert_eq!(compiles(&desk), Compiles { reused: 0, done: 0 });
    let said = desk.chispa(&["cache"]).out;
    assert!(said.contains(&wrapper) && said.contains("not used"), "{said}");
}

/// If nobody said it, all that a person would see is that everything takes long.
#[test]
fn whoever_has_something_in_front_of_the_compiler_hears_that_nothing_is_shared() {
    let desk = Desk::new();
    let real = Path::new(env!("CARGO")).with_file_name("rustc");
    desk.add_program("rustc", &format!("#!/bin/sh\nexec '{}' \"$@\"\n", real.display()));
    let doctor = || desk.chispa(&["doctor"]).out;
    let says = |said: &str| said.contains("because of how Rust is installed");
    assert!(!says(&doctor()), "nobody has compiled anything yet");
    let said = desk.chispa(&["build"]);
    assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
    assert!(says(&doctor()), "{}{}", doctor(), desk.chispa(&["cache"]).out);
}

#[test]
fn it_can_be_emptied() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["test"]).code, Some(0));
    assert_eq!(desk.chispa(&["wait"]).code, Some(0));
    let bytes = || desk.json(&["cache"])["bytes"].as_u64().unwrap();
    assert!(bytes() > 0);
    let said = desk.chispa(&["cache", "clear"]);
    assert_eq!((said.code, bytes()), (Some(0), 0), "{}{}", said.out, said.err);
    assert_eq!(compiles(&desk), Compiles { reused: 0, done: 0 });
    // What is known is not lost with it, and whoever compiles next starts again.
    assert!(desk.chispa(&["test"]).out.contains("CONFIRMED"));
    assert_eq!(desk.chispa(&["test", "--again"]).code, Some(0));
}

/// A crate that uses another one, and its test.
fn add_mid(desk: &Desk, uses: &str) {
    let project = &desk.project;
    project.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\", \"mid\", \"plain\"]\nresolver = \"3\"\n");
    let manifest = "[package]\nname = \"mid\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nleaf = { path = \"../leaf\" }\n";
    project.write("mid/Cargo.toml", manifest);
    project.write("mid/src/lib.rs", &format!("pub fn mid() -> u64 {{\n    {uses}\n}}\n"));
    project.write("mid/tests/outside.rs", "#[test]\nfn is_three() {\n    assert_eq!(mid::mid(), 3);\n}\n");
}

/// The crates that were compiled since the last time that somebody looked, in alphabetical order. Those that nobody can
/// share are not here.
fn compiled(desk: &Desk) -> Vec<String> {
    let journal = desk.home.path().join("chispa/cache/journal");
    let text = fs::read_to_string(&journal).unwrap();
    fs::remove_file(journal).unwrap();
    let lines = text.lines().map(|it| serde_json::from_str::<serde_json::Value>(it).unwrap());
    let shares_programs = shares_programs();
    let real = lines.filter(|it| it["outcome"] != "Reused" && (shares_programs || it["outcome"] != "Alone"));
    let mut real: Vec<_> = real.map(|it| it["what"].as_str().unwrap().to_owned()).collect();
    real.sort_unstable();
    real
}

#[test]
fn what_an_edit_does_not_change_for_others_is_not_compiled_for_them() {
    let desk = Desk::new();
    add_mid(&desk, "leaf::add(1, 2)");
    let ask = || desk.chispa(&["test", "-p", "mid", "--engine", "quick"]);
    assert_eq!(ask().code, Some(0));
    assert_eq!(desk.chispa(&["wait"]).code, Some(0));
    compiled(&desk);
    desk.project.write("leaf/src/lib.rs", &LEAF.replace("a + b", "a + b + 1 - 1"));
    assert_eq!(ask().code, Some(0));
    // Of `mid`, only the program with its own tests, because there is `leaf` in it.
    assert_eq!(compiled(&desk), if shares_programs() { &["leaf", "mid", "outside"][..] } else { &["leaf"] });
    assert_eq!(desk.chispa(&["wait"]).code, Some(0), "and stock Rust says the same");

    desk.project.write("leaf/src/lib.rs", &LEAF.replace("a + b", "a + b + 1"));
    let said = ask();
    assert!(said.code == Some(101) && said.err.contains("left: 4"), "it is the new code that runs: {}", said.err);
}

/// Whoever writes a test of a library waits for that one, and for nothing that uses the library.
#[test]
fn nothing_above_starts_when_only_the_tests_of_a_library_change() {
    // With a script that looks at something that is not there, Cargo builds every time, and asks for everything above.
    for script in [None, Some("fn main() {\n    println!(\"cargo::rerun-if-changed=nothing\");\n}\n")] {
        let desk = Desk::new();
        add_mid(&desk, "leaf::add(1, 2)");
        script.iter().for_each(|it| desk.project.write("plain/build.rs", it));
        // It leaves something behind, so nobody but this worktree remembers what it said.
        let mark = desk.home.path().join("mark");
        let file = format!("std::fs::File::options().append(true).create(true).open({mark:?}).unwrap()");
        let line = format!("writeln!({file}, \"{{}}\", std::env::current_dir().unwrap().display()).unwrap();");
        let test = format!("use std::io::Write;\n\n#[test]\nfn runs() {{\n    {line}\n}}\n");
        desk.project.write("mid/tests/outside.rs", &test);
        let ask = || desk.chispa(&["test", "--workspace", "--engine", "quick"]);
        assert_eq!(ask().code, Some(0));
        assert_eq!(desk.chispa(&["wait"]).code, Some(0));
        compiled(&desk);
        fs::remove_file(&mark).unwrap();
        desk.project.write("leaf/src/lib.rs", &LEAF.replace("(1, 2), 3);\n    }", "(2, 2), 4);\n    }"));
        let said = ask();
        assert_eq!(said.code, Some(0), "{}", said.err);
        assert_eq!(said.err.contains("Doc-tests"), !WATCHES_TESTS, "the examples are the same: {}", said.err);
        // With its tests, and not without them.
        let expected = if shares_programs() { &["leaf"][..] } else { &[] };
        assert_eq!(compiled(&desk), expected, "{script:?} {}", said.err);
        // Stock Rust runs it too, in another place. If Cargo asks for it and it is not shared, it is made again. An
        // older Cargo is always asked.
        let has_run = fs::read_to_string(&mark).is_ok_and(|it| it.contains(desk.project.root().to_str().unwrap()));
        let is_made_again = !shares_programs() || cargo_empties_folders();
        assert_eq!(has_run, (script.is_some() || is_before(100)) && is_made_again, "{script:?} {}", said.err);
    }
}

/// rustc does not make a copy of a generic function if a crate below has one. An edit can take it away.
#[test]
fn nobody_hears_of_an_error_that_is_ours() {
    let desk = Desk::new();
    let leaf = |total: &str| {
        let pick = "pub fn pick<T: From<u8>>() -> T {\n    T::from(1)\n}\n\n";
        desk.project.write("leaf/src/lib.rs", &format!("{pick}pub fn total() -> u64 {{\n    {total}\n}}\n"));
    };
    desk.project.write("leaf/tests/outside.rs", "");
    add_mid(&desk, "leaf::pick::<u64>() + leaf::total()");
    leaf("pick::<u64>() + 1");
    let ask = || desk.chispa(&["test", "-p", "mid", "--engine", "quick"]);
    let said = ask();
    assert_eq!(said.code, Some(0), "{}", said.err);
    leaf("2");
    let said = ask();
    assert!(said.code == Some(0) && said.err.contains("Building again"), "{}", said.err);
    assert!(!desk.project.root().join("target/debug").exists(), "that is where Cargo builds, and nobody asked it");
    assert!(!said.err.contains("linking"), "{}", said.err);
    leaf("1 + 1");
    let said = ask();
    assert!(said.code == Some(0) && !said.err.contains("Building again"), "{}", said.err);
}
