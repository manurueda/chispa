//! Other tools that call Cargo, each one as it does it. With us they get what they get without us: how it ends, what it
//! says, what is in the target directory afterwards, and what changes in the sources. What we do not understand is left
//! alone, and the journal says it. People get the same too, wherever Cargo builds and whatever crate it is about.
//!
//! How each of them calls Cargo was read in its code, and `docs/supported.md` says where. The tools themselves have to
//! be installed, so they run once a week, with `scripts/try_tools.py`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_cache::{Entry, Journal, Outcome};

use crate::desk::{DOWNLOADS, Desk, Worktree, files, host, is_before, package, shares_everything};

/// What rust-analyzer has Cargo do each time that somebody saves.
const SAVED: &str =
    "check --workspace --message-format=json --manifest-path <here>/Cargo.toml --keep-going --all-targets";

/// Our own program, for a tool that has us start after it.
const US: (&str, &str) = ("US", env!("CARGO_BIN_EXE_chispa-rustc"));

/// Our files in the target directory have the name of a crate, and then one of these.
const OURS: [&str; 9] =
    [".chispa", ".kept/", ".lender", ".link/", ".linked", ".looked", ".objects.a", ".summaries", ".watched"];

/// `leaf` has a benchmark, a test in its documentation, and something that `cargo fix` knows how to mend.
fn desk() -> Desk {
    Desk::with(&[
        (
            "leaf/Cargo.toml",
            "[package]\nname = 'leaf'\nversion = '0.1.0'\nedition = '2021'\ndescription = 'A leaf'\nlicense = 'MIT'\n\n\
             [[bench]]\nname = 'speed'\nharness = false\n",
        ),
        ("leaf/benches/speed.rs", "fn main() {\n    println!(\"{:?}\", leaf::largest(&[1, 2]));\n}\n"),
        (
            "leaf/src/parser.rs",
            "/// The largest one.\n///\n/// ```\n/// assert_eq!(leaf::largest(&[1, 2]), Some(2));\n/// ```\n\
             pub fn largest(xs: &[u64]) -> Option<u64> {\n    let mut all = xs.iter().copied();\n    all.max()\n}\n",
        ),
    ])
}

/// A crate of each kind: a member, one with what a build script writes, one that `cargo vendor` has left there, one
/// next to the worktrees, and one that Cargo has downloaded.
const KINDS: [&str; 5] = ["leaf", "generated", "vendored", "outside", "downloaded"];

/// `tool` calls a function of each of them in a wrong way, and rustc shows where that function is.
fn desk_with_mistakes() -> Desk {
    let calls = KINDS.map(|it| format!("    {it}::this_file(1);\n")).concat();
    let needs = format!(
        "[dependencies]\nleaf.path = '../leaf'\ngenerated.path = '../generated'\nvendored = '1'\n\
         outside.path = '../../outside'\ndownloaded.path = '../{DOWNLOADS}/downloaded'"
    );
    let function = "pub fn this_file() -> &'static str {\n    file!()\n}\n";
    let script = "fn main() {\n    let out = std::env::var(\"OUT_DIR\").unwrap();\n    \
        std::fs::copy(\"function.rs\", out + \"/table.rs\").unwrap();\n}\n";
    let desk = Desk::with(&[
        ("tool/Cargo.toml", &package("tool", &needs)),
        ("tool/src/main.rs", &format!("fn main() {{\n{calls}}}\n")),
        ("generated/build.rs", script),
        ("generated/function.rs", function),
        (".cargo/config.toml", "[source.crates-io]\nreplace-with = 'here'\n\n[source.here]\ndirectory = 'vendor'\n"),
        ("vendor/vendored/.cargo-checksum.json", "{\"files\":{}}"),
    ]);
    for (name, folder) in [("vendored", "vendor"), ("outside", ".."), ("downloaded", DOWNLOADS)] {
        desk.write(&format!("{folder}/{name}/Cargo.toml"), &package(name, ""));
        desk.write(&format!("{folder}/{name}/src/lib.rs"), function);
    }
    desk.commit();
    desk
}

/// Three worktrees of the same commit. In the first one nobody knows us, and the others come after it, one by one.
/// Their names are all as long, because in the assembly for a Mac there are numbers that depend on that.
struct Worktrees<'a> {
    desk: &'a Desk,
    without: Worktree<'a>,
    with: [Worktree<'a>; 2],
}

impl<'a> Worktrees<'a> {
    fn new(desk: &'a Desk) -> Self {
        Self { desk, without: desk.worktree("not"), with: ["one", "two"].map(|it| desk.worktree(it)) }
    }

    /// Has Cargo do the same in all of them, with these variables. All get the same, and this is it.
    #[track_caller]
    fn call(&self, words: &str, variables: &[(&str, &str)]) -> Vec<String> {
        let call = |worktree: &Worktree, with_us: bool| {
            let mut cargo = worktree.cargo(&words.replace("<here>", worktree.path.to_str().unwrap()));
            if with_us {
                cargo.env(US.0, US.1);
            } else {
                cargo.env_remove("RUSTC_WRAPPER");
            }
            gets(worktree, cargo.envs(variables.iter().copied()))
        };
        let expected = call(&self.without, false);
        for worktree in &self.with {
            assert_same(words, &expected, &call(worktree, true));
        }
        expected
    }

    fn edit(&self, file: &str, from: &str, to: &str) {
        [&self.without, &self.with[0], &self.with[1]].iter().for_each(|it| it.edit(file, from, to));
    }

    /// What the journal says of a crate the last time in each of the worktrees that know us.
    fn last(&self, what: &str) -> [Entry; 2] {
        let entries = Journal::new(&self.desk.path("cache")).entries();
        self.with.each_ref().map(|worktree| {
            let is_it = |it: &&Entry| it.what == what && it.here == worktree.path;
            entries.iter().rfind(is_it).unwrap().clone()
        })
    }

    /// Nobody can share what a tool has just had rustc make of a crate, and the journal says why.
    #[track_caller]
    fn is_left_alone(&self, what: &str, why: &str) {
        let last = self.last(what).map(|it| (it.outcome, it.unshared.unwrap_or_default()));
        assert_eq!(last, [(Outcome::Alone, why.to_owned()), (Outcome::Alone, why.to_owned())]);
    }
}

/// All that somebody gets who has Cargo do something in a worktree, line by line. Cargo does several things at once, so
/// in which order they come says nothing.
fn gets(worktree: &Worktree, cargo: &mut Command) -> Vec<String> {
    let built = worktree.run(cargo);
    let mut texts = vec![
        ("it works".to_owned(), built.success.to_string()),
        ("it says".to_owned(), without_times(&built.said)),
        ("it tells".to_owned(), without_times(&built.told)),
        ("it changes".to_owned(), changes(&worktree.path)),
    ];
    // Some questions need no target directory, and some have it next to the worktree.
    for place in ["/target", "-far", "-apart"] {
        let target = PathBuf::from(format!("{}{place}", worktree.path.display()));
        let left = if target.exists() { files(target.clone()) } else { Vec::new() };
        for file in left {
            let name = file.strip_prefix(&target).unwrap().to_str().unwrap();
            if !is_ours(name) && !name.contains("incremental/") {
                texts.push((format!("<here>{place}/{name}"), text(name, &file).unwrap_or_default()));
            }
        }
    }
    // rustdoc puts the pages of what a build script writes in folders with the whole path, without its first slash.
    let here = worktree.path.to_str().unwrap().trim_start_matches('/');
    let lines = |(from, text): (String, String)| {
        let from = from.replace(here, "<here>");
        let lines: Vec<_> = text.lines().map(|it| format!("{from}: {}", it.replace(here, "<here>"))).collect();
        [vec![from], lines].concat()
    };
    let mut lines: Vec<_> = texts.into_iter().flat_map(lines).collect();
    lines.sort_unstable();
    lines
}

/// Whether only we have a file, or only those who do not know us. On a Mac the objects of a program stay next to it,
/// because its debug information is there, and what comes from the store has all of them in one file.
fn is_ours(name: &str) -> bool {
    let is_object = cfg!(target_os = "macos") && name.ends_with(".o");
    is_object || OURS.iter().any(|it| name.contains(it))
}

/// What a file says, if it is a text and not one of those in which Cargo writes down which files it has seen, and which
/// compiler. rustdoc writes two pages again for each crate, with its name, and which one comes last is by chance.
fn text(name: &str, file: &Path) -> Option<String> {
    let is_of_cargo = name.contains("fingerprint") || name.ends_with(".rustc_info.json");
    let is_of_the_last = ["doc/help.html", "doc/settings.html"].contains(&name);
    String::from_utf8(fs::read(file).unwrap()).ok().filter(|_| !is_of_cargo && !is_of_the_last)
}

/// What git sees that is not as in the commit.
fn changes(worktree: &Path) -> String {
    let git = |args: &[&str]| chispa_process::command("git").args(args).current_dir(worktree).output().unwrap().stdout;
    String::from_utf8([git(&["status", "--porcelain"]), git(&["diff"])].concat()).unwrap()
}

/// What Cargo says, without how long anything took. When two compiles have the same warning, whoever comes later has a
/// duplicate, and that is by chance, so what Cargo adds about it says nothing.
fn without_times(text: &str) -> String {
    let is_time =
        |it: &str| it.trim_end_matches([';', ',']).strip_suffix('s').is_some_and(|it| it.parse::<f64>().is_ok());
    let line = |line: &str| {
        let words: Vec<_> = line.split(' ').map(|it| if is_time(it) { "<time>" } else { it }).collect();
        let line = words.join(" ");
        let counted = line.strip_prefix("warning: `").and_then(|it| it.split_once(" generated "));
        let line = counted.and_then(|(_, count)| count.split_once(" (")).map_or(&*line, |(_, why)| {
            // Only the last parentheses are about it.
            &line[..line.len() - why.len() - " (".len()]
        });
        line.to_owned() + "\n"
    };
    text.lines().map(line).collect()
}

/// Two worktrees got the same. If not, it says only what is different.
#[track_caller]
fn assert_same(words: &str, without: &[String], with: &[String]) {
    let only = |some: &[String], others: &[String]| {
        some.iter().filter(|it| others.binary_search(it).is_err()).cloned().collect::<Vec<_>>()
    };
    let (lost, new) = (only(without, with), only(with, without));
    assert!(without == with, "cargo {words}\nonly without us: {lost:#?}\nonly with us: {new:#?}");
}

#[test]
fn an_editor_gets_the_same() {
    let desk = desk();
    let worktrees = Worktrees::new(&desk);
    worktrees.call("metadata --format-version 1", &[]);
    // rust-analyzer needs the macros, and what the build scripts write, before it can understand the rest.
    if !is_before(89) {
        worktrees.call(
            "check --quiet --workspace --message-format=json --manifest-path <here>/Cargo.toml --keep-going \
             --compile-time-deps --all-targets -Zunstable-options",
            &[("__CARGO_TEST_CHANNEL_OVERRIDE_DO_NOT_USE_THIS", "nightly")],
        );
    }
    worktrees.call(SAVED, &[]);
    // Somebody has saved a program, and then a mistake.
    worktrees.call(
        "check -p path+file://<here>/app#0.1.0 --bin app --message-format=json --manifest-path <here>/Cargo.toml \
         --keep-going --all-targets",
        &[],
    );
    worktrees.edit("leaf/src/parser.rs", "Option<u64>", "Option<u32>");
    worktrees.call(SAVED, &[]);
    worktrees.edit("leaf/src/parser.rs", "Option<u32>", "Option<u64>");
    worktrees.call(SAVED, &[]);
}

#[test]
fn an_editor_and_a_terminal_use_what_the_other_has_compiled() {
    let desk = desk();
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    let editor = |worktree: &Worktree, more: &str| {
        let mut cargo = worktree.cargo(&(SAVED.replace("<here>", worktree.path.to_str().unwrap()) + more));
        cargo.env("CARGO_LOG", "cargo::core::compiler::fingerprint=info").env("RUSTUP_AUTO_INSTALL", "0");
        let built = worktree.run(cargo);
        assert!(built.success, "{}", built.said);
        built
    };
    one.build("check --workspace --all-targets");
    // The second time in a directory of its own, as somebody can ask it to, so that neither waits for the other.
    for more in ["", " --target-dir target/rust-analyzer"] {
        let compiled = editor(&two, more).compiled;
        assert!(!compiled.has("leaf"), "{more:?} {compiled:?}");
        let is_shared = !["generated", "mac", "mid", "tool"].iter().any(|it| compiled.has(it));
        assert!(is_shared || !shares_everything(), "{more:?} {compiled:?}");
    }
    // In the same worktree and the same directory there is nothing to ask us, whoever comes first.
    assert_eq!(editor(&one, "").started, 0);
    assert_eq!(two.run(two.cargo("check --workspace --all-targets")).started, 0);
}

#[test]
fn whoever_runs_the_tests_documents_measures_or_packs_gets_the_same() {
    let desk = desk();
    let worktrees = Worktrees::new(&desk);
    let elsewhere = format!("build --release -p tool --target {}", host());
    for words in [
        // nextest starts the tests itself, and so do rust-analyzer and cargo-llvm-cov.
        "test --no-run --message-format=json-render-diagnostics --workspace",
        "doc --workspace",
        "test --doc -p leaf",
        "bench -p leaf",
        // It builds what it has packed, and it is an error if a file more is there afterwards.
        "package -p leaf --allow-dirty",
        // For another machine Cargo has another folder.
        &elsewhere,
    ] {
        worktrees.call(words, &[]);
    }
}

/// Whoever uses a crate in a wrong way sees where it is, with its lines. Before 1.94 rustc does not find those of the
/// workspace, as `docs/architecture/sharing.md` has it.
#[test]
fn an_error_about_another_crate_is_the_same_wherever_cargo_builds() {
    if is_before(94) {
        return;
    }
    let desk = desk_with_mistakes();
    let worktrees = Worktrees::new(&desk);
    let machine = format!("--target {}", host());
    for place in [
        "",
        "--target-dir <here>-far",
        &machine,
        &format!("--target-dir <here>-far {machine}"),
        // `quick` builds there.
        &format!("--target-dir target/chispa {machine}"),
        "--release",
        "--profile fast --config profile.fast.inherits='dev'",
        "--config build.build-dir='<here>-apart'",
    ] {
        let lines = worktrees.call(&format!("check -p tool {place}"), &[]);
        let shown = lines.iter().filter(|it| it.ends_with(" | pub fn this_file() -> &'static str {"));
        assert_eq!(shown.count(), KINDS.len(), "{place}: {lines:#?}");
    }
}

#[test]
fn cargo_fix_changes_the_same() {
    let desk = desk();
    let worktrees = Worktrees::new(&desk);
    worktrees.call("fix -p leaf --lib --allow-dirty", &[]);
    for worktree in &worktrees.with {
        assert!(worktree.read("leaf/src/parser.rs").contains("let all"), "there was something to mend");
    }
    worktrees.call("fix --workspace --all-targets --allow-dirty", &[]);
}

/// On a Mac rustc leaves a folder with it next to the program then, and tells nobody.
#[test]
fn a_program_has_its_debug_information_if_only_rustc_was_asked_for_it() {
    let desk = desk();
    for name in ["one", "two"] {
        let worktree = desk.worktree(name);
        let built = worktree.run(worktree.cargo("build --release -p tool").env("RUSTFLAGS", "-C debuginfo=2"));
        assert!(built.success, "{}", built.said);
        let folder = worktree.path.join("target/release/tool.dSYM");
        assert_eq!(folder.is_dir(), cfg!(target_os = "macos"), "{name}");
    }
}

/// Each of these has rustc make something else than what Cargo asks for in a build.
#[test]
fn what_only_a_tool_asks_for_is_left_alone_and_the_journal_says_it() {
    let desk = desk();
    let worktrees = Worktrees::new(&desk);
    // cargo-show-asm.
    worktrees.call("rustc --message-format=json-render-diagnostics -p leaf --lib -- --emit asm -Cdebuginfo=2", &[]);
    worktrees.is_left_alone("leaf", "it emits asm");
    // maturin.
    worktrees.call("rustc --message-format=json-render-diagnostics -p mid --lib --crate-type cdylib", &[]);
    // That is as good as what a build makes, where we know the linker.
    let expected =
        if shares_everything() { [Outcome::Kept, Outcome::Reused] } else { [Outcome::Alone, Outcome::Alone] };
    assert_eq!(worktrees.last("mid").map(|it| it.outcome), expected);
    // cargo-expand starts us itself, and lets a stable compiler do this.
    let expand =
        "#!/bin/sh\ncase \" $* \" in *' -Zunpretty=expanded '*) export RUSTC_BOOTSTRAP=1 ;; esac\nexec $US \"$@\"\n";
    let expand = desk.program("expand", expand);
    worktrees.call(
        "rustc -p mid --lib --profile=check -- -o target/expanded -Zunpretty=expanded",
        &[("RUSTC_WRAPPER", expand.to_str().unwrap())],
    );
    worktrees.is_left_alone("mid", "unknown option -o");
    // The `dx` of Dioxus takes the place of rustc for the crates of the workspace, as Clippy does.
    let dx = desk.program("dx", "#!/bin/sh\nexec \"$@\"\n");
    worktrees.call("check -p mid", &[("RUSTC_WORKSPACE_WRAPPER", dx.to_str().unwrap())]);
    worktrees.is_left_alone("mid", "dx takes the place of rustc");
}

/// cargo-llvm-cov starts us itself too, adds its options for the crates of the workspace and waits.
#[test]
fn coverage_is_for_the_crates_of_the_workspace_and_the_others_are_shared() {
    let desk = desk();
    let worktrees = Worktrees::new(&desk);
    let coverage = "#!/bin/sh\ncase \" $* \" in *' --crate-name mid '*) set -- \"$@\" -Cinstrument-coverage ;; esac\n\
        $US \"$@\"\nexit $?\n";
    let coverage = desk.program("coverage", coverage);
    worktrees.call("build -p mid", &[("RUSTC_WRAPPER", coverage.to_str().unwrap())]);
    worktrees.is_left_alone("mid", "unknown option -Cinstrument-coverage");
    assert_eq!(worktrees.last("leaf").map(|it| it.outcome), [Outcome::Kept, Outcome::Reused]);
}
