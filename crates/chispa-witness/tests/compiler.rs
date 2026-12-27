//! Compilers whose macros do one thing, to see what the witness says about them.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

mod watched;

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use chispa_witness::{Blind, Closed, Compiled, Known, Seen, Witness, read_compiler};
use tempfile::TempDir;
use watched::{Trial, compile, fill, protect, set};

/// What each macro does. It starts in a folder with a few files, see `fill`.
const MACROS: &str = r#"
use std::os::unix::fs::{OpenOptionsExt, symlink};
use std::{env, fs, process, ptr, thread, time};

use proc_macro::TokenStream;

unsafe extern "C" {
    fn getaddrinfo(name: *const i8, service: *const i8, how: *const u8, found: *mut *mut u8) -> i32;
    fn tempnam(folder: *const i8, start: *const i8) -> *mut i8;
}

#[proc_macro]
pub fn act(what: TokenStream) -> TokenStream {
    match what.to_string().as_str() {
        "looks" => {
            let _ = (fs::read("file"), fs::read("none"), fs::read_dir("many"), fs::metadata("other"));
            let _ = (fs::read_link("link"), env::var("FLAVOUR"));
        }
        "writes" => fs::write("new", "").unwrap(),
        "makes_a_folder" => fs::create_dir("new").unwrap(),
        "removes" => fs::remove_file("file").unwrap(),
        "renames" => fs::rename("file", "new").unwrap(),
        "links" => symlink("file", "new").unwrap(),
        // The system does it too for somebody who only wants to read.
        "empties" => _ = fs::OpenOptions::new().read(true).custom_flags(0x400).open("file").unwrap(),
        "tidies_up" => {
            fs::write("new", "").unwrap();
            fs::remove_file("new").unwrap();
        }
        "goes_through_the_variables" => {
            let is_ours = |name: &str| name == "DYLD_INSERT_LIBRARIES" || name.starts_with("DYLD_CHISPA_");
            assert!(!env::vars().any(|(name, _)| is_ours(&name)));
        }
        "asks_for_the_date" => _ = time::SystemTime::now(),
        "looks_at_the_words" => _ = env::args(),
        "calls_what_nobody_knows" => _ = unsafe { tempnam(ptr::null(), ptr::null()) },
        "looks_for_a_machine" => unsafe {
            let mut found = ptr::null_mut();
            getaddrinfo(c"nowhere.invalid".as_ptr(), ptr::null(), ptr::null(), &mut found);
        },
        "runs_a_program" => _ = process::Command::new("/bin/echo").arg("hello").output().unwrap(),
        "waits" => {
            fs::read("file").unwrap();
            fs::write("waiting", "").unwrap();
            while fs::exists("waiting").unwrap() {
                thread::sleep(time::Duration::from_millis(5));
            }
            fs::read("other").unwrap();
        }
        _ => unreachable!(),
    }
    TokenStream::new()
}
"#;

/// Other macros, which do what nobody sees.
const ASKS_THE_KERNEL: &str = r#"
#[proc_macro]
pub fn act(_: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let pid: usize;
    unsafe { core::arch::asm!("svc #0x80", inout("x16") 20_usize => _, out("x0") pid) };
    assert_eq!(pid as u32, std::process::id());
    proc_macro::TokenStream::new()
}
"#;

/// A place to compile, with a folder for the macros to look at.
struct Desk {
    place: TempDir,
    witness: Witness,
    /// Where the compiler is.
    toolchain: PathBuf,
}

impl Desk {
    fn new() -> Self {
        let place = tempfile::tempdir().unwrap();
        fill(&place.path().join("folder"));
        let toolchain = Command::new("rustc").args(["--print", "sysroot"]).output().unwrap().stdout;
        let toolchain = PathBuf::from(String::from_utf8(toolchain).unwrap().trim());
        let witness = Witness::new(Path::new(env!("CARGO_TARGET_TMPDIR"))).unwrap();
        Self { place, witness, toolchain }
    }

    /// With the usual macros.
    fn with_macros() -> Self {
        let desk = Self::new();
        desk.make_macros(MACROS, &[]);
        desk
    }

    fn path(&self, name: &str) -> PathBuf {
        self.place.path().canonicalize().unwrap().join(name)
    }

    fn rustc(&self) -> PathBuf {
        self.toolchain.join("bin/rustc")
    }

    fn make_macros(&self, source: &str, more: &[&str]) {
        fs::write(self.path("mac.rs"), source).unwrap();
        let mut rustc = Command::new(self.rustc());
        rustc.args(["--edition=2024", "--crate-type=proc-macro", "--extern=proc_macro", "--out-dir"]);
        succeeds(rustc.arg(self.path("")).arg(self.path("mac.rs")).args(more));
    }

    /// The words with which a compiler finds the macros and does all this.
    fn words(&self, acts: &[&str], makes: &str) -> Vec<String> {
        let source: String = acts.iter().map(|it| format!("mac::act!({it});\n")).collect();
        fs::write(self.path("lib.rs"), source + "fn main() {}\n").unwrap();
        let path = |name: &str| self.path(name).to_str().unwrap().to_owned();
        let options = ["--edition=2024", "--crate-type=bin", "--crate-name=user", "-Awarnings", makes, "--out-dir"];
        let mut words: Vec<_> = options.map(str::to_owned).into();
        words.extend([path(""), format!("--extern=mac={}", path("libmac.dylib")), path("lib.rs")]);
        words
    }

    /// A compiler that is about to do all this.
    fn compiler(&self, acts: &[&str]) -> Command {
        let mut compiler = Command::new(self.rustc());
        compiler.current_dir(self.path("folder")).args(self.words(acts, "--emit=metadata"));
        compiler
    }

    /// Leaves in a folder which compiler the programs of a test have to start, for `compiler_in`.
    fn leave_a_compiler_in(&self, folder: &Path) {
        let words = self.words(&["looks"], "--emit=metadata").join("\n");
        fs::write(folder.join("words"), format!("{}\n{words}", self.rustc().display())).unwrap();
    }

    /// Runs something that starts a compiler, and says what its macros did.
    fn watch(&self, program: &mut Command, knows: &dyn Fn(&Closed) -> Option<Known>) -> Result<Compiled, Blind> {
        let log = self.path("log");
        self.witness.enter_compiler(program, &log).unwrap();
        succeeds(program);
        Ok(read_compiler(&log, knows)?.expect("we were there"))
    }

    /// What a macro looks at inside the folder, with paths that start there.
    fn seen(&self, act: &str) -> Seen {
        let seen = self.watch(&mut self.compiler(&[act]), &|_| None).unwrap().macros;
        let folder = self.path("folder");
        let below = |paths: BTreeSet<PathBuf>| -> BTreeSet<PathBuf> {
            paths.iter().filter_map(|it| it.strip_prefix(&folder).ok()).map(Path::to_path_buf).collect()
        };
        Seen {
            files: below(seen.files),
            folders: below(seen.folders),
            dated: below(seen.dated),
            links: below(seen.links),
            absent: below(seen.absent),
            written: below(seen.written),
            present: BTreeSet::new(),
            ..seen
        }
    }

    /// Why nobody can know what a macro does.
    fn blind(&self, act: &str) -> String {
        self.watch(&mut self.compiler(&[act]), &|_| None).expect_err("nobody can follow that").why
    }
}

#[track_caller]
fn succeeds(program: &mut Command) {
    let output = program.stdin(Stdio::null()).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn what_a_macro_looks_at_and_not_the_compiler() {
    let desk = Desk::with_macros();
    let seen = desk.seen("looks");
    assert_eq!((seen.files, seen.absent), (set(["file"]), set(["none"])));
    assert_eq!((seen.folders, seen.dated, seen.links), (set(["many"]), set(["other"]), set(["link"])));
    assert_eq!((seen.variables, seen.all_variables, seen.clock), (set(["FLAVOUR"]), set([]), false));
    assert_eq!((seen.written, seen.known), (set([]), set([])));

    let compiled = desk.watch(&mut desk.compiler(&["looks"]), &|_| None).unwrap();
    let macros = desk.path("libmac.dylib");
    assert!(compiled.macros.files.contains(&macros), "{compiled:?}");
    assert!(!compiled.macros.files.contains(&desk.path("lib.rs")), "the compiler says it itself: {compiled:?}");
    assert!(compiled.opened.contains(&macros) && compiled.started.is_empty(), "{compiled:?}");
}

#[test]
fn what_a_macro_changes() {
    let desk = Desk::with_macros();
    for (act, written) in [
        ("writes", set(["new"])),
        ("makes_a_folder", set(["new"])),
        ("removes", set(["file"])),
        ("renames", set(["file", "new"])),
        ("links", set(["new"])),
        ("empties", set(["file"])),
        ("tidies_up", set([])),
    ] {
        fs::remove_dir_all(desk.path("folder")).unwrap();
        fill(&desk.path("folder"));
        assert_eq!(desk.seen(act).written, written, "{act}");
    }
}

/// The macros do not see that we are there either.
#[test]
fn a_macro_that_asks_for_everything() {
    let desk = Desk::with_macros();
    let rustc = desk.rustc().canonicalize().unwrap();
    assert_eq!(desk.seen("goes_through_the_variables").all_variables, [rustc].into());
    assert!(desk.seen("asks_for_the_date").clock);
}

#[test]
fn what_nobody_can_follow() {
    let desk = Desk::with_macros();
    for (act, why) in [
        ("looks_at_the_words", "looks at how its program was started"),
        ("calls_what_nobody_knows", "calls `tempnam`, and we do not know what that looks at"),
        ("looks_for_a_machine", "looks for nowhere.invalid in the network"),
        ("runs_a_program", "runs /bin/echo, which nobody can look into"),
    ] {
        assert_eq!(desk.blind(act), why, "{act}");
    }
    let desk = Desk::new();
    desk.make_macros(ASKS_THE_KERNEL, &[]);
    assert!(desk.blind("").ends_with("libmac.dylib, which calls the kernel by itself"));
}

/// The system has one of each for the whole program, so what it does for the macro looks as if the compiler did it.
#[test]
fn a_library_that_the_compiler_has_too() {
    let desk = Desk::new();
    let libraries = fs::read_dir(desk.toolchain.join("lib")).unwrap().map(|it| it.unwrap().path());
    let is_it = |it: &PathBuf| it.file_name().unwrap().to_str().unwrap().starts_with("librustc_driver-");
    let library = libraries.into_iter().find(is_it).unwrap();
    let macros = "#[proc_macro]\npub fn act(it: proc_macro::TokenStream) -> proc_macro::TokenStream { it }";
    let library = format!("-Clink-arg=-Wl,-needed_library,{}", library.display());
    desk.make_macros(macros, &[&library]);
    assert_eq!(desk.blind(""), "shares a library with the compiler");
}

#[test]
fn a_program_that_a_macro_runs_and_somebody_knows() {
    let desk = Desk::with_macros();
    let knows = |it: &Closed| {
        assert_eq!((it.program, it.args), (Path::new("/bin/echo"), &["hello".into()][..]));
        assert_eq!(it.folder, desk.path("folder"));
        Some(Known { files: vec!["file".into(), "none".into()], variables: vec!["FLAVOUR".into()] })
    };
    let seen = desk.watch(&mut desk.compiler(&["runs_a_program"]), &knows).unwrap().macros;
    assert!(seen.files.contains(&desk.path("folder/file")) && seen.absent.contains(&desk.path("folder/none")));
    assert_eq!((seen.known, seen.variables), (set(["/bin/echo"]), set(["FLAVOUR"])));
    assert_eq!(seen.all_variables, set([]), "to give them to a program is not to look at them");
}

#[test]
fn what_a_compiler_does_to_link() {
    let desk = Desk::with_macros();
    let mut compiler = Command::new(desk.rustc());
    // It only asks `xcrun` if nobody says where the SDK is, and Apple's `git` says so to its hooks.
    compiler.args(desk.words(&[], "--emit=link")).env_remove("SDKROOT");
    let compiled = desk.watch(&mut compiler, &|_| None).unwrap();
    assert_eq!(compiled.started, set(["cc", "xcrun"]));
    let is_std = |it: &PathBuf| it.file_name().unwrap().to_str().unwrap().starts_with("libstd-");
    assert!(compiled.opened.iter().any(|it| is_std(it) && it.extension().unwrap() == "rlib"), "{:?}", compiled.opened);
    assert_eq!(compiled.macros.written, set([]));
}

/// Cargo gives it nothing else of those that a library uses, and their macros by example are in there.
#[test]
fn a_library_only_gets_the_metadata_of_the_others() {
    let desk = Desk::new();
    let compiler = |name: &str, source: &str| {
        let file = desk.path(&format!("{name}.rs"));
        fs::write(&file, source).unwrap();
        let mut rustc = Command::new(desk.rustc());
        rustc.args(["--edition=2024", "--crate-type=lib", "--emit=metadata,link", "--out-dir"]);
        rustc.arg(desk.path("")).arg(file);
        rustc
    };
    succeeds(&mut compiler("leaf", "pub fn one() -> u64 { 1 }"));
    let leaf = desk.path("libleaf.rmeta");
    let mut mid = compiler("mid", "pub use leaf::one;");
    let compiled = desk.watch(mid.arg(format!("--extern=leaf={}", leaf.display())), &|_| None).unwrap();
    assert!(compiled.opened.contains(&leaf), "{:?}", compiled.opened);
    // It also opens its own ones, and for a moment they are somewhere else, under a name that no crate has.
    assert!(compiled.opened.iter().all(|it| it.exists()), "{:?}", compiled.opened);
}

/// It gives one more name to each piece of code that is as it was, and a copy is much faster here.
#[test]
fn a_compiler_gets_copies_where_it_asks_for_more_names() {
    let desk = Desk::new();
    // What it remembers and what it makes, each file with how many names it has.
    let compile = |folder: &str, is_watched: bool, answer: u32| {
        let source = format!("fn one() -> u32 {{ {answer} }}\nmod other {{ pub fn two() -> u32 {{ 2 }} }}\n");
        fs::write(desk.path("main.rs"), source + "fn main() { std::process::exit((one() + other::two()) as i32) }")
            .unwrap();
        let (remembered, made) = (desk.path(folder).join("remembered"), desk.path(folder).join("made"));
        let mut rustc = Command::new(desk.rustc());
        rustc.args(["--edition=2024", "-Cdebuginfo=2", "-Csplit-debuginfo=unpacked", "--out-dir"]).arg(&made);
        rustc.arg(format!("-Cincremental={}", remembered.display())).arg(desk.path("main.rs"));
        if is_watched {
            desk.watch(&mut rustc, &|_| None).unwrap();
        } else {
            succeeds(&mut rustc);
        }
        assert_eq!(Command::new(made.join("main")).status().unwrap().code(), Some(answer as i32 + 2));
        [objects(&remembered), objects(&made)]
    };
    let most_names = |[remembered, made]: [Vec<PathBuf>; 2]| {
        assert!(remembered.len() > 1 && made.len() > 1, "{remembered:?} {made:?}");
        remembered.iter().chain(&made).map(|it| fs::metadata(it).unwrap().nlink()).max().unwrap()
    };
    for answer in [1, 2] {
        assert!(most_names(compile("alone", false, answer)) > 1, "it does not do that any more, and nobody needs us");
        assert_eq!(most_names(compile("watched", true, answer)), 1);
    }
    // Debuggers only take an object that has the date in the program, and nobody has to compile anything again.
    let [remembered, made] = compile("watched", true, 2);
    let same = |one: &PathBuf, other: &PathBuf| {
        let date = |it: &PathBuf| fs::metadata(it).unwrap().modified().unwrap();
        date(one) == date(other) && fs::read(one).unwrap() == fs::read(other).unwrap()
    };
    assert!(remembered.iter().all(|it| made.iter().any(|other| same(it, other))), "{remembered:?} {made:?}");
}

/// The object files below a folder.
fn objects(folder: &Path) -> Vec<PathBuf> {
    let inside = fs::read_dir(folder).unwrap().map(|it| it.unwrap().path());
    let (folders, files): (Vec<_>, Vec<_>) = inside.partition(|it| it.is_dir());
    let is_object = |it: &PathBuf| it.extension().is_some_and(|it| it == "o");
    folders.iter().flat_map(|it| objects(it)).chain(files.into_iter().filter(is_object)).collect()
}

/// The compiler that a program of a test has to start.
fn compiler_in(folder: &Path) -> Command {
    let words = fs::read_to_string(folder.join("words")).unwrap();
    let (rustc, words) = words.split_once('\n').unwrap();
    let mut compiler = Command::new(rustc);
    compiler.current_dir(folder).args(words.lines());
    compiler
}

/// As rustup does, which chooses one.
#[test]
fn a_compiler_behind_another_program() {
    let mut trial = Trial::new(&[|here| panic!("{}", compiler_in(here).exec())]);
    let desk = Desk::with_macros();
    let folder = trial.folder();
    desk.leave_a_compiler_in(&folder);
    let seen = desk.watch(&mut trial.program, &|_| None).unwrap().macros;
    assert!(seen.files.contains(&folder.join("file")), "{seen:?}");
    assert!(!seen.files.contains(&folder.join("words")), "{seen:?}");
}

/// As those that people write, which can start anything before it. The system stops a program that gets our library and
/// cannot take it.
#[test]
fn what_another_program_starts_besides_the_compiler() {
    const SAYS_WHETHER_WE_ARE_THERE: &str = r#"
        #include <stdlib.h>
        int main(void) { return getenv("DYLD_INSERT_LIBRARIES") || getenv("DYLD_CHISPA_MACROS"); }"#;
    let mut trial = Trial::new(&[|here| {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", "true"]);
        let others = ["protected", "for-intel", "open"].map(|it| here.join(it));
        let others = others.iter().filter(|it| it.exists()).map(Command::new);
        for mut program in others.chain([shell, compiler_in(here)]) {
            let status = program.status().unwrap();
            assert!(status.success(), "{program:?}: {status}");
        }
    }]);
    let (desk, folder) = (Desk::with_macros(), trial.folder());
    desk.leave_a_compiler_in(&folder);
    let [protected, intel, open] = ["protected", "for-intel", "open"].map(|it| folder.join(it));
    compile(SAYS_WHETHER_WE_ARE_THERE, &open, &[]);
    fs::copy(&open, &protected).unwrap();
    protect(&protected, "library");
    compile(SAYS_WHETHER_WE_ARE_THERE, &intel, &["-arch", "x86_64"]);
    // Not every Mac has what these need.
    if !Command::new(&intel).status().is_ok_and(|it| it.success()) {
        fs::remove_file(&intel).unwrap();
    }
    let seen = desk.watch(&mut trial.program, &|_| None).unwrap().macros;
    assert!(seen.files.contains(&folder.join("file")), "{seen:?}");
}

/// Somebody may clean up in the meantime. Then the compiler starts without us, and whoever asks knows that nobody was
/// watching.
#[test]
fn a_compiler_behind_another_program_when_our_library_is_gone() {
    let mut trial = Trial::new(&[|here| {
        fs::remove_dir_all(here.join("library")).unwrap();
        panic!("{}", compiler_in(here).exec());
    }]);
    let (mut desk, library) = (Desk::with_macros(), trial.folder().join("library"));
    desk.leave_a_compiler_in(&trial.folder());
    fs::create_dir(&library).unwrap();
    desk.witness = Witness::new(&library).unwrap();
    desk.witness.enter_compiler(&mut trial.program, &desk.path("log")).unwrap();
    succeeds(&mut trial.program);
    assert_eq!(read_compiler(&desk.path("log"), &|_| None), Ok(None));
}

/// Then whoever asks knows that nobody was watching.
#[test]
fn what_is_not_a_compiler_and_one_that_nobody_can_look_into() {
    let mut another = Trial::idle();
    let desk = Desk::with_macros();
    let mut protected = Command::new("/usr/bin/env");
    protected.arg(desk.rustc()).args(desk.words(&["asks_for_the_date"], "--emit=metadata"));
    for program in [&mut another.program, &mut protected] {
        desk.witness.enter_compiler(program, &desk.path("log")).unwrap();
        succeeds(program);
        assert_eq!(read_compiler(&desk.path("log"), &|_| None), Ok(None), "{program:?}");
    }
}

/// Whoever uses what it makes can start as soon as one part is ready, and by then all its macros have run.
#[test]
fn a_compiler_that_has_not_finished() {
    let desk = Desk::with_macros();
    let (mut compiler, log) = (desk.compiler(&["waits"]), desk.path("log"));
    desk.witness.enter_compiler(&mut compiler, &log).unwrap();
    let mut compiler = compiler.spawn().unwrap();
    while !desk.path("folder/waiting").exists() {
        assert_eq!(compiler.try_wait().unwrap(), None, "it does not end before that");
        sleep(Duration::from_millis(5));
    }
    let has = |name: &str| {
        let compiled = read_compiler(&log, &|_| None).unwrap().unwrap();
        compiled.macros.files.contains(&desk.path("folder").join(name))
    };
    assert_eq!((has("file"), has("other")), (true, false));
    fs::remove_file(desk.path("folder/waiting")).unwrap();
    assert!(compiler.wait().unwrap().success());
    assert_eq!((has("file"), has("other")), (true, true));
}
