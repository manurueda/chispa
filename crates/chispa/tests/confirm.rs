//! A fast answer now, and stock Rust behind it: the whole way, with the real command and a real repository.

mod common;

use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use chispa_engine::kit::is_before;
use chispa_process::write_script;
use common::{Desk, LEAF, LEAVE, Said};
use serde_json::Value;

#[test]
fn a_right_answer_is_confirmed_behind() {
    let desk = Desk::new();
    let first = desk.chispa(&["test"]);
    assert_eq!(first.code, Some(0), "{}{}", first.out, first.err);
    assert!(first.out.contains("PROVISIONAL"), "{}", first.out);
    let then = desk.chispa(&["wait"]);
    assert_eq!(then.code, Some(0), "{}{}", then.out, then.err);
    assert!(then.out.contains("CONFIRMED"), "{}", then.out);

    let again = desk.chispa(&["test"]);
    assert!(again.out.contains("CONFIRMED"), "{}", again.out);
    assert!(!again.err.contains("Running"), "the answer is known, so nothing runs: {}", again.err);
    let forced = desk.chispa(&["test", "--again"]);
    assert!(forced.err.contains("Finished"), "{}", forced.err);
}

/// What is behind a link can be from long before, and then Cargo does not see that it leads somewhere else.
#[test]
fn a_link_that_leads_somewhere_else_is_another_source() {
    let desk = Desk::new();
    let library = desk.project.root().join("leaf/src/lib.rs");
    desk.project.write("parts/right.rs", LEAF);
    desk.project.write("parts/wrong.rs", &LEAF.replace("a + b", "a"));
    // Our engine, stock Rust in the copy, and stock Rust where somebody works.
    let questions = [&["test", "-p", "leaf"][..], &["wait"], &["test", "-p", "leaf", "--lib", "--engine", "stock"]];
    for (leads_to, right) in [("../../parts/right.rs", 0), ("../../parts/wrong.rs", 101)] {
        fs::remove_file(&library).unwrap();
        symlink(leads_to, &library).unwrap();
        for question in questions {
            let Said { code, out, err } = desk.chispa(question);
            assert!(code == Some(right) && !out.contains("CONTRADICTED"), "{leads_to}, {question:?}: {out}{err}");
        }
    }
}

/// A repository with a macro that gives what is in a file, and tells nobody that it has read it. It looks in the
/// package, and then in the folders above.
fn with_a_macro_that_reads() -> Desk {
    let desk = Desk::new();
    let package = |name: &str| format!("[package]\nname = {name:?}\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    desk.project.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\", \"mac\"]\nresolver = \"3\"\n");
    desk.project.write("leaf/Cargo.toml", &format!("{}\n[dependencies]\nmac.path = \"../mac\"\n", package("leaf")));
    desk.project.write("mac/Cargo.toml", &format!("{}\n[lib]\nproc-macro = true\n", package("mac")));
    let mac = "#[proc_macro]\npub fn says(file: proc_macro::TokenStream) -> proc_macro::TokenStream {\n    \
               let (package, file) = (std::env::var(\"CARGO_MANIFEST_DIR\").unwrap(), file.to_string());\n    \
               let read = |it: &std::path::Path| std::fs::read_to_string(it.join(file.trim_matches('\"'))).ok();\n    \
               let text = std::path::Path::new(&package).ancestors().find_map(read).unwrap();\n    \
               format!(\"{text:?}\").parse().unwrap()\n}\n";
    desk.project.write("mac/src/lib.rs", mac);
    assert!(desk.command("cargo").args(["generate-lockfile", "--offline"]).status().unwrap().success());
    desk
}

/// Writes a test that passes if there is `right` in this file.
fn with_a_test_that_reads(desk: &Desk, file: &str) {
    let test = format!("#[test]\nfn reads() {{\n    assert_eq!(mac::says!({file:?}), \"right\");\n}}\n");
    desk.project.write("leaf/tests/outside.rs", &test);
}

const READS: [&str; 5] = ["test", "-p", "leaf", "--test", "outside"];

/// What there is to say once somebody has confirmed it behind, if nobody takes it away from them.
fn confirmed_behind(desk: &Desk) -> Value {
    let is_over = || !desk.json(&["status"])["verdict"].as_str().unwrap().starts_with("provisional");
    desk.until("somebody confirms it behind", is_over);
    desk.json(&["status"])
}

/// As those of `sqlx` do. On a stable compiler Cargo does not hear of it. The last one is only seen because the test
/// names it.
#[test]
fn an_edit_that_only_a_macro_reads_is_another_source() {
    let desk = with_a_macro_that_reads();
    let ask = |last: &[&str]| desk.chispa(&[&READS[..], last].concat());
    for (file, there) in [
        ("leaf/data/schema.json", "data/schema.json"),
        (".sqlx/query.json", ".sqlx/query.json"),
        ("migrations/1.sql", "../migrations/1.sql"),
    ] {
        with_a_test_that_reads(&desk, there);
        for (says, right) in [("right", 0), ("wrong", 101)] {
            desk.project.write(file, says);
            // Whatever our engine says, stock Rust sees it in the copy, and where somebody works.
            ask(&[]);
            for Said { code, out, err } in [desk.chispa(&["wait"]), ask(&["--again", "--engine", "stock"])] {
                assert!(code == Some(right) && !out.contains("PROVISIONAL"), "{file}, {says}: {out}{err}");
            }
        }
    }
}

/// As `cargo vendor` leaves it. Cargo compiles it once, and never looks at its sources again.
#[test]
fn an_edit_in_a_vendored_package_is_another_source() {
    let desk = Desk::new();
    let package = |name: &str| format!("[package]\nname = {name:?}\nversion = \"1.0.0\"\nedition = \"2024\"\n");
    let places = "[source.crates-io]\nreplace-with = \"here\"\n\n[source.here]\ndirectory = \"vendor\"\n";
    desk.project.write(".cargo/config.toml", places);
    desk.project.write("vendor/small/Cargo.toml", &package("small"));
    desk.project.write("vendor/small/.cargo-checksum.json", "{\"files\":{}}");
    desk.project.write("vendor/small/src/lib.rs", "pub const SAYS: &str = \"right\";\n");
    desk.project.write("leaf/Cargo.toml", &format!("{}\n[dependencies]\nsmall = \"1\"\n", package("leaf")));
    let test = "#[test]\nfn reads() {\n    assert_eq!(small::SAYS, \"right\");\n}\n";
    desk.project.write("leaf/tests/outside.rs", test);
    assert!(desk.command("cargo").args(["generate-lockfile", "--offline"]).status().unwrap().success());
    is_seen_everywhere(&desk, 0);
    desk.project.write("vendor/small/src/lib.rs", "pub const SAYS: &str = \"wrong\";\n");
    is_seen_everywhere(&desk, 101);
}

/// Cargo never empties the folder where a build script writes. So whoever reads something that no script makes any more
/// still found it, and only a clean build did not.
#[test]
fn what_a_build_script_does_not_make_any_more_is_gone() {
    const SCRIPT: &str = "fn main() {
    println!(\"cargo::rerun-if-changed=words\");
    let out = std::env::var(\"OUT_DIR\").unwrap();
    for word in std::fs::read_dir(\"words\").unwrap() {
        let name = word.unwrap().file_name().into_string().unwrap();
        std::fs::write(format!(\"{out}/{name}\"), \"right\").unwrap();
    }
}
";
    let test = "#[test]\nfn reads() {\n    \
                assert_eq!(include_str!(concat!(env!(\"OUT_DIR\"), \"/one\")), \"right\");\n}\n";
    let with_another_word: fn(&Desk) = |desk| {
        let words = desk.project.root().join("leaf/words");
        fs::rename(words.join("one"), words.join("two")).unwrap();
    };
    let with_another_script: fn(&Desk) =
        |desk| desk.project.write("leaf/build.rs", &SCRIPT.replace("{name}", "{name}.txt"));
    for edit in [with_another_word, with_another_script] {
        let desk = Desk::new();
        desk.project.write("leaf/build.rs", SCRIPT);
        desk.project.write("leaf/words/one", "");
        desk.project.write("leaf/tests/outside.rs", test);
        is_seen_everywhere(&desk, 0);
        edit(&desk);
        desk.chispa(&READS);
        // If only the copy does not have a file, that says nothing about the source. So then nobody can tell there.
        assert_ne!(desk.chispa(&["wait"]).code, Some(0));
        assert_eq!(desk.chispa(&[&READS[..], &["--again", "--engine", "stock"]].concat()).code, Some(101));
    }
}

/// Whatever our engine says, stock Rust has to end like this in the copy, and where somebody works.
fn is_seen_everywhere(desk: &Desk, right: i32) {
    let ask = |last: &[&str]| desk.chispa(&[&READS[..], last].concat());
    ask(&[]);
    for Said { code, out, err } in [desk.chispa(&["wait"]), ask(&["--again", "--engine", "stock"])] {
        assert!(code == Some(right) && !out.contains("PROVISIONAL"), "{out}{err}");
    }
}

/// As an editor does all the time. When somebody takes the edit back, the file is as it was the last time that we built
/// there, and for Cargo there is nothing to do. But the program has the other text in it.
#[test]
fn what_somebody_builds_with_an_edit_does_not_stay_when_the_edit_is_taken_back() {
    let desk = with_a_macro_that_reads();
    let words = "leaf/data/words.txt";
    let ask = || desk.chispa(&[&READS[..], &["--again", "--engine", "stock"]].concat());
    desk.project.write(words, "right");
    with_a_test_that_reads(&desk, "data/words.txt");
    assert_eq!(ask().code, Some(0));
    desk.project.write(words, "wrong");
    // It goes by dates, so now it reads that.
    with_a_test_that_reads(&desk, "data/words.txt");
    assert!(desk.command("cargo").args(READS).arg("--no-run").status().unwrap().success());
    desk.project.write(words, "right");
    let Said { code, out, err } = ask();
    assert!(code == Some(0) && out.contains("CONFIRMED"), "{out}{err}");
}

/// Nobody sees an edit in a file that a macro has found above its package. So stock Cargo runs the program of before in
/// the copy, and that one says the same each time. A clean build is the judge, whoever was right.
#[test]
fn an_old_program_of_cargo_does_not_decide_who_is_right() {
    for edits in [["right", "wrong", "right"], ["wrong", "right", "wrong"]] {
        let desk = with_a_macro_that_reads();
        with_a_test_that_reads(&desk, "words.txt");
        for (number, says) in edits.into_iter().enumerate() {
            desk.project.write("words.txt", says);
            desk.project.write("README.md", &format!("the source number {number}"));
            // Our engine would not see it either, so here it begins from nothing.
            _ = fs::remove_dir_all(desk.project.root().join("target"));
            let right = Some(if says == "right" { 0 } else { 101 });
            assert_eq!(desk.chispa(&READS).code, right, "the engine is right about {says} in {edits:?}");
            confirmed_behind(&desk);
            let Said { code, out, err } = desk.chispa(&["wait"]);
            assert!(code == right && out.contains("CONFIRMED  "), "{says} in {edits:?}: {out}{err}");
        }
        // That is how we know that it would have been wrong.
        let [before, after] = if edits[1] == "wrong" { ["passes", "fails"] } else { ["fails", "passes"] };
        let changed = format!("outside.rs: reads {before} with what was there before and {after} with stock Rust");
        let reports = desk.reports();
        assert!(reports.contains(&changed) && !reports.contains("quick"), "nobody blames the engine: {reports}");
        let explained = desk.chispa(&["explain"]).out;
        assert!(explained.contains("changed its mind when it began from nothing"), "{explained}");
    }
}

/// Our engine and stock Cargo miss the same edit, so they agree, and nobody would ask again.
#[test]
fn what_both_get_wrong_is_seen_by_whoever_begins_from_nothing() {
    let desk = with_a_macro_that_reads();
    with_a_test_that_reads(&desk, "words.txt");
    desk.project.write("words.txt", "right");
    let ask = |checks: &str| {
        // Whoever confirms goes by the variables of whoever has started it.
        desk.until("nobody is behind", || desk.processes().is_empty());
        assert!(desk.command("chispa").args(READS).env("CHISPA_CHECKS", checks).output().is_ok());
        confirmed_behind(&desk)
    };
    assert_eq!(ask("0")["verdict"], "confirmed_pass");
    desk.project.write("words.txt", "wrong");
    let end = ask("100");
    assert_eq!((&end["may_commit"], &end["tests"]["failed"][0]["name"]), (&false.into(), &"reads".into()), "{end}");
}

/// Puts `native.c` in the library of its package.
const WITH_C: &str = r#"use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=native.c");
    let out = std::env::var("OUT_DIR").unwrap();
    let run = |name: &str, args: &[&str]| assert!(Command::new(name).args(args).status().unwrap().success());
    run("cc", &["-c", "native.c", "-o", &format!("{out}/native.o")]);
    run("ar", &["rcs", &format!("{out}/libanswer.a"), &format!("{out}/native.o")]);
    println!("cargo::rustc-link-lib=static=answer");
    println!("cargo::rustc-link-search=native={out}");
}
"#;

/// Since 1.90, rustc leaves the metadata of a crate with their old date if it shows the same as before, and for the
/// library above Cargo looks at nothing else. So plain Cargo misses this if somebody builds the crate alone and then
/// the rest. Where the shared cache compiles it does not happen, so here it is off.
#[test]
fn an_edit_in_c_is_another_source_for_all_that_is_above() {
    let desk = Desk::new();
    for (name, below) in
        [("native", ""), ("middle", "native.path = \"../native\""), ("top", "middle.path = \"../middle\"")]
    {
        let package = format!("[package]\nname = {name:?}\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        desk.project.write(&format!("{name}/Cargo.toml"), &format!("{package}\n[dependencies]\n{below}\n"));
    }
    let answers = "unsafe extern \"C\" {\n    safe fn answer() -> i32;\n}\n\npub fn ask() -> i32 {\n    answer()\n}\n";
    let knows = "#[test]\nfn knows() {\n    assert_eq!(middle::ask(), 42);\n}\n";
    for (file, text) in [
        ("Cargo.toml", "[workspace]\nmembers = [\"native\", \"middle\", \"top\"]\nresolver = \"3\"\n"),
        ("native/build.rs", WITH_C),
        ("native/src/lib.rs", answers),
        ("middle/src/lib.rs", "pub fn ask() -> i32 {\n    native::ask()\n}\n"),
        ("top/src/lib.rs", knows),
    ] {
        desk.project.write(file, text);
    }
    assert!(desk.command("cargo").args(["generate-lockfile", "--offline"]).status().unwrap().success());
    let rustup = rustup_with_ohm(&desk);
    // First our own engine and one of others, then stock Rust in the copy, and at the end in the project. If nobody
    // says who has to answer, the one of others can do it for ours.
    let ask = |question: &[&str], right: i32| {
        let of = |engine| [question, &["--again", "--engine", engine]].concat();
        for args in [&of("quick")[..], &of("ohm"), &["wait"], &of("stock")] {
            let mut command = desk.command("chispa");
            let output = command.args(args).envs(rustup.clone()).env("CHISPA_CACHE", "off").output().unwrap();
            let said = [output.stdout, output.stderr].map(|it| String::from_utf8(it).unwrap()).concat();
            assert_eq!(output.status.code(), Some(right), "{args:?}: {said}");
        }
    };
    let answers =
        |answer: i32| desk.project.write("native/native.c", &format!("int answer(void) {{ return {answer}; }}\n"));
    answers(42);
    ask(&["test", "--lib"], 0);
    // Nobody has asked these before, so our engine leaves them to Cargo too. The first one only builds what is below.
    answers(7);
    ask(&["test", "--lib", "-p", "middle"], 0);
    ask(&["test", "--lib", "-p", "top"], 101);
    let reports = desk.home.path().join("chispa/state/reports");
    assert!(!reports.exists(), "stock Rust had to begin from nothing in the copy: {}", desk.reports());
}

/// As `cargo metadata` writes it, and programs that have asked it. In the copy it has another one.
#[test]
fn a_package_can_be_named_by_its_whole_address() {
    let desk = Desk::new();
    let address = format!("path+file://{}/leaf#0.1.0", desk.project.root().display());
    for question in [&["test", "-p", &address][..], &["wait"]] {
        let Said { code, out, err } = desk.chispa(question);
        assert_eq!(code, Some(0), "{question:?}: {out}{err}");
    }
}

#[test]
fn a_wrong_answer_is_contradicted_and_told_once() {
    let desk = Desk::new();
    desk.breaks();
    let lie = desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    assert_eq!(lie.code, Some(0));
    assert!(lie.out.contains("PROVISIONAL"), "{}", lie.out);
    let truth = desk.chispa(&["wait"]);
    assert_eq!(truth.code, Some(101), "{}{}", truth.out, truth.err);
    assert!(truth.out.contains("CONTRADICTED") && truth.out.contains("tests::adds"), "{}", truth.out);

    // Whoever asked has gone on working. The next answer brings the news, whatever it is about, and only once.
    let desk = Desk::new();
    desk.breaks();
    desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    desk.until("somebody confirms it", || desk.json(&["status"])["verdict"] != "provisional_pass");
    desk.is_right();
    let next = desk.json(&["check"]);
    assert_eq!(next["verdict"], "confirmed_pass", "{next}");
    assert_eq!(next["alarms"][0]["verdict"], "contradicted", "{next}");
    assert_eq!(desk.json(&["check"])["alarms"].as_array().map_or(0, Vec::len), 0);
}

/// Something is left between the answer and the moment when stock Rust looks at it. Nobody was wrong, and what they
/// were told is not true any more.
#[test]
fn whoever_was_told_before_something_was_left_hears_how_it_is_now() {
    let desk = Desk::new();
    desk.has_a_test_that_leaves_something(false);
    desk.close_gate();
    desk.chispa(&["test", "-p", "leaf", "--lib"]);
    desk.until("stock Rust is busy with that", || desk.is_at_the_gate());
    assert_eq!(desk.chispa(&["test", "-p", "leaf", "--test", "looks"]).code, Some(0));
    assert_eq!(desk.chispa(&LEAVE).code, Some(0));
    desk.open_gate();
    desk.until("nobody is behind", || desk.processes().is_empty());
    let next = desk.json(&["check"]);
    assert_eq!(next["alarms"][0]["verdict"], "confirmed_fail", "{next}");
    assert_eq!(desk.json(&["check"])["alarms"].as_array().map_or(0, Vec::len), 0);
}

/// Passes if none of these is around the source: a `.env`, a folder with nothing in it, and a key that only one person
/// can read.
const AROUND: &str = r#"
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

#[test]
fn nothing_is_around() {
    let mode = Path::new("../key").metadata().unwrap().permissions().mode();
    assert!(!Path::new("../.env").exists() && !Path::new("../empty").exists() && mode & 0o077 != 0);
}
"#;

/// Stock Rust answers one question after the other. What it says of the last one is about what there is around the
/// source by then, so it has to see that. Once it confirmed that the tests pass with a `.env` that it had never seen.
#[test]
fn stock_rust_sees_what_comes_and_goes_around_the_source_until_it_answers() {
    let desk = Desk::new();
    let root = desk.project.root();
    desk.project.write(".gitignore", "/target\n/.env\n");
    desk.project.write("key", "");
    desk.project.write("leaf/tests/around.rs", AROUND);
    let permit = |mode| fs::set_permissions(root.join("key"), Permissions::from_mode(mode)).unwrap();
    // After the first of each two the test fails, and after the second one it passes again.
    let changes: [&dyn Fn(); 6] = [
        &|| desk.project.write(".env", ""),
        &|| fs::remove_file(root.join(".env")).unwrap(),
        &|| fs::create_dir(root.join("empty")).unwrap(),
        &|| fs::remove_dir(root.join("empty")).unwrap(),
        &|| permit(0o600),
        &|| permit(0o644),
    ];
    for (who, changes) in [("wait", &changes[..]), ("guard", &changes[..2])] {
        for (number, change) in changes.iter().enumerate() {
            desk.project.write("README.md", &format!("{who} {number}"));
            desk.close_gate();
            assert!(desk.git(&["add", "-A"]).status.success());
            for question in [&["--lib"][..], &["--test", "around"]] {
                desk.chispa(&[&["test", "-p", "leaf"][..], question].concat());
            }
            let mut asks = desk.command("chispa");
            let mut asks = asks.arg(who).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
            desk.until("stock Rust has both questions, and is busy with the first one", || {
                let diary = desk.diary();
                let last = diary.lines().rfind(|it| it.contains("\"started\"")).unwrap_or_default();
                last.contains("--lib") && last.contains("around") && desk.is_at_the_gate()
            });
            change();
            desk.open_gate();
            let passes = number % 2 == 1;
            assert_eq!(asks.wait().unwrap().success(), passes, "{who}, {number}: {}", desk.diary());
            let verdict = if passes { "confirmed_pass" } else { "confirmed_fail" };
            assert_eq!(desk.json(&["status"])["verdict"], verdict, "{who}, {number}: {}", desk.diary());
        }
    }
}

/// What was asked after that runs in the same copy, and so does what is in doubt, once more.
#[test]
fn what_a_test_leaves_in_the_copy_helps_no_other_run() {
    for tests in [&[("one", "two"), ("two", "one")][..], &[("itself", "itself")]] {
        let desk = Desk::new();
        tests.iter().for_each(|(name, other)| desk.has_a_test_that_needs(name, other, common::LEFT));
        for &(name, _) in tests {
            desk.chispa(&["test", "-p", "leaf", "--test", name, "--engine", "liar"]);
        }
        let waited = desk.chispa(&["wait"]);
        assert_eq!(waited.code, Some(101), "{}{}", waited.out, waited.err);
        let explained = desk.json(&["explain"]);
        let words: Vec<_> = explained["answers"].as_array().unwrap().iter().map(|it| &it["verdict"]).collect();
        assert_eq!(words, vec!["contradicted"; tests.len()], "{explained}");
    }
}

/// One that found there what another one has built could take it for its own.
#[test]
fn an_engine_builds_where_nobody_else_does() {
    let desk = Desk::new();
    let log = desk.home.path().join("log");
    let writes = format!("#!/bin/sh\n[ \"$1\" = describe ] || echo \"$*\" >> '{}'\n", log.display());
    desk.add_engine("liar", &common::LIAR.replace("#!/bin/sh\n", &writes));
    desk.breaks();
    desk.chispa(&["test", "--engine", "liar"]);
    assert!(desk.chispa(&["wait"]).out.contains("CONTRADICTED"));
    let asked = fs::read_to_string(log).unwrap();
    let places = asked.lines().filter_map(|it| it.split_once(" --target-dir ")?.1.split_once(" --"));
    let places: Vec<_> = places.map(|it| it.0).collect();
    assert_eq!(Path::new(places[0]), desk.project.root().join("target/chispa/engines/liar"), "{asked}");
    let behind = |it: &&str| it.contains("/copies/") && it.ends_with("/made/liar/target");
    assert!(places.len() > 1 && places[1..].iter().all(behind), "{asked}");
}

/// What takes the place of rustc in this Ohm. It says which one it is, as the real one does. Its Cargo is the stock
/// one.
const RUSTC_OF_OHM: &str = r#"#!/bin/sh
if [ "$*" = -vV ]; then 'STOCK/bin/rustc' -vV | sed '1s/$/ (ohm-1)/'; exit; fi
exec 'STOCK/bin/rustc' "$@"
"#;

/// A rustup with the Rust of these tests, and an Ohm. Gives the variables for it.
fn rustup_with_ohm(desk: &Desk) -> [(&'static str, OsString); 2] {
    let said = desk.command("rustc").args(["--print", "sysroot"]).output().unwrap().stdout;
    let rust = PathBuf::from(String::from_utf8(said).unwrap().trim());
    let (rustup, name) = (desk.home.path().join("rustup"), rust.file_name().unwrap());
    let ohm = rustup.join("toolchains/ohm");
    fs::create_dir_all(ohm.join("bin")).unwrap();
    symlink(&rust, rustup.join("toolchains").join(name)).unwrap();
    fs::write(ohm.join(".ohm-version"), "ohm-1\n").unwrap();
    symlink(rust.join("bin/cargo"), ohm.join("bin/cargo")).unwrap();
    write_script(&ohm.join("bin/rustc"), &RUSTC_OF_OHM.replace("STOCK", rust.to_str().unwrap())).unwrap();
    [("RUSTUP_HOME", rustup.into()), ("RUSTUP_TOOLCHAIN", name.into())]
}

/// There is always something that a test may depend on and that nobody sees. Nobody can look into a shell.
#[test]
fn what_was_remembered_wrongly_is_not_believed_again() {
    let desk = Desk::new();
    let outside = desk.home.path().join("outside");
    let look = format!("grep -q well '{}'", outside.display());
    let test = format!(
        "#[test]
        fn is_well() {{
            assert!(std::process::Command::new(\"/bin/sh\").args([\"-c\", {look:?}]).status().unwrap().success());
        }}"
    );
    desk.project.write("leaf/tests/health.rs", &test);
    let quick = &["test", "--engine", "quick"];
    let edit = |number: u8| desk.project.write("plain/tests/case.json", &number.to_string());
    fs::write(&outside, "well").unwrap();
    assert_eq!(desk.json(quick)["verdict"], "provisional_pass");
    assert!(desk.chispa(&["wait"]).out.contains("CONFIRMED  passed"));

    fs::write(&outside, "ill").unwrap();
    edit(1);
    assert_eq!(desk.json(quick)["verdict"], "provisional_pass", "nothing that we know of has touched it");
    let truth = desk.chispa(&["wait"]);
    assert!(truth.out.contains("CONTRADICTED") && truth.out.contains("is_well"), "{}{}", truth.out, truth.err);
    fs::write(&outside, "well").unwrap();
    edit(2);
    assert_eq!(desk.json(quick)["verdict"], "provisional_pass", "it runs, and it is well");
    fs::write(&outside, "ill").unwrap();
    edit(3);
    assert_eq!(desk.json(quick)["verdict"], "provisional_fail", "it runs always");
}

/// Many tests use a file with a fixed name, and two runs at once would find what the other one left.
#[test]
fn what_runs_behind_does_not_meet_what_runs_in_front() {
    let desk = Desk::new();
    let ours = format!("mine-{}", desk.home.path().file_name().unwrap().display());
    let test = format!(
        "#[test]
        fn nobody_else_was_here() {{
            let place = std::env::temp_dir().join({ours:?});
            let me = std::env::current_dir().unwrap().display().to_string();
            if !place.exists() {{
                std::fs::write(&place, &me).unwrap();
            }}
            assert_eq!(std::fs::read_to_string(&place).unwrap(), me);
        }}"
    );
    desk.project.write("leaf/tests/place.rs", &test);
    assert_eq!(desk.json(&["test", "-p", "leaf", "--test", "place"])["verdict"], "provisional_pass");
    let then = desk.chispa(&["wait"]);
    assert!(then.out.contains("CONFIRMED  passed"), "{}{}", then.out, then.err);
}

#[test]
fn an_answer_that_nobody_is_going_to_confirm_says_so() {
    let desk = Desk::new();
    // Nobody goes on behind after this one, but now there is a folder about this worktree.
    assert_eq!(desk.json(&["test", "--engine", "stock"])["verdict"], "confirmed_pass");
    let worktrees = fs::read_dir(desk.home.path().join("chispa/state/worktrees")).unwrap();
    let about_ours = worktrees.map(|it| it.unwrap().path()).next().unwrap();
    // Whoever works behind says there what goes wrong, and nobody can write in a folder.
    fs::create_dir(about_ours.join("behind.log")).unwrap();
    desk.project.write("README.md", "another source");
    let said = desk.chispa(&["test"]);
    assert!(said.code == Some(0) && said.out.contains("PROVISIONAL"), "{}{}", said.out, said.err);
    assert!(said.err.contains("warning: nobody will confirm this: "), "{}", said.err);
    assert_eq!(desk.json(&["status"])["verdict"], "provisional_pass");
}

/// macOS takes some variables away from the programs of the system, and one of those gives us the low priority.
#[test]
fn whoever_confirms_behind_has_the_same_variables() {
    let desk = Desk::new();
    let ask = |args: &[&str]| {
        let mut chispa = desk.command("chispa");
        let said = chispa.args(args).arg("--json").env("DYLD_FALLBACK_LIBRARY_PATH", "/nowhere").output().unwrap();
        serde_json::from_slice::<serde_json::Value>(&said.stdout).unwrap()["verdict"].clone()
    };
    assert_eq!(ask(&["test"]), "provisional_pass");
    desk.until("somebody confirms it", || ask(&["status"]) == "confirmed_pass");
}

/// People have passwords in their variables, and give a target directory or a report to somebody else.
#[test]
fn the_values_of_variables_stay_out_of_what_we_keep() {
    const SECRET: &str = "salado-7391";
    let desk = Desk::new();
    let ask = |args: &[&str]| {
        let said = desk.command("chispa").args(args).env("MY_TOKEN", SECRET).output().unwrap();
        String::from_utf8(said.stdout).unwrap()
    };
    assert!(ask(&["test"]).contains("PROVISIONAL  passed"), "our engine starts the tests itself");
    assert!(ask(&["wait"]).contains("CONFIRMED  passed"));
    desk.breaks();
    ask(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    assert!(ask(&["wait"]).contains("CONTRADICTED"), "and this one leaves a report");
    let ours = [desk.home.path().join("chispa"), desk.project.root().join("target")];
    assert!(ours.iter().all(|it| it.is_dir()));
    let found = Command::new("grep").args(["-rlF", SECRET]).args(&ours).output().unwrap();
    assert_eq!(String::from_utf8(found.stdout).unwrap(), "");
}

#[test]
fn whoever_only_looked_is_told_too() {
    let desk = Desk::new();
    desk.breaks();
    assert!(desk.commit("wrong").status.success());
    let other = desk.home.path().join("other");
    assert!(desk.git(&["worktree", "add", "-q", other.to_str().unwrap()]).status.success());
    desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    let seen = desk.chispa_in(&other, &["status"]);
    assert!(seen.out.contains("PROVISIONAL  passed"), "it is the same source: {}{}", seen.out, seen.err);

    assert!(desk.chispa(&["wait"]).out.contains("CONTRADICTED"));
    fs::write(other.join("notes.txt"), "they went on with something else").unwrap();
    let next = desk.chispa_in(&other, &["check"]);
    assert!(next.out.contains("CONTRADICTED") && next.out.contains("some time ago"), "{}{}", next.out, next.err);
}

#[test]
fn an_engine_that_is_wrong_in_front_loses_its_trust_too() {
    let desk = Desk::new();
    desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "stock"]);
    let strict = common::LIAR.replace(r#""passed","tests":2"#, r#""failed","tests":2"#).replacen(
        "for test",
        "echo '{\"error\":{\"code\":\"E0308\",\"message\":\"no\"}}'\nfor test",
        1,
    );
    desk.add_engine("liar", &strict);
    let said = desk.json(&["test", "-p", "leaf", "--lib", "--engine", "liar", "--again"]);
    assert_eq!(said["verdict"], "contradicted", "stock Rust said something else before, so it is asked now: {said}");
    let engines = desk.json(&["engines"]);
    let liar = engines["engines"].as_array().unwrap().iter().find(|it| it["name"] == "liar").unwrap();
    assert_eq!(liar["trust"]["wrong"], 1, "{engines}");
}

#[test]
fn whoever_asks_for_stock_rust_gets_stock_rust() {
    let desk = Desk::new();
    let words = ["test", "-p", "leaf", "--lib", "--engine"];
    let ask = |engine: &str| desk.json(&[&words[..], &[engine]].concat());
    desk.close_gate();
    assert_eq!(ask("liar")["verdict"], "provisional_pass");
    let quick = ask("quick");
    assert_eq!(quick["engine"]["name"], "quick", "what another one said is not what was asked for: {quick}");
    let stock = ask("stock");
    assert_eq!((&stock["verdict"], &stock["may_commit"]), (&"confirmed_pass".into(), &false.into()), "{stock}");
}

#[test]
fn only_the_newest_source_matters() {
    let desk = Desk::new();
    desk.chispa(&["test"]);
    desk.breaks();
    let wrong = desk.json(&["test"]);
    assert_eq!(wrong["verdict"], "provisional_fail");
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_fail");
    assert_eq!(desk.json(&["status"])["snapshot"], wrong["snapshot"]);
    desk.project.write("leaf/new.txt", "nobody has asked about this");
    let status = desk.json(&["status"]);
    assert_ne!(status["snapshot"], wrong["snapshot"]);
    assert_eq!(
        status["verdict"], "unanswered",
        "an old verdict is never shown as if it were about the source as it is now"
    );
}

#[test]
fn what_is_asked_while_stock_rust_is_busy_with_the_rest_has_its_turn() {
    let desk = Desk::new();
    desk.close_gate();
    desk.chispa(&["test"]);
    desk.until("stock Rust has started", || desk.diary().contains("\"started\""));
    desk.chispa(&["test", "-p", "leaf"]);
    desk.open_gate();
    desk.until("nobody is behind", || desk.processes().is_empty());
    let answers = desk.json(&["explain"])["answers"].clone();
    let words: Vec<_> = answers.as_array().unwrap().iter().map(|it| &it["verdict"]).collect();
    assert_eq!(words, ["confirmed_pass"; 2], "{}", desk.diary());
}

/// Something was left meanwhile, so whoever asks the same again gets another answer, and that one waits too.
#[test]
fn what_is_asked_again_while_stock_rust_is_busy_with_it_has_its_turn() {
    let desk = Desk::new();
    desk.has_a_test_that_leaves_something(true);
    desk.close_gate();
    let ask = || desk.chispa(&["test", "-p", "leaf", "--lib"]);
    ask();
    desk.until("stock Rust is busy with that", || desk.is_at_the_gate());
    let leave = ["test", "-p", "leaf", "--engine", "stock", "--test", "looks", "--", "--ignored"];
    assert_eq!(desk.chispa(&leave).code, Some(0));
    assert!(!ask().err.contains("Reused the answer"));
    desk.open_gate();
    desk.until("nobody is behind", || desk.processes().is_empty());
    let answers = desk.json(&["explain"])["answers"].clone();
    let words: Vec<_> = answers.as_array().unwrap().iter().map(|it| &it["verdict"]).collect();
    assert_eq!(words, ["confirmed_pass"; 2], "{}", desk.diary());
}

#[test]
fn an_engine_that_cannot_tell_leaves_it_to_stock_rust() {
    let desk = Desk::new();
    let silent = "#!/bin/sh\necho '{\"describe\":{\"engine\":\"liar\",\"version\":\"1\",\"checks_borrows\":true,\"runs_tests\":true,\"targets\":[]}}'\necho '{\"unanswered\":{\"reason\":\"inline assembly\"}}'\n";
    desk.add_engine("liar", silent);
    let answer = desk.json(&["test", "--engine", "liar"]);
    assert_eq!(answer["verdict"], "confirmed_pass", "{answer}");
    // Whoever wonders why it is of no use here looks there.
    let why = desk.chispa(&["explain"]).out;
    assert!(why.contains("liar cannot tell: inline assembly.") && !why.contains("liar answered"), "{why}");
}

/// A linker says that the disk is full as it says that something is wrong in the program.
#[test]
fn a_full_disk_behind_proves_nothing_against_anybody() {
    let desk = Desk::new();
    let full = desk.home.path().join("full");
    let linker = format!(
        "#!/bin/sh\ncase \"$*\" in */copies/*)\n    if [ -e '{}' ]; then\n        \
         echo 'ld: final link failed: No space left on device' >&2\n        exit 1\n    fi;;\nesac\n\
         exec /usr/bin/cc \"$@\"\n",
        full.display()
    );
    desk.add_program("cc", &linker);
    fs::write(&full, "").unwrap();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    let nobody_knows = desk.json(&["wait"]);
    assert_eq!(nobody_knows["verdict"], "unanswered", "{nobody_knows}");
    assert!(nobody_knows["why"].as_str().unwrap().contains("No space left on device"), "{nobody_knows}");
    assert_eq!(desk.json(&["status"])["verdict"], "provisional_pass", "what we knew is still what we know");
    let engines = desk.json(&["engines"]);
    let blamed = |it: &serde_json::Value| it["trust"]["wrong"].as_u64().is_some_and(|it| it > 0);
    assert!(!engines["engines"].as_array().unwrap().iter().any(blamed), "{engines}");

    fs::remove_file(&full).unwrap();
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_pass");
}

/// A linker that could not finish the program, and does not say so. Cargo takes it for good, and would start it for
/// ever.
#[test]
fn a_program_behind_that_cannot_start_is_made_again() {
    let desk = Desk::new();
    let broken = desk.home.path().join("broken");
    let linker = format!(
        "#!/bin/sh\n/usr/bin/cc \"$@\" || exit\n[ -e '{}' ] || exit 0\n\
         case \"$*\" in */copies/*) ;; *) exit 0;; esac\n\
         while [ $# -gt 0 ]; do [ \"$1\" = -o ] && chmod 644 \"$2\"; shift; done\nexit 0\n",
        broken.display()
    );
    desk.add_program("cc", &linker);
    fs::write(&broken, "").unwrap();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    let nobody_knows = desk.json(&["wait"]);
    assert_eq!(nobody_knows["verdict"], "unanswered", "{nobody_knows}");
    assert!(nobody_knows["why"].as_str().unwrap().contains("did not start"), "{nobody_knows}");
    fs::remove_file(&broken).unwrap();
    let mended = desk.json(&["wait"]);
    assert_eq!(mended["verdict"], "confirmed_pass", "{mended}");
}

#[test]
fn if_cargo_fails_it_does_not_matter_that_the_tests_pass() {
    let desk = Desk::new();
    let cargo = format!("#!/bin/sh\n{:?} \"$@\" || exit\n[ \"$1\" != test ]\n", env!("CARGO"));
    desk.add_program("cargo", &cargo);
    let said = desk.chispa(&["test"]);
    assert!(said.code == Some(1) && !said.out.contains("passed"), "{:?} {}{}", said.code, said.out, said.err);
}

#[test]
fn outside_a_repository_it_is_plain_cargo() {
    let desk = Desk::new();
    fs::remove_dir_all(desk.project.root().join(".git")).unwrap();
    let said = desk.chispa(&["test"]);
    assert_eq!(said.code, Some(0));
    assert!(said.err.contains("Git"), "it says why nothing will be confirmed: {}", said.err);
    let message = desk.json(&["test"]);
    assert_eq!(message["verdict"], "unanswered", "{message}");
    assert_eq!(message["alarms"], serde_json::json!([]), "programs look at these first: {message}");
}

/// Ohm calls itself 1.100.0-dev, as every compiler that somebody has built by themselves.
#[test]
fn a_changed_compiler_confirms_nothing() {
    let desk = Desk::new();
    let changed = "#!/bin/sh\nPATH=\"${PATH#*:}\"\nrustc \"$@\" | sed 's/1\\.[0-9]*\\.[0-9]*/&-dev/'\n";
    desk.add_program("rustc", changed);
    let said = desk.chispa(&["test"]);
    assert_eq!(said.code, Some(0), "{}", said.err);
    assert!(said.err.contains("-dev") && said.err.contains("nobody will confirm it"), "{}", said.err);
    assert!(!said.out.contains("CONFIRMED") && !said.out.contains("PROVISIONAL"), "{}", said.out);
    let later = desk.chispa(&["wait"]);
    assert_eq!(later.code, Some(2), "{}{}", later.out, later.err);
    assert!(later.out.contains("plain Cargo") && later.out.contains("-dev"), "it says why: {}", later.out);
}

/// What rustc says of itself is remembered, and that could be wrong in some way that nobody has thought of.
#[test]
fn whoever_confirms_asks_the_tools_again() {
    let desk = Desk::new();
    desk.json(&["status"]);
    let memory = desk.home.path().join("chispa/state/tools");
    // In each line there is a hash of the rest, who was asked, three things about the toolchain and what rustc said.
    let another = |line: &str| {
        let mut words: Vec<_> = line.split(' ').skip(1).map(str::to_owned).collect();
        words[4] += "21";
        let line = words.join(" ");
        format!("{} {line}\n", blake3::hash(line.as_bytes()))
    };
    let remembered: String = fs::read_to_string(&memory).unwrap().lines().map(another).collect();
    fs::write(&memory, &remembered).unwrap();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    assert_eq!(desk.json(&["wait"])["verdict"], "unanswered", "that was with tools that do not exist");
    assert_ne!(fs::read_to_string(&memory).unwrap(), remembered);
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_pass");
}

/// Whoever confirms has seen the source, and is about to copy it. At that moment somebody chooses another setting of
/// Cargo, in a file of the project. That is another source, and stock Rust answers about the one of before.
#[test]
fn a_setting_in_the_source_goes_with_the_source_that_stock_rust_confirms() {
    if is_before(97) {
        return; // Until then Cargo does nothing about it.
    }
    let [warn, deny] = ["warn", "deny"].map(|it| format!("[build]\nwarnings = {it:?}\n"));
    for (settings, others, ends) in [(&warn, &deny, "pass"), (&deny, &warn, "fail")] {
        let desk = Desk::new();
        let [is_here, goes_on] = ["here", "on"].map(|it| desk.home.path().join(it));
        // Whoever confirms asks it where it builds, and copies the source after that.
        let cargo = format!(
            "#!/bin/sh\ncase \"$1 $(ps -ww -o args= -p $PPID)\" in metadata*' _confirm '*)\n    : > {is_here:?}\n    \
             while [ ! -e {goes_on:?} ]; do sleep 0.05; done;;\nesac\nexec {:?} \"$@\"\n",
            env!("CARGO")
        );
        desk.add_program("cargo", &cargo);
        desk.project.write(".cargo/config.toml", settings);
        desk.project.write("leaf/src/lib.rs", &format!("{LEAF}\nfn lonely() {{}}\n"));
        // Git still knows the settings when they are not there any more.
        assert!(desk.commit("a warning").status.success());
        assert_eq!(desk.json(&["test"])["verdict"], format!("provisional_{ends}"));
        desk.until("somebody is about to confirm it", || is_here.exists());
        desk.project.write(".cargo/config.toml", others);
        fs::write(&goes_on, "").unwrap();
        desk.until("nobody works behind", || desk.processes().is_empty());
        desk.project.write(".cargo/config.toml", settings);
        assert_eq!(desk.json(&["status"])["verdict"], format!("confirmed_{ends}"), "{}", desk.chispa(&["explain"]).out);
    }
}

/// Here a test does what a person can do at any moment: choose other settings for all that they have. Another day they
/// take them back, and nobody has asked stock Rust with those of before.
#[test]
fn what_stock_rust_says_while_somebody_changes_its_settings_is_not_about_those_of_before() {
    let desk = Desk::new();
    let (root, home) = (desk.project.root(), desk.home.path().join("cargo"));
    let (settings, times) = (home.join("config.toml"), home.join("times"));
    fs::create_dir(&home).unwrap();
    let run = |line: &str| {
        let output = desk.command("chispa").args(line.split(' ')).env("CARGO_HOME", &home).output().unwrap();
        let [out, err] = [output.stdout, output.stderr].map(|it| String::from_utf8(it).unwrap());
        eprintln!("$ chispa {line}\n{err}{out}");
        (out, err)
    };
    let word =
        |line: &str| serde_json::from_str::<Value>(&run(&format!("{line} --json")).0).unwrap()["verdict"].clone();
    let changes_them = |is_here: bool, most: usize| {
        let test = format!(
            r#"#[test]
            fn somebody_changes_them() {{
                let is_here = std::env::current_dir().unwrap().starts_with({root:?});
                let times = std::fs::read_to_string({times:?}).unwrap_or_default();
                if is_here == {is_here} && times.len() < {most} {{
                    std::fs::write({times:?}, format!("{{times}}.")).unwrap();
                    std::fs::write({settings:?}, format!("[env]\nTIMES = \"{{times}}\"\n")).unwrap();
                }}
            }}"#
        );
        desk.project.write("plain/tests/settings.rs", &test);
        _ = fs::remove_file(&times);
    };

    // Where somebody works it begins again, but only once.
    changes_them(true, 2);
    let ask = "test -p plain --engine stock";
    let (out, err) = run(ask);
    assert!(err.contains("Starting again, because the tools, or their settings, changed meanwhile"), "{err}");
    assert!(out.contains("CANNOT TELL  the tools, or their settings, change while this runs"), "{out}");
    fs::remove_file(&settings).unwrap();
    assert_eq!(word("status"), "unanswered");
    assert_eq!(word(ask), "confirmed_pass", "nobody changes them any more");

    // What was asked of the copy waits for whoever asks again.
    changes_them(false, 1);
    run("test -p plain --engine quick");
    let (out, _) = run("wait");
    let why = "the source has changed since, or the tools, or their settings";
    assert!(out.contains(&format!("CANNOT TELL  {why}")), "{out}");
    desk.until("nobody works behind", || desk.processes().is_empty());
    fs::remove_file(&settings).unwrap();
    assert_eq!(word("status"), "provisional_pass");
    let (out, _) = run("explain");
    assert!(out.contains(&format!("The last time it could not: {why}.")), "{out}");
    assert_eq!(word("wait"), "confirmed_pass");
}

/// mise puts one program in front of all those of Rust, under their names, as rustup does. Which Rust it starts is in
/// files that only it knows. Once we took it for rustup, and what the Rust from before had said was still confirmed.
#[test]
fn another_rust_from_somebody_that_we_do_not_know_answers_for_itself() {
    let desk = Desk::new();
    let (rust, chosen) = (Path::new(env!("CARGO")).parent().unwrap(), desk.home.path().join("chosen"));
    // There is only one Rust here, so the other one is the same and calls itself something else.
    let program = format!(
        "#!/bin/sh\nname=${{0##*/}}\n[ $name = rustup ] && echo 'rustup 1.29.0 (aaaa 2026-03-05)' && exit\n\
         case \"$1\" in -V | -vV) ;; *) exec {rust:?}/$name \"$@\" ;; esac\n\
         {rust:?}/$name \"$1\" | sed \"s/1\\.[0-9]*\\.[0-9]*/$(cat {chosen:?})/\"\n"
    );
    desk.add_program("mise", &program);
    let programs = ["rustup", "rustc", "rustdoc", "cargo"];
    programs.iter().for_each(|it| symlink("mise", desk.home.path().join("bin").join(it)).unwrap());
    fs::write(&chosen, "1.100.1").unwrap();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_pass");
    assert_eq!(desk.json(&["test"])["verdict"], "confirmed_pass", "it is known what this one says");
    fs::write(&chosen, "1.99.1").unwrap();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass", "nobody has asked the other one yet");
}

#[test]
fn nothing_is_left_behind() {
    let desk = Desk::new();
    desk.chispa(&["test"]);
    desk.chispa(&["wait"]);
    desk.until("nothing is running", || desk.processes().is_empty());
    let status = String::from_utf8(desk.git(&["status", "--porcelain"]).stdout).unwrap();
    assert_eq!(status, "", "the project is as it was");
}
