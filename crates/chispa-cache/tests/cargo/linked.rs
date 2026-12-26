//! Programs, tests and build scripts from another worktree, wherever we can describe the linker.
//!
//! The workspace of the other tests has a macro of its own, and only an Apple Mac can see what those look at. This one
//! has none.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::resume::{last, wait_for_sessions};
use crate::desk::{Desk, Worktree, files, is_before};

const PLAIN: &[(&str, &str)] = &[
    ("Cargo.toml", "[workspace]\nmembers = ['leaf', 'generated', 'plain']\nresolver = '2'\n"),
    (
        "plain/Cargo.toml",
        "[package]\nname = 'plain'\nversion = '0.1.0'\nedition = '2021'\n\n[dependencies]\n\
         leaf = { path = '../leaf' }\ngenerated = { path = '../generated' }\n",
    ),
    (
        "plain/src/main.rs",
        "fn main() {\n    println!(\"{} {:?} {}\", leaf::add(1, 2), generated::TABLE, leaf::this_file());\n}\n",
    ),
    ("plain/tests/adds.rs", "#[test]\nfn it_adds() {\n    assert_eq!(leaf::add(1, 1), 2);\n}\n"),
];

/// Until 1.100 only the compiler knows which libraries a program is linked with, and we have to watch it to hear that.
pub fn shares_programs() -> bool {
    cfg!(all(target_os = "macos", target_arch = "aarch64")) || (cfg!(target_os = "linux") && !is_before(100))
}

/// What the linker made in a worktree: its name without the directory, and what is in it.
fn linked(worktree: &Worktree) -> Vec<(PathBuf, Vec<u8>)> {
    let target = worktree.path.join("target");
    let of = |path: PathBuf| (path.strip_prefix(&target).unwrap().to_owned(), fs::read(&path).unwrap());
    let mut linked: Vec<_> = files(target.clone()).into_iter().map(of).collect();
    linked.retain(|(_, content)| content.starts_with(b"\x7fELF") && content[16] != 1);
    linked.sort();
    linked
}

/// On a Mac, the rustc of before 1.83 has whatever is called `strip` take the symbols away. That of GNU does not sign
/// what it leaves, so nothing of that starts. Whoever finds out and changes their `PATH` cannot get the same again.
#[test]
fn what_another_strip_has_spoiled_is_for_nobody_else() {
    // It changes a byte that means nothing, after the name of the first segment.
    const STRIP: &str = "#!/bin/sh\nfor last; do :; done\n\
        printf x | dd of=\"$last\" bs=1 seek=55 conv=notrunc 2> /dev/null\n";
    let desk = Desk::new();
    let strip = desk.program("gnu/strip", STRIP);
    let build = |name: &str, first: Option<&Path>| {
        let worktree = desk.worktree(name);
        let mut cargo = worktree.cargo("build -p tool");
        let path = std::env::var_os("PATH").unwrap();
        let path = first.map(Path::to_owned).into_iter().chain(std::env::split_paths(&path));
        cargo.env("PATH", std::env::join_paths(path).unwrap()).env("CARGO_PROFILE_DEV_STRIP", "symbols");
        let built = worktree.run(cargo);
        (built, worktree)
    };
    let is_spoiled = cfg!(all(target_os = "macos", target_arch = "aarch64")) && is_before(83);
    assert_eq!(build("one", strip.parent()).0.success, !is_spoiled);
    let (built, two) = build("two", None);
    assert!(built.success, "{}", built.said);
    two.output("tool");
}

#[test]
fn programs_tests_and_scripts_come_from_another_worktree() {
    let desk = Desk::with(PLAIN);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    assert!(one.build("test --no-run").has("adds"));
    one.build("build");
    let (tests, programs) = (two.build("test --no-run"), two.build("build"));
    for name in ["adds", "plain", "build_script_build"] {
        assert_eq!(tests.has(name) || programs.has(name), !shares_programs(), "{name}: {tests:?} {programs:?}");
    }
    assert_eq!(two.output("plain"), "3 [1, 2] leaf/src/lib.rs\n");
    if cfg!(target_os = "linux") && !shares_programs() {
        let why =
            "this Cargo keeps all the libraries of a profile together, and we cannot see here which ones it opens";
        for name in ["adds", "plain", "build_script_build"] {
            assert_eq!(last(&desk, name).unshared.as_deref(), Some(why), "so says the journal of {name}");
        }
    }
}

/// rustc writes a dot where the worktree would be, and for a debugger that is the directory where it was started. On a
/// Mac the lines are in the objects, and the program says where each one is and when it was made.
#[cfg(target_os = "macos")]
#[test]
fn a_debugger_shows_the_sources_of_the_worktree_where_it_starts() {
    let desk = Desk::with(PLAIN);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    one.build("build -p plain");
    let built = two.build("build -p plain");
    assert_eq!(built.has("plain"), !shares_programs(), "{built:?}");
    // The lines are the same and one says something else, so whoever shows it has opened the file of this worktree.
    two.edit("leaf/src/lib.rs", "overflow in leaf", "overflow in the second one");
    let shown = |start: &Path, more: &[&str]| {
        let mut debugger = Command::new("lldb");
        debugger.args(["--no-lldbinit", "--batch"]).args(more).args(["-o", "source list -n leaf::add"]);
        let output = debugger.arg(two.path.join("target/debug/plain")).current_dir(start).output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr)
    };
    let here = shown(&two.path, &[]);
    assert!(here.contains("overflow in the second one"), "{here}");
    // What `docs/supported.md` says for any other directory.
    let map = format!("settings set target.source-map . \"{}\"", two.path.display());
    let elsewhere = shown(Path::new("/"), &["-o", &map]);
    assert!(elsewhere.contains("overflow in the second one"), "{elsewhere}");
}

/// What can debug here, if anything. A Mac that is not in developer mode asks for a password before it lets anybody.
fn debugger() -> Option<&'static str> {
    let said =
        |program: &str, word: &str| Command::new(program).arg(word).output().ok().filter(|it| it.status.success());
    if cfg!(target_os = "macos") {
        let mode = said("/usr/sbin/DevToolsSecurity", "-status")?;
        return String::from_utf8_lossy(&mode.stdout).contains("enabled").then_some("lldb");
    }
    ["lldb", "lldb-20", "lldb-19", "lldb-18", "lldb-17"].into_iter().find(|it| said(it, "--version").is_some())
}

/// Lines, steps, traces and variables, in a program that nobody has compiled in this worktree.
#[test]
fn a_debugger_stops_steps_and_names_things_in_a_program_from_another_worktree() {
    let Some(debugger) = debugger() else { return eprintln!("nothing here can debug") };
    let desk = Desk::with(PLAIN);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    one.build("build -p plain");
    assert_eq!(two.build("build -p plain").has("plain"), !shares_programs());
    let commands =
        ["breakpoint set --file lib.rs --line 5", "run", "bt", "frame variable", "next", "finish", "continue"];
    let mut session = Command::new(debugger);
    session.args(["--no-lldbinit", "--batch"]).args(commands.iter().flat_map(|it| ["-o", it]));
    let output = session.arg("target/debug/plain").current_dir(&two.path).output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    // Each one after the one before: where it stops, who called, with what, one step, back in the caller, and its end.
    let expected = ["lib.rs:5", "main.rs:2", "a = 1", "b = 2", "lib.rs:6", "main.rs:2", "3 [1, 2] leaf/src/lib.rs"];
    let mut rest = &*said;
    for it in expected {
        rest = rest.split_once(it).unwrap_or_else(|| panic!("{it} is not there, or too soon: {said}")).1;
    }
}

/// What the compiler remembers of a program is kept too, once we know what links it.
#[test]
fn the_first_edit_of_a_program_starts_from_another_worktree() {
    if !shares_programs() {
        return;
    }
    let desk = Desk::with(PLAIN);
    let build = |worktree: &Worktree| {
        let built = worktree.run(worktree.cargo("build -p plain").env("CHISPA_SESSION_COST", "0"));
        assert!(built.success, "{}", built.said);
        built.compiled
    };
    build(&desk.worktree("one"));
    // Those of two libraries, the program and the build script.
    wait_for_sessions(&desk, 2, 2);
    let two = desk.worktree("two");
    assert!(!build(&two).has("plain"));
    two.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    assert!(build(&two).has("plain"));
    assert!(last(&desk, "plain").resumed);
    assert_eq!(two.output("plain"), "43 [1, 2] leaf/src/lib.rs\n");
}

/// The strictest level of `docs/architecture/correctness.md`. On a Mac each link gives the program another name.
#[test]
fn what_comes_from_another_worktree_is_what_the_compiler_makes_here() {
    if !cfg!(target_os = "linux") {
        return;
    }
    for args in ["test --no-run", "test --no-run --release"] {
        let desk = Desk::with(PLAIN);
        let (one, two) = (desk.worktree("one"), desk.worktree("a-longer-name"));
        one.build(args);
        two.build(args);
        let shared = linked(&two);
        assert!(shared.len() >= 3, "{shared:?}");
        fs::remove_dir_all(two.path.join("target")).unwrap();
        fs::create_dir(desk.path("empty")).unwrap();
        let built = two.run(two.cargo(args).env("CHISPA_CACHE_DIR", desk.path("empty")));
        assert!(built.success && built.compiled.has("adds"), "{}", built.said);
        let here = linked(&two);
        let names = |all: &[(PathBuf, Vec<u8>)]| all.iter().map(|it| it.0.clone()).collect::<Vec<_>>();
        assert_eq!(names(&shared), names(&here));
        let others: Vec<_> = shared.iter().zip(&here).filter(|(a, b)| a != b).map(|(a, _)| &a.0).collect();
        assert!(others.is_empty(), "with {args} these are not the same: {others:?}");
    }
}

/// What it says ends in the program.
#[test]
fn a_variable_of_the_linker_makes_another_program() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let desk = Desk::with(PLAIN);
    let build = |name: &str| {
        let worktree = desk.worktree(name);
        let built = worktree.run(worktree.cargo("build").env("LD_RUN_PATH", format!("/opt/{name}")));
        assert!(built.success && built.compiled.has("plain"), "{}", built.said);
    };
    build("one");
    build("two");
}

/// `libgcc_s.so` names another library without saying where, and the linker looks for that one here first.
#[test]
fn a_library_where_the_linker_runs_makes_another_program() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let desk = Desk::with(PLAIN);
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    one.build("build");
    fs::write(two.path.join("libother.a"), "!<arch>\n").unwrap();
    assert!(two.build("build").has("plain"));
}

/// Has the program use a library in C that is in a folder outside, and returns whether that is good for another
/// worktree.
fn is_shared_with(options: impl Fn(&Desk) -> Vec<String>) -> bool {
    let desk = Desk::with(PLAIN);
    let compile = |folder: &str, name: &str, code: &str, options: &[String]| {
        fs::create_dir_all(desk.path(folder)).unwrap();
        let source = desk.path(folder).join(format!("{name}.c"));
        fs::write(&source, code).unwrap();
        let library = desk.path(folder).join(format!("lib{name}.so"));
        let mut cc = Command::new("cc");
        cc.args(["-shared", "-fPIC", "-Wl,--no-as-needed", "-o"]).arg(library).arg(source).args(options);
        assert!(cc.status().unwrap().success());
    };
    compile("behind", "behind", "int behind(void) { return 0; }\n", &[]);
    compile("given", "given", "int given(void) { return 0; }\n", &options(&desk));
    let script = format!(
        "fn main() {{\n    println!(\"cargo:rustc-link-search=native={}\");\n    \
         println!(\"cargo:rustc-link-lib=dylib=given\");\n}}\n",
        desk.path("given").display()
    );
    let worktree = |name: &str| {
        let worktree = desk.worktree(name);
        fs::write(worktree.path.join("plain/build.rs"), &script).unwrap();
        let more = "extern \"C\" {\n    fn given() -> i32;\n}\n\nfn main() {\n    assert_eq!(unsafe { given() }, 0);\n";
        worktree.edit("plain/src/main.rs", "fn main() {\n", more);
        worktree
    };
    assert!(worktree("one").build("build").has("plain"));
    !worktree("two").build("build").has("plain")
}

/// Somebody can link an object by its name. The linker takes that very file: Apple's with `-lnative.o`, and the one of
/// GNU with `-l:native.o`. After a colon any name will do, so then nothing is shared.
#[test]
fn an_object_that_is_linked_by_its_name_is_the_one_of_each_worktree() {
    let script = "fn main() {\n    let out = std::env::var(\"OUT_DIR\").unwrap();\n    \
        let args = [\"-c\", \"native.c\", \"-o\", &format!(\"{out}/native.o\")];\n    \
        assert!(std::process::Command::new(\"cc\").args(args).status().unwrap().success());\n    \
        println!(\"cargo:rustc-link-search=native={out}\");\n}\n";
    // Whoever has both names in a source shares it with nobody, wherever that is.
    let name = if cfg!(target_os = "macos") { "native.o" } else { ":native.o" };
    let main = format!(
        "#[link(name = \"{name}\")]\nextern \"C\" {{\n    fn answer() -> i32;\n}}\n\n\
         fn main() {{\n    println!(\"{{}}\", unsafe {{ answer() }});\n}}\n"
    );
    let native = [
        ("plain/build.rs", script),
        ("plain/native.c", "int answer(void) { return 1; }\n"),
        ("plain/src/main.rs", &main),
    ];
    let desk = Desk::with(&[PLAIN, &native].concat());
    let (one, two, three) = (desk.worktree("one"), desk.worktree("two"), desk.worktree("three"));
    two.edit("plain/native.c", "return 1", "return 2");
    for (worktree, answer) in [(&one, "1\n"), (&two, "2\n")] {
        assert!(worktree.build("build -p plain").has("plain"));
        assert_eq!(worktree.output("plain"), answer);
    }
    let is_shared = shares_programs() && cfg!(target_os = "macos");
    assert_eq!(three.build("build -p plain").has("plain"), !is_shared);
    assert_eq!(three.output("plain"), "1\n");
}

/// The linker looks in that folder too, and what is there can change which names the program shows.
#[test]
fn a_library_that_says_where_its_own_ones_are_is_not_good_for_others() {
    if !cfg!(target_os = "linux") || !shares_programs() {
        return;
    }
    assert!(is_shared_with(|_| Vec::new()));
    assert!(!is_shared_with(|desk| {
        let behind = desk.path("behind").display().to_string();
        vec![format!("-L{behind}"), "-lbehind".into(), format!("-Wl,-rpath,{behind}")]
    }));
}
