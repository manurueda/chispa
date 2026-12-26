//! The compiler with which Cargo compiles the package. Many scripts ask for its version, or try whether it understands
//! something.
//!
//! What it is belongs to the name of the script, and so does the processor of this machine if the person wants all the
//! code to be for it. It reads what its words name, and a few variables.

use std::fs;
use std::path::Path;

use super::super::is_native;
use super::super::log::Start;
use super::super::looked::Looks;
use crate::arguments::{self, Reason, Request};
use crate::compiler;
use crate::inputs::Environment;
use crate::lookup::RUSTC_READS;

/// Options that do not name any file, by the names that `arguments` gives them.
const HARMLESS: &[&str] = &[
    "--allow",
    "--cap-lints",
    "--cfg",
    "--check-cfg",
    "--crate-name",
    "--crate-type",
    "--deny",
    "--edition",
    "--error-format",
    "--forbid",
    "--force-warn",
    "--json",
    "--remap-path-prefix",
    "--verbose",
    "--warn",
];

/// What it can make without a linker.
const MAKES: &[&str] = &["asm", "dep-info", "llvm-bc", "llvm-ir", "metadata", "mir", "obj"];

/// Words with which a source can bring in another file. The assembler does not mind capitals.
const BRING_IN: &[&str] = &["incbin", "include", "include_bytes", "include_str", "mod"];

/// What a script tells the compiler, or nothing if it starts something else. Cargo can have others in its place, as we
/// are, and well-behaved scripts start them as Cargo does.
pub(super) fn words<'a>(start: &'a Start, environment: &Environment) -> Option<&'a [String]> {
    let (mut program, mut words) = (&start.program, start.words.as_slice());
    for name in ["RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER"] {
        let is_there = environment.get(name).is_some_and(|it| it == program);
        // We know what Clippy and we do with a package that is not of the person, and nothing of any other.
        let is_known = |it: &str| it.starts_with("chispa") || it == "clippy-driver";
        let is_known = Path::new(program).file_name().and_then(|it| it.to_str()).is_some_and(is_known);
        if is_there && is_known {
            (program, words) = words.split_first()?;
        }
    }
    let is_the_compiler = environment.get("RUSTC").is_some_and(|it| it == program);
    // A script can have rustup choose another compiler, with a variable that it adds or takes away.
    (is_the_compiler && !compiler::may_be_rustup(program.as_ref(), environment)).then_some(words)
}

/// Adds what the compiler reads.
pub(super) fn follow(words: &[String], folder: &Path, looks: &mut Looks) -> Result<(), Reason> {
    RUSTC_READS.iter().for_each(|it| looks.asks_for(it));
    let has_processor = is_native(looks.environment);
    if matches!(arguments::parse(words), Ok(Request::Question(it)) if has_processor || !it.is_native) {
        return Ok(());
    }
    // Both say where the results go, and Cargo only says it in one way.
    let words: Vec<_> = words.iter().map(|it| if it == "-o" { "--out-dir".into() } else { it.clone() }).collect();
    let machine = |name: &str| looks.environment.get(name).map_or("", |it| it);
    let (mut target, mut output) = (machine("HOST"), ".");
    let (mut sources, mut emitted) = (Vec::new(), Vec::new());
    for option in arguments::split(&words)? {
        match option.name {
            "" => sources.push(option.value),
            "--emit" => emitted.extend(option.value.split(',')),
            "--out-dir" => output = option.value,
            "--target" => target = arguments::built_in(option.value)?,
            "-C" if has_processor && arguments::is_native(option.value) => {}
            "-C" => _ = arguments::codegen(option.value)?,
            "-Z" => arguments::unstable(option.value)?,
            name if HARMLESS.contains(&name) => {}
            name => return Err(format!("it runs rustc with {name}")),
        }
    }
    if emitted.is_empty() || emitted.iter().any(|it| !MAKES.contains(it)) {
        return Err("it links something with rustc".into());
    }
    // The name of the script has the standard library of this one, and of no other.
    if target != machine("TARGET") {
        return Err(format!("it compiles something for {target}"));
    }
    looks.writes(output, folder)?;
    // What comes from standard input is what the script says there.
    sources.into_iter().filter(|it| *it != "-").try_for_each(|it| reads(it, folder, looks))
}

fn brings_in(word: &str) -> bool {
    BRING_IN.iter().any(|it| it.eq_ignore_ascii_case(word))
}

/// Whether a line is only a comment. After the end of a longer one, or in a text that goes on from another line, what
/// looks like one can have more behind it.
fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with("//") && !line.contains("*/") && !line.contains('\\')
}

/// Adds a source and the variables for which it asks. The compiler only writes them down for whoever wants to know.
fn reads(source: &str, folder: &Path, looks: &mut Looks) -> Result<(), Reason> {
    looks.reads(source, folder)?;
    let unknown = || format!("nobody knows what {source} brings in");
    let text = fs::read_to_string(folder.join(source)).map_err(|_| unknown())?;
    // The probes of proc-macro2 and others say "Include in sccache cache key" there.
    let text = text.lines().filter(|it| !is_comment(it)).collect::<Vec<_>>().join("\n");
    if text.split(|it: char| it != '_' && !it.is_alphanumeric()).any(brings_in) {
        return Err(unknown());
    }
    for after in text.split("env").skip(1) {
        // If not, it is no question to the compiler.
        let Some(asked) = after.trim_start().strip_prefix('!') else { continue };
        let name = asked.trim_start().strip_prefix("(\"").and_then(|it| it.split('"').next());
        looks.asks_for(name.filter(|it| !it.contains('\\')).ok_or_else(unknown)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::super::super::bench::{Bench, OTHER, OUT, ran, start};
    use super::super::super::log::Acts;
    use super::super::super::looked::Looked;
    use super::*;

    const RUSTC: &str = "/rust/bin/rustc";

    /// Whether we answer for what a script tells a program, with other names for its directories.
    fn follow(bench: &Bench, program: &str, words: &str, more: &[(&str, &str)]) -> Result<Looked, Reason> {
        let (own, other) = (bench.text(&format!("one/{OUT}")), bench.text(&format!("one/{OTHER}")));
        let start = start(program, &words.replace("OUT", &own).replace("OTHER", &other));
        let acts = Acts { starts: vec![start], ..Acts::default() };
        bench.at("one", more, |places, here| Looked::take(&ran(Acts::default()), &acts, places, here).map(|it| it.0))
    }

    #[test]
    fn questions_and_probes_are_understood() {
        let bench = Bench::new();
        for words in [
            "--version",
            "-vV",
            "--version --verbose",
            "--crate-name probe --edition=2021 --crate-type=lib --emit=metadata --out-dir OUT src/lib.rs",
            "--target aarch64-apple-darwin --emit dep-info,metadata --cap-lints allow --out-dir OUT -",
            "--emit=llvm-ir --cfg a --check-cfg=cfg(b) -o OUT/a.ll src/lib.rs",
            // With what somebody has in RUSTFLAGS.
            "--emit=metadata --out-dir OUT -C opt-level=2 -Clinker=x -Zshare-generics=y -Awarnings src/lib.rs",
            "--print cfg --target wasm32-unknown-unknown",
        ] {
            assert!(follow(&bench, RUSTC, words, &[]).is_ok(), "{words}: {:?}", follow(&bench, RUSTC, words, &[]));
        }
    }

    #[test]
    fn the_processor_of_this_machine_is_only_for_scripts_that_have_it_in_their_name() {
        let bench = Bench::new();
        for words in
            ["--print cfg -C target-cpu=native", "--emit=metadata --out-dir OUT -Ctarget-cpu=native src/lib.rs"]
        {
            assert!(follow(&bench, RUSTC, words, &[]).is_err(), "{words}");
            for flags in ["-Ctarget-cpu=native", "-Copt-level=2\x1f-C\x1ftarget-cpu=native"] {
                let flags = ("CARGO_ENCODED_RUSTFLAGS", flags);
                assert!(follow(&bench, RUSTC, words, &[flags]).is_ok(), "{words} with {flags:?}");
            }
            assert!(follow(&bench, RUSTC, words, &[("CARGO_ENCODED_RUSTFLAGS", "-Ctarget-cpu=apple-m1")]).is_err());
        }
    }

    #[test]
    fn nobody_answers_for_the_rest() {
        let bench = Bench::new();
        for (words, reason) in [
            ("--crate-type=lib --out-dir OUT src/lib.rs", "it links something"),
            ("--emit=metadata,link --out-dir OUT src/lib.rs", "it links something"),
            ("--emit=metadata src/lib.rs", "it writes in"),
            ("--emit=metadata --out-dir OTHER src/lib.rs", "it writes in"),
            ("--emit=metadata --out-dir OUT --target /m.json src/lib.rs", "/m.json"),
            ("--emit=metadata --out-dir OUT --target=/m.json src/lib.rs", "/m.json"),
            ("--emit=link --emit=metadata --out-dir OUT src/lib.rs", "it links something"),
            ("--emit=metadata --out-dir OUT --target wasm32-unknown-unknown src/lib.rs", "for wasm32"),
            ("--emit=metadata --out-dir OUT -C profile-use=x src/lib.rs", "-Cprofile-use"),
            ("--emit=metadata --out-dir OUT -Zself-profile=x src/lib.rs", "-Zself-profile"),
            ("--emit=metadata --out-dir OUT --extern a=b src/lib.rs", "--extern"),
            ("--emit=metadata --out-dir OUT @words", "@words"),
        ] {
            let why = follow(&bench, RUSTC, words, &[]).unwrap_err();
            assert!(why.contains(reason), "{words}: {why}");
        }
        assert!(follow(&bench, "/bin/ls", "--version", &[]).is_err(), "it is not the compiler of Cargo");
    }

    #[test]
    fn a_source_of_a_probe_and_the_variables_of_the_compiler_count() {
        let bench = Bench::new();
        // What it asks when it runs does not matter, because nobody runs it.
        let text = "// A modern one.\nfn f() { std::env::args(); }\n    // Include in sccache cache key.\n\
                    const _: Option<&str> = option_env! (\"MODE\");\n";
        bench.write("probe.rs", text);
        std::thread::sleep(std::time::Duration::from_millis(20));
        let words = format!("--emit=metadata --out-dir OUT {}", bench.text("probe.rs"));
        let looked = follow(&bench, RUSTC, &words, &[]).unwrap();
        let state = |more: &[(&str, &str)]| bench.at("two", more, |places, here| looked.state(places, here));
        let before = state(&[]);
        assert_eq!(state(&[("SOMETHING", "1")]), before);
        for variable in ["RUSTC_BOOTSTRAP", "RUSTC_OVERRIDE_VERSION_STRING", "MODE"] {
            assert_ne!(state(&[(variable, "1")]), before, "{variable}");
        }
        bench.write("probe.rs", "2");
        assert_ne!(state(&[]), before);
    }

    #[test]
    fn a_probe_that_brings_in_more_is_not_followed() {
        let bench = Bench::new();
        for text in [
            "include!(\"/a.rs\");",
            "include_str!(\"/a\")",
            "global_asm!(\".incbin \\\"/a\\\"\");",
            "global_asm!(\".INCLUDE \\\"/a\\\"\");",
            "mod a;",
            "pub(crate) mod\ta;",
            "env!(concat!(\"A\", \"B\"))",
            "env!(\"\\x41\")",
            "option_env !(concat!(\"A\", \"B\"))",
            // These lines are no comments, whatever they look like.
            "/*\n// */ mod a;",
            "global_asm!(\"nop\n// \\n.include \\\"/a\\\"\");",
        ] {
            bench.write(&format!("one/{OUT}/probe.rs"), text);
            let why = follow(&bench, RUSTC, "--emit=metadata --out-dir OUT OUT/probe.rs", &[]).unwrap_err();
            assert!(why.contains("nobody knows what") && why.contains("probe.rs brings in"), "{text}: {why}");
        }
    }

    #[test]
    fn only_rustup_knows_what_it_starts_for_a_script() {
        let bench = Bench::new();
        ["compiler/rustc", "rustup/rustup", "unclear/rustc"].iter().for_each(|it| bench.program(it));
        symlink("rustup", bench.path("rustup/rustc")).unwrap();
        symlink("rustup", bench.path("unclear/rustup")).unwrap();
        let is_known = |folder: &str| {
            let environment = bench.environment("one", &[("RUSTC", "rustc"), ("PATH", &bench.text(folder))]);
            words(&start("rustc", "--version"), &environment).is_some()
        };
        assert!(is_known("compiler"));
        assert!(!is_known("rustup"), "the script can have it choose another toolchain");
        assert!(!is_known("unclear"), "nobody can tell whether it is rustup");
    }

    #[test]
    fn a_compiler_behind_ours_is_the_same_one() {
        let bench = Bench::new();
        let ours = [("RUSTC_WRAPPER", "/bin/chispa")];
        let both = [("RUSTC_WRAPPER", "/bin/chispa"), ("RUSTC_WORKSPACE_WRAPPER", "/rust/bin/clippy-driver")];
        assert!(follow(&bench, "/bin/chispa", &format!("{RUSTC} --version"), &ours).is_ok());
        let words = format!("/rust/bin/clippy-driver {RUSTC} --version");
        assert!(follow(&bench, "/bin/chispa", &words, &both).is_ok());
        // One that we do not know could do anything, and so could another one with our name.
        bench.program("tools/chispa");
        let another = bench.text("tools/chispa");
        for (program, environment) in [("/bin/echo", [("RUSTC_WRAPPER", "/bin/echo")]), (&*another, ours)] {
            assert!(follow(&bench, program, &format!("{RUSTC} --version"), &environment).is_err(), "{program}");
        }
    }
}
