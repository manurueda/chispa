//! What Cargo asks the compiler before it compiles anything: its version, its targets and its settings.
//!
//! It asks half a dozen times in every new target directory. The answers only depend on the compiler, and
//! starting it takes longer than everything we do.

use std::fs::{self, DirBuilder, File};
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::process::{self, Command, Stdio};

use chispa_store::{Digest, Store};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::arguments::{Question, Reason};
use crate::cache::Cache;
use crate::clippy;
use crate::compiler::Compiler;
use crate::inputs::Environment;
use crate::key::Key;
use crate::lookup::RUSTC_READS;
use crate::{room, sys, toolchain};

/// Has a compiler make something for the processor of this machine. An empty crate has no code, but with `--test` it
/// gets the program that runs its tests. Each function there says for which processor it is, and what LLVM may use.
const FOR_THIS_PROCESSOR: &str = "- --crate-name ___ --test --emit=llvm-ir=- -C target-cpu=native";

#[derive(Serialize, Deserialize)]
struct Answer {
    stdout: String,
    stderr: String,
}

/// Gives the answer to a question. It is an error if there is none that we can keep, and then nothing has
/// been said.
pub(crate) fn answer(
    compiler: &Compiler,
    args: &[String],
    asked: &Question,
    environment: &Environment,
    cache: &Cache,
) -> Result<(), Reason> {
    if args.iter().any(|it| it == "-") && !is_input_empty().unwrap_or(false) {
        return Err("the question comes with a source".into());
    }
    let target = asked.target.as_deref();
    toolchain::has(target, environment)?;
    let toolchain = toolchain::of(&compiler.program, target, &cache.store)?.identity;
    let mut key = name(compiler, toolchain, args, environment);
    if asked.is_native {
        key.add("processor", &processor(compiler, toolchain, target, cache)?.to_string());
    }
    let answer = remembered(key, &cache.store, || ask(compiler.command().args(args)))?;
    let _ = io::stderr().write_all(answer.stderr.as_bytes());
    io::stdout().write_all(answer.stdout.as_bytes()).map_err(|error| format!("nobody listens: {error}"))
}

/// What decides the answer, but for the processor of this machine.
fn name(compiler: &Compiler, toolchain: Digest, args: &[String], environment: &Environment) -> Key {
    let mut key = Key::new("question");
    key.add("compiler", &toolchain.to_string());
    // Some answers have the directory of the compiler in them.
    key.add("path", &compiler.program.to_string_lossy());
    args.iter().for_each(|it| key.add("argument", it));
    for name in RUSTC_READS.iter().chain(clippy::READS.iter().filter(|_| compiler.is_clippy())) {
        if let Some(value) = environment.get(*name) {
            key.add(name, value);
        }
    }
    key
}

/// Which processor `-C target-cpu=native` means here, in the words that LLVM gets from this compiler.
pub(crate) fn processor(
    compiler: &Compiler,
    toolchain: Digest,
    target: Option<&str>,
    cache: &Cache,
) -> Result<Digest, Reason> {
    let start = sys::start().map_err(|error| format!("nobody says since when this machine runs: {error}"))?;
    processor_since(&start, compiler, toolchain, target, cache)
}

/// The compiler says it once after each start of the machine. Nobody changes the processor of one that runs, but after
/// that the cache can be on another one.
fn processor_since(
    start: &str,
    compiler: &Compiler,
    toolchain: Digest,
    target: Option<&str>,
    cache: &Cache,
) -> Result<Digest, Reason> {
    let mut key = Key::new("processor");
    key.add("compiler", &toolchain.to_string());
    key.add("target", target.unwrap_or_default());
    key.add("start", start);
    let said: String = remembered(key, &cache.store, || {
        let code = code_for_this_processor(compiler, target, cache)?.stdout;
        let said: Vec<_> = code.lines().filter(|it| it.starts_with("attributes ")).collect();
        let is_there = said.iter().any(|it| it.contains("\"target-cpu\"="));
        is_there.then(|| said.join("\n")).ok_or("the compiler does not say which processor this is".into())
    })?;
    Ok(Digest::of(said.as_bytes()))
}

fn code_for_this_processor(compiler: &Compiler, target: Option<&str>, cache: &Cache) -> Result<Answer, Reason> {
    // rustc has files there before it says anything, and otherwise that would be next to the sources.
    let folder = cache.root.join(format!("{}processor-{}", room::CLEARED, process::id()));
    let made = DirBuilder::new().recursive(true).mode(0o700).create(&folder);
    made.map_err(|error| format!("{} cannot be made: {error}", folder.display()))?;
    let mut command = compiler.command();
    command.args(FOR_THIS_PROCESSOR.split(' ')).arg("--out-dir").arg(&folder);
    let answer = ask(command.args(target.into_iter().flat_map(|it| ["--target", it])));
    let _ = fs::remove_dir_all(&folder);
    answer
}

/// What somebody said to this before. If nobody has, asks and writes it down.
fn remembered<T: Serialize + DeserializeOwned>(
    key: Key,
    store: &Store,
    ask: impl FnOnce() -> Result<T, Reason>,
) -> Result<T, Reason> {
    let key = key.digest();
    if let Some(known) = store.records(&key).into_iter().next() {
        return Ok(known);
    }
    let said = ask()?;
    let _ = store.record(&key, &said, &[]);
    Ok(said)
}

fn ask(compiler: &mut Command) -> Result<Answer, Reason> {
    let output = compiler.stdin(Stdio::null()).output();
    let output = output.map_err(|error| format!("the compiler did not start: {error}"))?;
    if !output.status.success() {
        return Err("the compiler has no answer".into());
    }
    let text = |bytes| String::from_utf8(bytes).map_err(|_| "the answer is not text");
    Ok(Answer { stdout: text(output.stdout)?, stderr: text(output.stderr)? })
}

/// Whether our input is the one that is always empty, which is what Cargo gives.
fn is_input_empty() -> io::Result<bool> {
    let input = File::from(io::stdin().as_fd().try_clone_to_owned()?).metadata()?;
    Ok(input.rdev() == fs::metadata("/dev/null")?.rdev())
}

#[cfg(test)]
mod tests {
    use chispa_process::write_script;
    use tempfile::TempDir;

    use super::*;

    /// A cache, and a compiler that somebody can teach to say something else.
    struct Desk {
        dir: TempDir,
        cache: Cache,
        compiler: Compiler,
    }

    impl Desk {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let cache = Cache::open(dir.path(), dir.path()).unwrap();
            let program = dir.path().join("rustc").display().to_string();
            Self { dir, cache, compiler: compiler(&program) }
        }

        fn teach(&self, words: &str) {
            write_script(&self.compiler.program, &format!("#!/bin/sh\ncat <<'END'\n{words}\nEND\n")).unwrap();
        }

        fn processor(&self, start: &str, target: Option<&str>) -> Result<Digest, Reason> {
            processor_since(start, &self.compiler, Digest::of(b""), target, &self.cache)
        }
    }

    fn compiler(program: &str) -> Compiler {
        Compiler::split(&[program.into()]).unwrap().0
    }

    fn code_for(processor: &str) -> String {
        format!("target triple = \"x\"\nattributes #0 = {{ uwtable \"target-cpu\"=\"{processor}\" }}")
    }

    #[test]
    fn a_compiler_is_asked_once_until_somebody_changes_it() {
        let desk = Desk::new();
        let (tools, log) = (desk.dir.path().join("tools"), desk.dir.path().join("log"));
        let install = |release: &str| {
            let more = format!("# {release}\necho \"$@\" >> '{}'", log.display());
            toolchain::testing::compiler(&tools, &more)
        };
        let compiler = compiler(&install("the first one").display().to_string());
        let times_asked = || {
            let args = ["--print=sysroot".to_owned()];
            answer(&compiler, &args, &Question::default(), &Environment::new(), &desk.cache).unwrap();
            fs::read_to_string(&log).unwrap().lines().filter(|it| *it == args[0]).count()
        };
        assert_eq!([times_asked(), times_asked()], [1, 1]);
        install("the second one");
        assert_eq!([times_asked(), times_asked()], [2, 2], "it is another one in the same place");
    }

    /// Whoever gets the answer to something else builds with what is not true.
    #[test]
    fn whatever_can_change_an_answer_makes_another_question() {
        let of = |program: &[&str], args: &[&str], variables: &[(&str, &str)]| {
            let words = |all: &[&str]| all.iter().map(|it| it.to_string()).collect::<Vec<_>>();
            let compiler = Compiler::split(&words(program)).unwrap().0;
            let environment = variables.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
            name(&compiler, Digest::of(b"the same"), &words(args), &environment).digest()
        };
        let (rustc, clippy) = (["/one/rustc"], ["/one/clippy-driver", "rustc"]);
        let usual = of(&rustc, &["--print=cfg", "-Copt-level=3"], &[]);
        assert_eq!(of(&rustc, &["--print=cfg", "-Copt-level=3"], &[("EDITOR", "vi")]), usual);
        assert_ne!(of(&["/two/rustc"], &["--print=cfg", "-Copt-level=3"], &[]), usual);
        assert_ne!(of(&rustc, &["--print=sysroot", "-Copt-level=3"], &[]), usual);
        assert_ne!(of(&rustc, &["--print=cfg", "-Copt-level=0"], &[]), usual);
        let last = RUSTC_READS[RUSTC_READS.len() - 1];
        assert_ne!(of(&rustc, &["--print=cfg", "-Copt-level=3"], &[(last, "1")]), usual);
        let told = [("CLIPPY_ARGS", "-Wclippy::all")];
        assert_ne!(of(&clippy, &["-vV"], &told), of(&clippy, &["-vV"], &[]));
        assert_eq!(of(&rustc, &["-vV"], &told), of(&rustc, &["-vV"], &[]), "only Clippy reads that");
    }

    /// Whoever updates Rust finds out here whether it still says so.
    #[test]
    fn a_compiler_says_what_it_takes_for_the_processor_of_this_machine() {
        let desk = Desk { compiler: compiler("rustc"), ..Desk::new() };
        let code = code_for_this_processor(&desk.compiler, None, &desk.cache).unwrap().stdout;
        let processor = code.split("\"target-cpu\"=\"").nth(1).and_then(|it| it.split('"').next()).unwrap();
        assert_ne!(processor, "native", "that is the question");
        // Without the option it does not count on this one.
        assert!(!cfg!(target_arch = "x86_64") || code.contains("+sse4.2"), "{code}");
        let [one, two] = ["on Monday", "on Tuesday"].map(|start| desk.processor(start, None).unwrap());
        assert_eq!(one, two, "it says the same every time");
        let is_ours =
            |it: io::Result<fs::DirEntry>| it.unwrap().file_name().to_string_lossy().starts_with(room::CLEARED);
        assert!(!fs::read_dir(desk.dir.path()).unwrap().any(is_ours), "it leaves nothing");
    }

    #[test]
    fn the_compiler_says_which_processor_it_is_once_after_each_start() {
        let desk = Desk::new();
        desk.teach(&code_for("m1"));
        let m1 = desk.processor("on Monday", None).unwrap();
        desk.teach(&code_for("m2"));
        assert_eq!(desk.processor("on Monday", None).unwrap(), m1, "nobody asks again");
        let m2 = desk.processor("on Tuesday", None).unwrap();
        assert_ne!(m2, m1, "somebody has moved the cache to another machine");
        assert_eq!(desk.processor("on Monday", Some("aarch64-apple-darwin")).unwrap(), m2, "that is another question");
        let another = processor_since("on Monday", &desk.compiler, Digest::of(b"another"), None, &desk.cache);
        assert_eq!(another.unwrap(), m2, "another compiler may take it for another one");
    }

    #[test]
    fn a_compiler_that_says_nothing_of_the_processor_is_not_believed() {
        let desk = Desk::new();
        desk.teach("target triple = \"x\"\nattributes #0 = { uwtable }");
        assert!(desk.processor("on Monday", None).is_err());
        desk.teach(&code_for("m1"));
        assert!(desk.processor("on Monday", None).is_ok(), "nobody wrote that down");
    }
}
