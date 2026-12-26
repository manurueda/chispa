//! What the build script of a downloaded package does is done once for all the worktrees.
//!
//! Every script here starts by asking the compiler something, as many do. The compiler writes that down, and so we
//! know that the script itself ran, and not something of ours in its place.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use chispa_cache::{Entry, Journal, Outcome};

use super::review::review;
use crate::desk::{Built, DOWNLOADS, Desk, Worktree, files, is_before, package, wait_for};

mod abandoned;
mod hidden;

/// Where the package is.
const DEP: &str = "../cargo-home/registry/src/index/dep-1.0.0";

/// How every script starts. `script` is the name under which the compiler writes down that it ran.
const TOOLS: &str = r#"
#![allow(dead_code, unused_imports)]
use std::env::{self, var};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn out(name: &str) -> PathBuf {
    Path::new(&var("OUT_DIR").unwrap()).join(name)
}

fn worktree() -> PathBuf {
    out("").ancestors().find(|it| it.ends_with("target")).unwrap().parent().unwrap().into()
}

fn words(words: impl std::fmt::Debug) {
    fs::write(out("words.rs"), format!("pub const WORDS: &str = {:?};\n", format!("{words:?}"))).unwrap();
}

fn run(program: &str, words: &str) {
    let status = Command::new(program).args(words.split(' ')).stdout(Stdio::null()).status().unwrap();
    assert!(status.success(), "{program} {words}");
}

fn main() {
    run(&var("RUSTC").unwrap(), "--crate-name script --version");
    script();
}
"#;

/// A workspace with a program that prints the words that a download has from its build script. This is what the script
/// does.
fn desk(script: &str) -> Desk {
    with(script, &[])
}

fn with(script: &str, more: &[(&str, &str)]) -> Desk {
    within("", script, more)
}

/// The same with the workspace in a folder of the repository, which is empty or ends with a slash.
fn within(folder: &str, script: &str, more: &[(&str, &str)]) -> Desk {
    let file = |name: &str| format!("{DEP}/{name}");
    let up = if folder.is_empty() { ".." } else { "../.." };
    let script = format!("{TOOLS}\nfn script() {{\n{script}\n}}\n");
    let files = [
        (format!("{folder}Cargo.toml"), "[workspace]\nmembers = ['tool']\nresolver = '2'\n".into()),
        (
            format!("{folder}tool/Cargo.toml"),
            package("tool", &format!("[dependencies]\ndep = {{ path = '{up}/{DEP}' }}")),
        ),
        (format!("{folder}tool/src/main.rs"), "fn main() {\n    println!(\"{}\", dep::WORDS);\n}\n".into()),
        (file("Cargo.toml"), package("dep", "")),
        (file("build.rs"), script),
        (file("src/lib.rs"), "include!(concat!(env!(\"OUT_DIR\"), \"/words.rs\"));\n".into()),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    Desk::with(&[&files, more].concat())
}

/// What the first build compiles.
const FIRST: [&str; 4] = ["build_script_build", "dep", "script", "tool"];

/// The directories that Cargo has for a package. Before 1.100 they are next to those of the others, and their names are
/// that of the package and a hash.
fn homes(target: &Path, package: &str) -> Vec<PathBuf> {
    let build = target.join("debug/build");
    let inside = |folder: &Path| fs::read_dir(folder).into_iter().flatten().map(|it| it.unwrap().path());
    let is_its =
        |home: &PathBuf| home.to_str().unwrap().rsplit_once('-').is_some_and(|it| build.join(package) == *it.0);
    inside(&build.join(package)).chain(inside(&build).filter(is_its)).collect()
}

/// The directory where Cargo has what the script did. Its `OUT_DIR` is `out`.
fn ran(worktree: &Worktree, package: &str) -> PathBuf {
    let mut homes = homes(&worktree.path.join("target"), package).into_iter();
    homes.find(|it| said(it)[0].is_file()).expect("it ran")
}

/// Where Cargo writes down what a script says in each of its two outputs.
fn said(home: &Path) -> [PathBuf; 2] {
    let is_old = home.join("output").is_file();
    if is_old { ["output", "stderr"] } else { ["run/stdout", "run/stderr"] }.map(|it| home.join(it))
}

/// The script itself, and what lies where Cargo looks for it.
fn both(worktree: &Worktree) -> [PathBuf; 2] {
    let built = files(worktree.path.join("target/debug/build"));
    let script = built.into_iter().find(|it| it.ends_with("real-build-script")).unwrap();
    // Before 1.100 the first one has a hash too, and Cargo does not run it by that name.
    let names = ["build_script_build", "build-script-build"].map(|it| script.with_file_name(it));
    [script, names.into_iter().find(|it| it.exists()).unwrap()]
}

/// Everything that the script left and said, with a name for the directory of the worktree.
fn left(worktree: &Worktree) -> BTreeMap<String, String> {
    let ran = ran(worktree, "dep");
    let text = |file: &Path| String::from_utf8_lossy(&fs::read(file).unwrap()).into_owned();
    let neutral = |text: String| text.replace(worktree.path.to_str().unwrap(), "<here>");
    let name = |file: &Path| file.strip_prefix(&ran).unwrap().display().to_string();
    let files = [files(ran.join("out")), said(&ran).to_vec()].concat();
    files.iter().map(|it| (name(it), neutral(text(it)))).collect()
}

/// What the journal says of the runs of scripts.
fn runs(desk: &Desk) -> Vec<Entry> {
    let entries = Journal::new(&desk.path("cache")).entries().into_iter();
    entries.filter(|it| it.what.starts_with("the build script of ")).collect()
}

/// Why the last run is not for everybody.
#[track_caller]
fn why(desk: &Desk) -> String {
    runs(desk).pop().expect("a script ran").unshared.expect("it is not kept")
}

/// Builds in two worktrees, and makes sure that the script runs in both and that the journal gives this reason.
#[track_caller]
fn runs_in_every_worktree(desk: &Desk, reason: &str) {
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    assert_eq!(one.build("build"), FIRST);
    assert!(why(desk).contains(reason), "{}", why(desk));
    assert!(two.build("build").has("script"));
    two.output("tool");
    let runs = runs(desk);
    let [first, second] = &runs[..] else { panic!("{runs:?}") };
    // Nobody looks into it again, so we only know what it needed the first time.
    assert!(first.why.is_some() && second.why.is_none() && first.cost > 0, "{runs:?}");
    assert_eq!((second.outcome, &second.unshared, second.cost), (Outcome::Alone, &first.unshared, first.cost));
}

#[test]
fn a_new_worktree_gets_what_the_script_did_somewhere_else() {
    let desk = desk(
        r#"
        words("from the script");
        fs::create_dir_all(out("deep/empty")).unwrap();
        fs::write(out("deep/bytes"), [0, 159, 146, 150]).unwrap();
        println!("cargo::rerun-if-changed=build.rs");
        println!("cargo::warning=nobody sees this of a download");
        eprintln!("and this goes to the other output");
        "#,
    );
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    assert_eq!(one.build("build"), FIRST);
    let before = SystemTime::now();
    assert_eq!(two.build("build"), [""; 0]);
    let said: Vec<_> = runs(&desk).into_iter().map(|it| (it.outcome, it.why)).collect();
    let first = (Outcome::Kept, Some("nobody had run it like this yet".into()));
    assert_eq!(said, [first, (Outcome::Reused, None)]);
    assert_eq!(two.output("tool"), "\"from the script\"\n");
    assert_eq!(left(&one), left(&two));
    let out = ran(&two, "dep").join("out");
    assert!(out.join("deep/empty").is_dir());
    assert!(fs::metadata(out.join("words.rs")).unwrap().modified().unwrap() > before);
    // And nothing is left to do in either of them.
    [&one, &two].into_iter().for_each(|it| assert_eq!(it.build("build"), [""; 0]));
}

#[test]
fn what_it_says_is_about_the_directories_of_each_worktree() {
    let user = format!(
        "{TOOLS}\nfn script() {{\n    println!(\"cargo::rustc-env=DEP={{}}\", var(\"DEP_HELD_ROOT\").unwrap());\n}}\n"
    );
    let desk = with(
        r#"
        words("a");
        println!("cargo::metadata=root={}", out("").display());
        println!("cargo::rustc-link-search=native={}", out("").display());
        eprintln!("I am in {}", out("").display());
        "#,
        &[
            (&format!("{DEP}/Cargo.toml"), &package("dep", "").replace("edition", "links = 'held'\nedition")),
            ("../cargo-home/registry/src/index/user-1.0.0/build.rs", &user),
            ("../cargo-home/registry/src/index/user-1.0.0/src/lib.rs", "pub const DEP: &str = env!(\"DEP\");\n"),
            (
                "../cargo-home/registry/src/index/user-1.0.0/Cargo.toml",
                &package("user", "[dependencies]\ndep = { path = '../dep-1.0.0' }"),
            ),
            (
                "tool/Cargo.toml",
                &package("tool", "[dependencies]\nuser = { path = '../../cargo-home/registry/src/index/user-1.0.0' }"),
            ),
            ("tool/src/main.rs", "fn main() {\n    println!(\"{}\", user::DEP.len() > 9);\n}\n"),
        ],
    );
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    one.build("build");
    let second = two.build("build");
    assert!(!second.has("script"), "{second:?}");
    assert_eq!(left(&one), left(&two));
    for worktree in [&one, &two] {
        let said = fs::read_to_string(&said(&ran(worktree, "user"))[0]).unwrap();
        assert!(said.contains(ran(worktree, "dep").join("out").to_str().unwrap()), "{said}");
    }
    for home in homes(&two.path.join("target"), "user") {
        assert!(!desk.is_written_in(home.to_str().unwrap(), one.path.to_str().unwrap()));
    }
}

#[test]
fn a_target_directory_can_be_anywhere() {
    let desk = desk(r#"words("a"); println!("cargo::rustc-link-search={}", out("").display());"#);
    for (at, target) in ["zero/target", "one/out/2", "all/of/them"].into_iter().enumerate() {
        let (worktree, target) = (desk.worktree(["zero", "one", "two"][at]), desk.path(target));
        let built = worktree.run(worktree.cargo("build").env("CARGO_TARGET_DIR", &target));
        assert!(built.success, "{}", built.said);
        assert_eq!(built.compiled.has("script"), at == 0, "{}", target.display());
        let said = homes(&target, "dep").iter().find_map(|it| fs::read_to_string(&said(it)[0]).ok()).unwrap();
        assert!(said.contains(&format!("={}/", target.display())), "{said}");
    }
}

/// It runs in the directory of its package, which is the same for everybody. Only the one where it writes says whose it
/// is.
#[test]
fn what_it_does_under_review_is_for_nobody_else() {
    let desk = desk(r#"words("a");"#);
    let [theirs, ours] = ["theirs", "ours"].map(|it| desk.worktree(it));
    review(&theirs);
    assert_eq!(theirs.build("build"), FIRST);
    assert_eq!(ours.build("build"), FIRST);
    // The other way round it is like any other worktree.
    fs::remove_dir_all(desk.path("cache/review")).unwrap();
    fs::remove_dir_all(theirs.path.join("target")).unwrap();
    assert!(!theirs.build("build").has("script"));
    theirs.output("tool");
}

/// Then the script is with what Cargo compiles for this machine, and its directory with the rest. Here both are the
/// same machine, but Cargo does not mind.
#[test]
fn it_is_the_same_for_a_machine_that_somebody_names() {
    let desk = desk(r#"words(var("TARGET")); println!("cargo::rustc-link-search={}", out("").display());"#);
    for (name, has_run) in [("one", true), ("two", false)] {
        let worktree = desk.worktree(name);
        let compiled = worktree.build("build --target aarch64-apple-darwin");
        assert_eq!(compiled.has("script"), has_run, "{name}: {:?}", runs(&desk));
        let program = Command::new(worktree.path.join("target/aarch64-apple-darwin/debug/tool")).output().unwrap();
        assert_eq!(String::from_utf8(program.stdout).unwrap(), "Ok(\"aarch64-apple-darwin\")\n");
    }
}

/// Something that somebody does before building in another worktree, and what the journal calls it.
type Change = (&'static str, &'static str, fn(&Desk, &mut Command));

#[test]
fn everything_that_it_depends_on_counts() {
    let desk = with(
        r#"
        println!("cargo::rerun-if-env-changed=SAID");
        let there = Path::new("/").join(var("THERE").unwrap());
        let read = fs::read_to_string(there.join("read")).unwrap();
        let names = fs::read_dir(there.join("folder")).unwrap().count();
        let is_there = [there.join("missing").exists(), there.join("link").is_symlink()];
        let version = 1;
        words((version, var("ASKED"), var("OPT_LEVEL"), var("CARGO_FEATURE_MORE"), read, names, is_there));
        "#,
        &[
            (&format!("{DEP}/Cargo.toml"), &package("dep", "[features]\nmore = []")),
            ("../there/read", "1"),
            ("../there/folder/a", ""),
        ],
    );
    let build = |name: &str, change: fn(&Desk, &mut Command)| {
        let worktree = desk.worktree(name);
        let mut cargo = worktree.cargo("build");
        cargo.env("THERE", desk.path("there"));
        change(&desk, &mut cargo);
        let built = worktree.run(cargo);
        assert!(built.success, "{}", built.said);
        (built.compiled.has("script"), worktree.prints())
    };
    let nothing: fn(&Desk, &mut Command) = |_, _| {};
    let (_, first) = build("first", nothing);
    assert_eq!(build("same", nothing), (false, first));
    let changes: [Change; 10] = [
        ("a variable that it asks for", "the variable ASKED", |_, cargo| _ = cargo.env("ASKED", "1")),
        ("a variable that it only names", "the variable SAID", |_, cargo| _ = cargo.env("SAID", "1")),
        ("a variable of Cargo", "the variable OPT_LEVEL", |_, cargo| {
            cargo.env("CARGO_PROFILE_DEV_OPT_LEVEL", "1");
        }),
        ("a feature", "the variable CARGO_FEATURE_MORE", |_, cargo| _ = cargo.args(["--features", "dep/more"])),
        ("the compiler", "the compiler", |desk, _| {
            fs::write(desk.path("toolchain/lib/librustc_driver.dylib"), "1.100.2").unwrap();
        }),
        ("a file that it reads", "there/read", |desk, _| fs::write(desk.path("there/read"), "2").unwrap()),
        ("a folder that it lists", "there/folder", |desk, _| fs::write(desk.path("there/folder/b"), "").unwrap()),
        ("a file that was not there", "there/missing", |desk, _| fs::write(desk.path("there/missing"), "").unwrap()),
        ("a link that leads nowhere", "there/link", |desk, _| {
            // The next one does it again.
            let _ = symlink("nothing", desk.path("there/link"));
        }),
        ("the script", "the script", |desk, _| {
            let script = desk.path("cargo-home/registry/src/index/dep-1.0.0/build.rs");
            fs::write(&script, fs::read_to_string(&script).unwrap().replace("version = 1", "version = 2")).unwrap();
        }),
    ];
    for (at, (what, name, change)) in changes.into_iter().enumerate() {
        let (has_run, _) = build(&format!("changed-{at}"), change);
        assert!(has_run, "{what}");
        let why = runs(&desk).pop().and_then(|it| it.why).unwrap_or_default();
        assert!(why.contains(name) && why.ends_with(" changed"), "{what}: {why}");
        // What was changed on the disk stays, and then it is the same again.
        assert!(!build(&format!("again-{at}"), change).0, "{what}, again");
    }
}

#[test]
fn a_variable_that_is_not_text_counts_too() {
    let desk = desk(r#"words(env::var_os("ODD"));"#);
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    assert_eq!(one.build("build"), FIRST);
    let built = two.run(two.cargo("build").env("ODD", OsStr::from_bytes(b"\xff")));
    assert!(built.success && built.compiled.has("script"), "{}", built.said);
    assert_eq!(two.prints(), "Some(\"\\xFF\")\n");
}

#[test]
fn what_is_in_the_directory_of_another_download_counts() {
    let source = "../cargo-home/registry/src/index/source-1.0.0";
    let first = |version: u8| {
        format!(
            "{TOOLS}\nfn script() {{\n    fs::create_dir_all(out(\"include\")).unwrap();\n    \
             let _ = var(\"VERSION\");\n    \
             fs::write(out(\"include/a.h\"), {version:?}.to_string() + &var(\"VERSION\").unwrap()).unwrap();\n    \
             println!(\"cargo::metadata=include={{}}\", out(\"include\").display());\n}}\n"
        )
    };
    let desk = with(
        r#"words(fs::read_to_string(Path::new(&var("DEP_SOURCE_INCLUDE").unwrap()).join("a.h")).unwrap());"#,
        &[
            (&format!("{source}/Cargo.toml"), &package("source", "").replace("edition", "links = 'source'\nedition")),
            (&format!("{source}/build.rs"), &first(1)),
            (&format!("{source}/src/lib.rs"), ""),
            (&format!("{DEP}/Cargo.toml"), &package("dep", "[dependencies]\nsource = { path = '../source-1.0.0' }")),
        ],
    );
    let build = |name: &str, version: &str| {
        let worktree = desk.worktree(name);
        let mut cargo = worktree.cargo("build");
        assert!(worktree.run(cargo.env("VERSION", version)).success);
        worktree.prints()
    };
    assert_eq!(build("one", "a"), "\"1a\"\n");
    assert_eq!(build("two", "b"), "\"1b\"\n");
    let before = runs(&desk).len();
    assert_eq!(build("three", "a"), "\"1a\"\n");
    assert!(runs(&desk)[before..].iter().all(|it| it.outcome == Outcome::Reused), "{:?}", runs(&desk));
}

/// C code as most scripts compile it, with a header from the package and another one from the system.
const NATIVE: &str = r#"
    words("native");
    let headers = Path::new("include");
    run("cc", "-E src/nothing.c");
    run("cc", &format!("-O1 -g -I {} -c src/native.c -o {}", headers.display(), out("native.o").display()));
    let ar = Command::new("ar").env("ZERO_AR_DATE", "1").arg("cq").arg(out("libnative.a")).arg(out("native.o")).status();
    assert!(ar.unwrap().success());
    println!("cargo::rustc-link-search=native={}", out("").display());
    println!("cargo::rustc-link-lib=static=native");
"#;

/// A download with a function in C, and a program that calls it.
fn native(script: &str, more: &[(&str, &str)]) -> Desk {
    let files = [
        (&*format!("{DEP}/src/native.c"), "#include <string.h>\n#include \"native.h\"\nint f(void) { return ONE; }\n"),
        (&format!("{DEP}/include/native.h"), "#define ONE 1\n"),
        // Some try the compiler with this.
        (&format!("{DEP}/src/nothing.c"), ""),
        (
            &format!("{DEP}/src/lib.rs"),
            "extern \"C\" {\n    fn f() -> i32;\n}\npub fn one() -> i32 {\n    unsafe { f() }\n}\n",
        ),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{}\", dep::one());\n}\n"),
    ];
    with(script, &[&files, more].concat())
}

#[test]
fn code_in_c_is_compiled_once() {
    let desk = native(NATIVE, &[]);
    let [one, two, three] = ["one", "two", "three"].map(|it| desk.worktree(it));
    assert_eq!(one.build("build"), FIRST);
    assert_eq!(two.build("build"), [""; 0], "{:?}", runs(&desk));
    assert_eq!(two.output("tool"), "1\n");
    // Nobody should change what Cargo downloads. If somebody does, it still counts.
    fs::write(desk.path("cargo-home/registry/src/index/dep-1.0.0/include/native.h"), "#define ONE 2\n").unwrap();
    assert!(three.build("build").has("script"));
    assert_eq!(three.output("tool"), "2\n");
}

/// As the package `libgit2-sys` does: the script copies its header, and gives this source to the compiler.
fn with_a_copied_header(source: &str) -> Desk {
    let copies = r#"fs::copy("include/native.h", out("native.h")).unwrap();"#;
    let script = [copies, &NATIVE.replace("Path::new(\"include\")", "out(\"\")")].concat();
    let header = "struct one {\n    int one;\n};\nstatic const char *where(void) { return __FILE__; }\n";
    let source = format!("#include \"native.h\"\n{source}");
    native(&script, &[(&*format!("{DEP}/src/native.c"), &source), (&format!("{DEP}/include/native.h"), header)])
}

/// The debugger has to find the header, and the compiler writes down where it is.
#[test]
fn code_in_c_with_a_header_of_its_worktree_is_compiled_once() {
    if is_before(81) {
        return;
    }
    let desk = with_a_copied_header("int f(void) {\n    struct one it = { 1 };\n    return it.one;\n}\n");
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    assert_eq!(one.build("build"), FIRST);
    assert_eq!(two.build("build"), [""; 0], "{:?}", runs(&desk));
    assert_eq!(two.output("tool"), "1\n");
}

/// What a program says when it runs is not for the debugger.
#[test]
fn code_in_c_that_says_where_its_header_is_is_compiled_again() {
    if is_before(81) {
        return;
    }
    let desk =
        with_a_copied_header("int f(void) {\n    const char *volatile it = where();\n    return *it == '/';\n}\n");
    runs_in_every_worktree(&desk, "libnative.a has its own directory inside");
}

/// A package with which our own workspace is compiled, as one more download.
fn ours(name: &str, dependencies: &str) -> Vec<(String, String)> {
    let mut cargo = Command::new(env!("CARGO"));
    let metadata = cargo.args(["metadata", "--locked", "--format-version=1"]).current_dir(env!("CARGO_MANIFEST_DIR"));
    let metadata: serde_json::Value = serde_json::from_slice(&metadata.output().unwrap().stdout).unwrap();
    let found = metadata["packages"].as_array().unwrap().iter().find(|it| it["name"] == name).expect(name);
    let [manifest, edition] = ["manifest_path", "edition"].map(|it| found[it].as_str().unwrap());
    let home = Path::new(manifest).parent().unwrap();
    let place = |file: &Path| format!("{DOWNLOADS}/{name}/{}", file.strip_prefix(home).unwrap().display());
    let manifest = (place(Path::new(manifest)), package(name, dependencies).replace("2021", edition));
    let sources = files(home.join("src")).into_iter().map(|it| (place(&it), fs::read_to_string(it).unwrap()));
    sources.chain([manifest]).collect()
}

/// A workspace that has Cargo optimize what it downloads, scripts included, so that its tests are fast.
fn optimized(level: u8) -> String {
    let profile = format!("[profile.dev]\ndebug = 0\n\n[profile.dev.package.'*']\nopt-level = {level}\n");
    format!("[workspace]\nmembers = ['tool']\nresolver = '2'\n\n{profile}")
}

/// Whoever updates that crate finds out here whether we still understand it.
#[test]
fn the_crate_cc_is_understood() {
    if is_before(81) {
        return;
    }
    let near = |name: &str| format!("{name} = {{ path = '../{name}' }}\n");
    let cc = ours("cc", &format!("[dependencies]\n{}{}", near("shlex"), near("find-msvc-tools")));
    let dep = (format!("{DEP}/Cargo.toml"), package("dep", &format!("[build-dependencies]\n{}", near("cc"))));
    let files = [cc, ours("shlex", ""), ours("find-msvc-tools", ""), vec![dep]].concat();
    let files: Vec<_> = files.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    let script = r#"
        let mut build = cc::Build::new();
        build.include("include").flag_if_supported("-Wextra").file("src/native.c").compile("native");
    "#;
    let understands = |more: &[(&str, &str)]| {
        let desk = native(script, &[&files[..], more].concat());
        let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
        assert!(one.build("build").has("script"));
        assert_eq!(two.build("build"), [""; 0], "{more:?}: {:?}", runs(&desk));
        assert_eq!(two.output("tool"), "1\n");
    };
    understands(&[]);
    // At each level, other functions of that crate become part of those of the standard library.
    for level in [1, 3] {
        understands(&[("Cargo.toml", &optimized(level))]);
    }
}

/// There, what asks for the variables can be part of a function of the standard library, as with the crate `cc`.
#[test]
fn an_optimized_script_that_looks_at_all_the_variables_is_not_taken_for_cc() {
    let once = "static ONCE: std::sync::Once = std::sync::Once::new();";
    for script in [
        "words(env::vars().count() > 0);",
        &format!("{once}\n    ONCE.call_once(|| words(env::vars_os().count() > 0));"),
    ] {
        runs_in_every_worktree(&with(script, &[("Cargo.toml", &optimized(3))]), "looks at all the variables");
    }
}

#[test]
fn what_the_crate_cc_copies_of_the_variables_counts() {
    let file = |name: &str| format!("{DOWNLOADS}/cc/{name}");
    let copies =
        "pub fn build_env() -> Vec<std::ffi::OsString> {\n    std::env::vars_os().map(|it| it.0).collect()\n}\n";
    let desk = with(
        r#"words(cc::build_env().iter().any(|it| it == "ODD"));"#,
        &[
            (&file("Cargo.toml"), &package("cc", "")),
            (&file("src/lib.rs"), copies),
            (&format!("{DEP}/Cargo.toml"), &package("dep", "[build-dependencies]\ncc = { path = '../cc' }")),
        ],
    );
    let build = |name: &str, change: fn(&mut Command)| {
        let worktree = desk.worktree(name);
        let mut cargo = worktree.cargo("build");
        change(&mut cargo);
        let built = worktree.run(cargo);
        assert!(built.success, "{}", built.said);
        built.compiled.has("script")
    };
    assert!(build("one", |_| ()));
    assert_eq!(build("two", |_| ()), is_before(81), "{:?}", runs(&desk));
    assert!(build("three", |it| _ = it.env("ODD", "1")));
}

/// What is not a download can change at any time, and may look at anything around it.
#[test]
fn a_script_of_the_person_stays_where_it_is() {
    let script = format!("{TOOLS}\nfn script() {{ words(0); }}\n");
    let desk = with("words(0);", &[("tool/build.rs", &script)]);
    for name in ["one", "two"] {
        let worktree = desk.worktree(name);
        assert!(worktree.build("build").has("script"));
        let [theirs, ours] = ["dep", "tool"].map(|it| {
            let homes = homes(&worktree.path.join("target"), it);
            assert!(!homes.is_empty(), "{it} has a script");
            homes.into_iter().flat_map(files).filter(|it| it.ends_with("real-build-script")).count()
        });
        assert_eq!((theirs, ours), (1, 0));
    }
}

#[test]
fn what_we_cannot_follow_is_done_in_every_worktree() {
    for (script, reason) in [
        (r#"words(0); run("/bin/sh", "-c true");"#, "it runs /bin/sh"),
        (r#"words(0); run("git", "--version");"#, "git"),
        (r#"words(0); run("make", "--version");"#, "make"),
        (r#"words(env::vars().count() > 0);"#, "looks at all the variables"),
        (r#"words(std::time::SystemTime::now().elapsed().is_ok());"#, "asks for the time"),
        (r#"words(std::net::TcpStream::connect("127.0.0.1:1").is_err());"#, "network"),
        (r#"words(0); env::set_current_dir(out("")).unwrap();"#, "another folder"),
        (r#"extern "C" { fn getuid() -> u32; } words(unsafe { getuid() } > 0);"#, "it can use getuid"),
        (r#"words(0); fs::write(var("CARGO_MANIFEST_DIR").unwrap() + "/new", "").unwrap();"#, "/new"),
        (r#"words(0); let _ = worktree().join("tool").exists();"#, "/tool"),
        (r#"words(0); println!("cargo::rustc-env=HERE={}", worktree().display());"#, "inside"),
        (
            // Nobody else sees that source.
            r#"
            words(0);
            fs::write(out("a.c"), "const char *now = __TIME__;").unwrap();
            run("cc", &format!("-c {} -o {}", out("a.c").display(), out("a.o").display()));
            fs::remove_file(out("a.c")).unwrap();
            "#,
            "it compiles C that asks for the time",
        ),
        (
            r#"words(0); fs::write(out("a.rs"), out("").to_str().unwrap()).unwrap();"#,
            "a.rs has its own directory inside",
        ),
        (
            r#"words(0); fs::write(out("a"), [&[0, 255], out("").to_str().unwrap().as_bytes()].concat()).unwrap();"#,
            "inside",
        ),
    ] {
        runs_in_every_worktree(&desk(script), reason);
    }
}

#[test]
fn the_description_of_a_library_names_the_directory_of_each_worktree() {
    let desk = desk(
        r#"
        words(0);
        fs::write(out("a.pc"), format!("prefix={}\nName: a\n", out("").display())).unwrap();
        "#,
    );
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    assert_eq!(one.build("build"), FIRST);
    assert_eq!(two.build("build"), [""; 0], "{:?}", runs(&desk));
    let description = fs::read_to_string(ran(&two, "dep").join("out/a.pc")).unwrap();
    assert_eq!(description, format!("prefix={}/\nName: a\n", ran(&two, "dep").join("out").display()));
}

/// Builds in a worktree that has a directory of its own for temporary files. Says whether the script ran, what the
/// program prints, and which directory that is.
fn build_with_temporary(desk: &Desk, name: &str) -> (bool, String, String) {
    let (worktree, temporary) = (desk.worktree(name), desk.path("temporary").join(name));
    fs::create_dir_all(&temporary).unwrap();
    // As macOS says it, with a slash at the end.
    let temporary = temporary.join("").display().to_string();
    let built = worktree.run(worktree.cargo("build").env("TMPDIR", &temporary));
    assert!(built.success, "{}", built.said);
    (built.compiled.has("script"), worktree.prints(), temporary)
}

#[test]
fn another_directory_for_temporary_files_is_nothing_new_for_a_script() {
    let source = (&*format!("{DEP}/src/native.c"), "int f(void) { return 1; }\n");
    for script in [
        // It asks for it by itself, it says that it depends on it, and it starts a compiler that asks for it.
        r#"words(env::temp_dir().is_absolute());"#,
        r#"words(0); println!("cargo::rerun-if-env-changed=TMPDIR");"#,
        r#"words(0); run("cc", &format!("-c src/native.c -o {}", out("native.o").display()));"#,
    ] {
        let desk = with(script, &[source]);
        assert!(build_with_temporary(&desk, "one").0);
        assert!(!build_with_temporary(&desk, "two").0, "{script}: {:?}", runs(&desk));
    }
}

#[test]
fn nobody_hears_of_the_directory_for_temporary_files_of_another_worktree() {
    let library = (&*format!("{DEP}/src/lib.rs"), "pub const WORDS: &str = env!(\"TEMPORARY\");\n");
    let says = with(r#"println!("cargo::rustc-env=TEMPORARY={}", env::temp_dir().display());"#, &[library]);
    // In a file we cannot put another one, because something else in it can depend on how long it is.
    let writes = desk(r#"words(env::temp_dir());"#);
    for (desk, is_shared) in [(says, true), (writes, false)] {
        for (name, has_run) in [("one", true), ("two", !is_shared)] {
            let (script, words, temporary) = build_with_temporary(&desk, name);
            assert_eq!(words.trim().trim_matches('"'), temporary);
            assert_eq!(script, has_run, "{:?}", runs(&desk));
        }
        assert!(is_shared || why(&desk).contains("temporary files inside"), "{}", why(&desk));
    }
}

#[test]
fn links_lead_where_they_led() {
    let desk = desk(
        r#"
        words(0);
        let link = |to: &Path, name| std::os::unix::fs::symlink(to, out(name)).unwrap();
        link(Path::new("words.rs"), "near");
        link(&out("words.rs"), "whole");
        link(&Path::new(&var("CARGO_MANIFEST_DIR").unwrap()).join("src"), "sources");
        "#,
    );
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    assert_eq!(one.build("build"), FIRST);
    assert_eq!(two.build("build"), [""; 0], "{:?}", runs(&desk));
    let out = ran(&two, "dep").join("out");
    let leads = |name: &str| fs::read_link(out.join(name)).unwrap();
    assert_eq!((leads("near"), leads("whole")), ("words.rs".into(), out.join("words.rs")));
    assert_eq!(leads("sources"), desk.path("cargo-home/registry/src/index/dep-1.0.0/src"));
}

#[test]
fn a_script_that_fails_says_so_every_time() {
    let desk = desk(
        r#"
        println!("cargo::warning=I am not well");
        eprintln!("said to the person");
        if var("FAILS").is_ok() { std::process::exit(3) }
        words("well");
        "#,
    );
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let fails = |worktree: &Worktree| worktree.run(worktree.cargo("build").env("FAILS", "1"));
    for worktree in [&one, &two] {
        let Built { compiled, success, said, .. } = fails(worktree);
        assert!(compiled.has("script") && !success, "{said}");
        let plain = worktree.plain_cargo("build").env("FAILS", "1").env("CARGO_TARGET_DIR", "target/plain").output();
        let plain = String::from_utf8(plain.unwrap().stderr).unwrap();
        let about_the_script =
            |said: &str| said.split_once("Caused by:").unwrap().1.replace("target/plain/", "target/");
        assert_eq!(about_the_script(&said), about_the_script(&plain));
        assert!(said.contains("exit status: 3") && said.contains("said to the person"), "{said}");
    }
    let outcomes: Vec<_> = runs(&desk).into_iter().map(|it| it.outcome).collect();
    assert_eq!(outcomes, [Outcome::Failed, Outcome::Alone], "maybe because of us, so the second time it is alone");
    assert_eq!(why(&desk), "it failed");
    assert!(one.build("build").has("script"));
    assert_eq!(one.output("tool"), "\"well\"\n");
}

/// A script that crashes if it finds a library of ours in it.
const DELICATE: &str = r#"
    extern "C" {
        fn _dyld_image_count() -> u32;
        fn _dyld_get_image_name(index: u32) -> *const std::ffi::c_char;
    }
    let is_ours = |it: u32| unsafe { std::ffi::CStr::from_ptr(_dyld_get_image_name(it)) }.to_string_lossy().contains("/watcher-");
    if (0..unsafe { _dyld_image_count() }).any(is_ours) {
        std::process::abort();
    }
    words("I am fine");
"#;

#[test]
fn a_script_that_crashes_because_of_us_runs_without_us() {
    // This one has not said anything yet, so Cargo does not hear of it. And it does not find what it has left.
    let silent = desk(&format!("fs::create_dir(out(\"new\")).unwrap(); {DELICATE}"));
    for name in ["one", "two"] {
        let worktree = silent.worktree(name);
        assert!(worktree.build("build").has("script"));
        assert_eq!(worktree.output("tool"), "\"I am fine\"\n");
    }
    // The others have, or end as any other that finds something wrong. But they do not go on like that.
    let talks = format!("println!(\"cargo::rerun-if-changed=build.rs\"); {DELICATE}");
    for script in [talks, DELICATE.replace("std::process::abort()", "panic!(\"I am not alone\")")] {
        let desk = desk(&script);
        let one = desk.worktree("one");
        let built = one.run(one.cargo("build"));
        assert!(!built.success, "{}", built.said);
        one.build("build");
        assert_eq!(one.output("tool"), "\"I am fine\"\n");
    }
}

#[test]
fn nobody_gets_what_a_script_left_that_was_killed() {
    let desk = desk(
        r#"
        words("half");
        if var("KILLED").is_ok() { run("/bin/kill", &format!("-KILL {}", std::process::id())) }
        words("whole");
        "#,
    );
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let killed = one.run(one.cargo("build").env("KILLED", "1"));
    assert!(!killed.success && killed.said.contains("signal: 9"), "{}", killed.said);
    assert!(two.build("build").has("script"));
    assert_eq!(two.output("tool"), "\"whole\"\n");
    one.build("build");
    assert_eq!(one.output("tool"), "\"whole\"\n");
}

#[test]
fn what_is_damaged_is_done_again() {
    for damage in [
        // Another text of the same length, no text and no file.
        (|file: &Path| fs::write(file, fs::read(file).unwrap().iter().map(|it| it ^ 1).collect::<Vec<_>>()).unwrap())
            as fn(&Path),
        |file| fs::write(file, "").unwrap(),
        |file| fs::remove_file(file).unwrap(),
    ] {
        // The first one is back when we find out that the others are not what they were.
        let first = r#"fs::write(out("first"), "whole").unwrap();"#;
        let desk = desk(&format!(r#"{first} words("sound"); fs::write(out("second"), "sound").unwrap();"#));
        let [one, two, three] = ["one", "two", "three"].map(|it| desk.worktree(it));
        assert_eq!(one.build("build"), FIRST);
        for blob in files(desk.path("cache/store/blobs")) {
            if fs::read_to_string(&blob).is_ok_and(|it| it.contains("sound") && it.len() < 100) {
                let mut permissions = fs::metadata(&blob).unwrap().permissions();
                #[allow(clippy::permissions_set_readonly_false, reason = "it is ours, and it goes away with the test")]
                permissions.set_readonly(false);
                fs::set_permissions(&blob, permissions).unwrap();
                damage(&blob);
            }
        }
        assert!(two.build("build").has("script"));
        assert_eq!(two.output("tool"), "\"sound\"\n");
        assert_eq!(left(&one), left(&two));
        // And it is there again.
        assert_eq!(three.build("build"), [""; 0]);
    }
}

/// Cargo gives it none, but a person can run it too.
#[test]
fn a_script_gets_the_words_that_somebody_gives_it() {
    let desk = desk("words(std::env::args().nth(1));");
    let one = desk.worktree("one");
    one.build("build");
    let ([_, stand_in], out) = (both(&one), ran(&one, "dep").join("out"));
    let mut script = Command::new(stand_in);
    script.arg("hello").current_dir(&one.path).env("CHISPA_COMPILED", one.path.join("compiled"));
    script.envs(one.cargo("build").get_envs().filter_map(|(name, value)| Some((name, value?))));
    assert!(script.env("OUT_DIR", &out).status().unwrap().success());
    assert!(fs::read_to_string(out.join("words.rs")).unwrap().contains("hello"));
}

#[test]
fn what_we_leave_in_its_place_works_without_us() {
    let desk = desk(r#"words(var("WORDS")); println!("cargo::rerun-if-env-changed=WORDS");"#);
    let one = desk.worktree("one");
    assert_eq!(one.build("build"), FIRST);
    let off = |cargo: &mut Command| _ = cargo.env("CHISPA_CACHE", "off");
    let unusable = |cargo: &mut Command| _ = cargo.env("CHISPA_CACHE_DIR", "/dev/null");
    // Cargo without us takes what we left for its own.
    let alone = |cargo: &mut Command| _ = cargo.env_remove("RUSTC_WRAPPER");
    let other = |cargo: &mut Command| _ = cargo.env("RUSTC_WRAPPER", "/usr/bin/env");
    for (at, change) in [off, unusable, alone, other].into_iter().enumerate() {
        let mut cargo = one.cargo("build");
        change(&mut cargo);
        let built = one.run(cargo.env("WORDS", at.to_string()));
        assert!(built.success && built.compiled.has("script"), "{at}: {}", built.said);
        assert!(!built.compiled.has("build_script_build"), "{at}: it is the same program");
        assert_eq!(one.prints(), format!("Ok(\"{at}\")\n"));
    }
}

#[test]
fn a_directory_that_was_not_empty_is_as_new() {
    let desk = desk(r#"words(var("WORDS")); fs::write(out(&var("WORDS").unwrap()), "").unwrap();"#);
    let [one, two, three] = ["one", "two", "three"].map(|it| desk.worktree(it));
    let build = |worktree: &Worktree, words: &str| {
        let built = worktree.run(worktree.cargo("build").env("WORDS", words));
        assert!(built.success, "{}", built.said);
        built.compiled.has("script")
    };
    let there = |worktree: &Worktree, name: &str| ran(worktree, "dep").join("out").join(name).exists();
    let again = |worktree: &Worktree| fs::remove_file(&said(&ran(worktree, "dep"))[0]).unwrap();
    assert!(build(&one, "a") && build(&two, "b"));
    // What another run left there is still there, so nobody else can use what comes out of this one.
    again(&one);
    assert!(build(&one, "c") && there(&one, "a") && there(&one, "c"));
    assert!(build(&three, "c") && !there(&three, "a"));
    // What we put there comes from a run in an empty one.
    again(&two);
    assert!(!build(&two, "a") && there(&two, "a") && !there(&two, "b"));
}

#[test]
fn of_two_that_want_the_same_one_works() {
    let desk = desk(
        r#"
        words("once");
        // It takes until somebody else has had the time to want it too.
        std::thread::sleep(std::time::Duration::from_millis(1500));
        "#,
    );
    let builds = ["one", "two", "three"].map(|it| desk.worktree(it));
    builds[2].build("build -p dep --lib --config=profile.dev.opt-level=1");
    let compiled: Vec<_> = std::thread::scope(|scope| {
        let builds: Vec<_> = builds[..2].iter().map(|it| scope.spawn(|| it.build("build"))).collect();
        builds.into_iter().map(|it| it.join().unwrap()).collect()
    });
    assert_eq!(compiled.iter().filter(|it| it.has("script")).count(), 1, "{compiled:?}");
    builds[..2].iter().for_each(|it| assert_eq!(it.output("tool"), "\"once\"\n"));
}

#[test]
fn it_gets_the_jobs_of_cargo() {
    let desk = desk(
        r#"
        let flags = var("CARGO_MAKEFLAGS").unwrap();
        let (_, files) = flags.split_once("auth=").unwrap();
        let (read, write) = files.split_once(' ').map_or(files, |it| it.0).split_once(',').unwrap();
        let mut token = [0];
        use std::io::{Read, Write};
        fs::File::open(format!("/dev/fd/{read}")).unwrap().read_exact(&mut token).unwrap();
        fs::File::options().write(true).open(format!("/dev/fd/{write}")).unwrap().write_all(&token).unwrap();
        words("they are there");
        "#,
    );
    let one = desk.worktree("one");
    assert_eq!(one.build("build"), FIRST);
    assert_eq!(one.output("tool"), "\"they are there\"\n");
}

/// A script that starts nothing, not even the compiler to say that it ran.
fn starting_nothing(script: &str) -> Desk {
    let tools = TOOLS.replace("run(&var(\"RUSTC\").unwrap(), \"--crate-name script --version\");", "");
    assert_ne!(tools, TOOLS);
    with("", &[(&format!("{DEP}/build.rs"), &format!("{tools}\nfn script() {{\n{script}\n}}\n"))])
}

#[test]
fn a_script_that_takes_no_time_is_left_alone() {
    let desk = starting_nothing("words(1);");
    for name in ["one", "two"] {
        let worktree = desk.worktree(name);
        worktree.build("build");
        assert_eq!(worktree.output("tool"), "1\n");
    }
    let runs = runs(&desk);
    let [first, second] = &runs[..] else { panic!("{runs:?}") };
    if first.outcome == Outcome::Kept {
        // This Mac reads a program before it starts it, so here there is no script that takes no time.
        return assert_eq!(second.outcome, Outcome::Reused);
    }
    assert_eq!(first.unshared.as_deref(), Some("it takes less time than looking for what it did"));
    assert!(first.why.is_some() && second.why.is_none(), "nobody looks into it twice: {runs:?}");
}

/// Whoever waits for it does not care that it was not the processor that took so long.
#[test]
fn a_script_that_does_little_and_takes_long_is_shared() {
    let desk = starting_nothing("words(1);\n    std::thread::sleep(std::time::Duration::from_millis(50));");
    for name in ["one", "two"] {
        let worktree = desk.worktree(name);
        worktree.build("build");
        assert_eq!(worktree.output("tool"), "1\n");
    }
    let outcomes: Vec<_> = runs(&desk).iter().map(|it| it.outcome).collect();
    assert_eq!(outcomes, [Outcome::Kept, Outcome::Reused], "{:?}", runs(&desk));
}

/// A script that can use what the crate `cc` has for the variables, which takes a copy of all of them.
fn with_cc(script: &str, more: &[(&str, &str)]) -> Desk {
    let file = |name: &str| format!("{DOWNLOADS}/cc-1.0.0/{name}");
    let library = "pub mod build_env {\n    pub struct EnvSnapshot(pub Vec<(String, String)>);\n    \
        impl EnvSnapshot {\n        pub fn capture() -> Self {\n            Self(std::env::vars().collect())\n        }\n    \
        }\n}\n";
    let cc = [(&*file("Cargo.toml"), &*package("cc", "")), (&file("src/lib.rs"), library)];
    with(script, &[&cc, more].concat())
}

/// What the journal says of the last script after a build in a new worktree with these variables.
fn build_with(desk: &Desk, name: &str, variables: &[(&str, &str)]) -> Outcome {
    let worktree = desk.worktree(name);
    let mut cargo = worktree.cargo("build");
    // The same for all of them, because it is one more variable.
    cargo.env("CHISPA_COMPILED", desk.path("compiled")).envs(variables.iter().copied());
    let done = cargo.output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    runs(desk).pop().expect("a script ran").outcome
}

/// The crate `cc` takes all the variables, to look for a few of them and to give them to the compilers that it runs.
#[test]
fn what_tells_one_session_from_another_does_not_count_for_cc() {
    let desk = with_cc(
        r#"
        let all = cc::build_env::EnvSnapshot::capture().0;
        let found = |name: &str| all.iter().find(|it| it.0 == name).map(|it| it.1.clone());
        words(found("CFLAGS"));
        let status = Command::new("cc").env_clear().envs(all).args(["-c", "src/native.c", "-o"]).arg(out("native.o")).status();
        assert!(status.unwrap().success());
        assert!(Command::new("ar").arg("cq").arg(out("libnative.a")).arg(out("native.o")).status().unwrap().success());
        "#,
        &[
            (&format!("{DEP}/Cargo.toml"), &package("dep", "[build-dependencies]\ncc = { path = '../cc-1.0.0' }")),
            (&format!("{DEP}/src/native.c"), "int f(void) { return 1; }\n"),
        ],
    );
    let build = |name: &str, variables: &[(&str, &str)]| build_with(&desk, name, variables);
    let path = std::env::var("PATH").unwrap();
    let mine = desk.path("mine");
    fs::create_dir(&mine).unwrap();
    let longer = format!("{}:{path}", mine.display());
    assert_eq!(build("one", &[("TERM_SESSION_ID", "1"), ("SHLVL", "1")]), Outcome::Kept);
    assert_eq!(build("two", &[("TERM_SESSION_ID", "2"), ("SHLVL", "2")]), Outcome::Reused);
    assert_eq!(build("three", &[("CFLAGS", "-O1"), ("SHLVL", "2")]), Outcome::Kept);
    // One of the project, with another value in each worktree. Neither the script nor Apple's tools have its name.
    assert_eq!(build("four", &[("MYAPP_WORKTREE", "4"), ("SHLVL", "2")]), Outcome::Reused);
    assert_eq!(build("seven", &[("MYAPP_WORKTREE", "7"), ("SHLVL", "2")]), Outcome::Reused);
    assert_eq!(build("eight", &[("LIBRARY_PATH", "/nowhere"), ("SHLVL", "2")]), Outcome::Kept);
    // The journal names it, and does not say how it was or is.
    let why = runs(&desk).pop().and_then(|it| it.why).unwrap_or_default();
    assert!(why.contains("the variable LIBRARY_PATH") && !why.contains("nowhere"), "{why}");
    // A path counts by what is found in it.
    assert_eq!(build("five", &[("PATH", &longer), ("SHLVL", "2")]), Outcome::Reused);
    symlink("/usr/bin/ar", mine.join("ar")).unwrap();
    assert_eq!(build("six", &[("PATH", &longer), ("SHLVL", "2")]), Outcome::Alone);
}

/// The crate `cc` looks in its copy for names that it puts together while it runs.
#[test]
fn a_variable_counts_for_whoever_makes_its_name_out_of_others() {
    let desk = with_cc(
        r#"
        let all = cc::build_env::EnvSnapshot::capture().0;
        let found = |name: String| all.iter().find(|it| it.0 == name).map(|it| it.1.clone());
        let package = std::env::var("CARGO_PKG_NAME").unwrap().to_uppercase();
        words((found(format!("{package}_MODE")), found("myapp_mode".to_uppercase())));
        "#,
        &[
            (&format!("{DEP}/Cargo.toml"), &package("depend", "[build-dependencies]\ncc = { path = '../cc-1.0.0' }")),
            ("tool/Cargo.toml", &package("tool", &format!("[dependencies]\ndepend = {{ path = '../{DEP}' }}"))),
            ("tool/src/main.rs", "fn main() {}\n"),
        ],
    );
    let build = |name: &str, variables: &[(&str, &str)]| build_with(&desk, name, variables);
    assert_eq!(build("one", &[]), Outcome::Kept);
    // Apple's compiler has the names of all characters, and with them more words than one would think: `OTHERS` is
    // there.
    assert_eq!(build("two", &[("NEIGHBOURS_MODE", "1")]), Outcome::Reused);
    assert_eq!(build("three", &[("DEPEND_MODE", "1")]), Outcome::Kept);
    assert_eq!(build("four", &[("MYAPP_MODE", "1")]), Outcome::Kept);
}

#[test]
fn a_build_that_is_stopped_leaves_nothing_wrong() {
    let desk = desk(
        r#"
        words("half");
        if var("SLOW").is_ok() {
            fs::write(out("started"), "").unwrap();
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
        words("whole");
        "#,
    );
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let mut cargo = one.cargo("build");
    std::os::unix::process::CommandExt::process_group(&mut cargo, 0);
    let mut cargo = cargo.env("SLOW", "1").env("CHISPA_COMPILED", desk.path("compiled")).spawn().unwrap();
    let target = one.path.join("target");
    wait_for(|| homes(&target, "dep").iter().any(|it| it.join("out/started").exists()));
    // As Ctrl-C, but whatever a script leaves behind does not mind that one.
    Command::new("kill").args(["-TERM", "--", &format!("-{}", cargo.id())]).status().unwrap();
    assert!(!cargo.wait().unwrap().success());
    assert!(two.build("build").has("script"));
    assert_eq!(two.output("tool"), "\"whole\"\n");
    one.build("build");
    assert_eq!(one.output("tool"), "\"whole\"\n");
}

/// The start of a script that looks for something from the folder of its worktree.
const FROM_THE_WORKTREE: &str = r#"
    let own = out("");
    let target = own.ancestors().find(|it| it.ends_with("target")).unwrap();
    let from_here = |path: &str| fs::read_to_string(target.with_file_name(path)).unwrap();
"#;

/// As whoever looks for a `.env` or a `VERSION` that is not in the workspace.
#[test]
fn what_is_above_a_worktree_depends_on_where_that_is() {
    let desk = desk(&format!("{FROM_THE_WORKTREE} words(from_here(\"../above.txt\"));"));
    fs::create_dir(desk.path("group")).unwrap();
    for (file, words) in [("above.txt", "hello"), ("group/above.txt", "bye")] {
        fs::write(desk.path(file), words).unwrap();
    }
    for (name, words, is_new) in [("one", "hello", true), ("two", "hello", false), ("group/three", "bye", true)] {
        let worktree = desk.worktree(name);
        if name.contains('/') {
            worktree.edit("tool/Cargo.toml", "'../", "'../../");
        }
        assert_eq!(worktree.build("build").has("script"), is_new, "{name}");
        assert_eq!(worktree.output("tool"), format!("{words:?}\n"), "{name}");
    }
}

#[test]
fn what_is_next_to_a_workspace_is_another_one_in_each_worktree() {
    let script = format!("{FROM_THE_WORKTREE} words(from_here(\"../shared/words.txt\"));");
    let desk = within("rust/", &script, &[("shared/words.txt", "hello")]);
    let [one, two] = ["one", "two"].map(|name| {
        let mut worktree = desk.worktree(name);
        worktree.path.push("rust");
        worktree
    });
    two.write("../shared/words.txt", "bye");
    for (worktree, words) in [(&one, "hello"), (&two, "bye")] {
        assert!(worktree.build("build").has("script"));
        assert_eq!(worktree.output("tool"), format!("{words:?}\n"));
        assert!(why(&desk).starts_with("it looks at "), "{}", why(&desk));
    }
}
