//! A repository with a small workspace, its worktrees, and a cache for them alone.

use std::borrow::BorrowMut;
use std::env;
use std::fs::{self, DirBuilder};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use chispa_cache::RELINK_VARIABLE;
use tempfile::TempDir;

/// The six crates of experiment 0001 without the ones that have to be downloaded, and a macro of our own.
/// `here` has its own directory inside, `app` prints it, and `tool` is the same without it.
const FILES: &[(&str, &str)] = &[
    (".gitignore", "target\n"),
    (
        "Cargo.toml",
        "[workspace]\nmembers = ['leaf', 'mid', 'mac', 'generated', 'here', 'app', 'tool']\nresolver = '2'\n",
    ),
    ("leaf/Cargo.toml", "[package]\nname = 'leaf'\nversion = '0.1.0'\nedition = '2021'\n"),
    (
        "leaf/src/lib.rs",
        "mod parser;\npub use parser::largest;\n\n\
         pub fn add(a: u64, b: u64) -> u64 {\n    a.checked_add(b).expect(\"overflow in leaf\")\n}\n\n\
         pub fn this_file() -> &'static str {\n    file!()\n}\n",
    ),
    ("leaf/src/parser.rs", "pub fn largest(xs: &[u64]) -> Option<u64> {\n    xs.iter().copied().max()\n}\n"),
    ("mac/Cargo.toml", "[package]\nname = 'mac'\nversion = '0.1.0'\nedition = '2021'\n\n[lib]\nproc-macro = true\n"),
    (
        "mac/src/lib.rs",
        "use proc_macro::TokenStream;\n\n#[proc_macro]\npub fn one(_: TokenStream) -> TokenStream {\n    \
         \"1u64\".parse().unwrap()\n}\n",
    ),
    (
        "mid/Cargo.toml",
        "[package]\nname = 'mid'\nversion = '0.1.0'\nedition = '2021'\n\n\
         [dependencies]\nleaf = { path = '../leaf' }\nmac = { path = '../mac' }\n",
    ),
    ("mid/src/lib.rs", "pub fn next(x: u64) -> u64 {\n    leaf::add(x, mac::one!())\n}\n"),
    ("generated/Cargo.toml", "[package]\nname = 'generated'\nversion = '0.1.0'\nedition = '2021'\n"),
    (
        "generated/build.rs",
        "fn main() {\n    println!(\"cargo::rerun-if-changed=build.rs\");\n    \
         let out = std::path::PathBuf::from(std::env::var_os(\"OUT_DIR\").unwrap());\n    \
         std::fs::write(out.join(\"table.rs\"), \"pub const TABLE: [u8; 2] = [1, 2];\\n\").unwrap();\n}\n",
    ),
    ("generated/src/lib.rs", "include!(concat!(env!(\"OUT_DIR\"), \"/table.rs\"));\n"),
    ("here/Cargo.toml", "[package]\nname = 'here'\nversion = '0.1.0'\nedition = '2021'\n"),
    ("here/src/lib.rs", "pub const DIR: &str = env!(\"CARGO_MANIFEST_DIR\");\n"),
    (
        "app/Cargo.toml",
        "[package]\nname = 'app'\nversion = '0.1.0'\nedition = '2021'\n\n[dependencies]\n\
         mid = { path = '../mid' }\nleaf = { path = '../leaf' }\ngenerated = { path = '../generated' }\n\
         here = { path = '../here' }\n",
    ),
    (
        "app/src/main.rs",
        "fn main() {\n    println!(\"{} {:?} {:?}\", mid::next(2), leaf::largest(&[1, 5, 2]), generated::TABLE);\n    \
         println!(\"file={}\", leaf::this_file());\n    println!(\"dir={}\", here::DIR);\n}\n",
    ),
    (
        "tool/Cargo.toml",
        "[package]\nname = 'tool'\nversion = '0.1.0'\nedition = '2021'\n\n[dependencies]\n\
         mid = { path = '../mid' }\nleaf = { path = '../leaf' }\ngenerated = { path = '../generated' }\n",
    ),
    (
        "tool/src/main.rs",
        "fn main() {\n    println!(\"{} {:?} {}\", mid::next(2), generated::TABLE, leaf::this_file());\n}\n",
    ),
];

/// Everything that rustc compiles the first time, in alphabetical order.
pub const ALL: [&str; 8] = ["app", "build_script_build", "generated", "here", "leaf", "mac", "mid", "tool"];

/// A build script that puts `native.c`, which is next to it, in the library of its package. Nothing of what a C function
/// does can be seen in the metadata of the crate.
pub const WITH_C: &str = r#"
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=native.c");
    let out = std::env::var("OUT_DIR").unwrap();
    let run = |name: &str, args: &[&str]| {
        assert!(Command::new(name).args(args).env("ZERO_AR_DATE", "1").status().unwrap().success())
    };
    run("cc", &["-c", "native.c", "-o", &format!("{out}/native.o")]);
    run("ar", &["rcs", &format!("{out}/libnative.a"), &format!("{out}/native.o")]);
    println!("cargo::rustc-link-lib=static=native");
    println!("cargo::rustc-link-search=native={out}");
}
"#;

/// Stands in for rustc, and for Clippy under its name: it writes down which crate it gets, and has the real one do the
/// work. A test can have
/// something happen before that, and when it is done and nobody knows yet, with the name of the crate in `$0`. If it
/// fails, this ends as a compiler that crashes. It can also have something happen before it compiles nothing, which is
/// how we ask it for the name of its options. rustc goes on reading its metadata after it says that they are ready, and
/// a test can have something happen in between, `HALFWAY`. Our variables tell one build from another, so they never
/// count.
const COMPILER: &str = r#"
use std::env::{args_os, var_os};
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio, exit};

unsafe extern "C" {
    fn kill(process: i32, signal: i32) -> i32;
}

fn halfway(mut rustc: Command, happens: impl Fn() -> bool) -> ExitStatus {
    let mut rustc = rustc.stderr(Stdio::piped()).spawn().unwrap();
    let process = rustc.id() as i32;
    let (stop, go_on) = if cfg!(target_os = "macos") { (17, 19) } else { (19, 18) };
    for line in BufReader::new(rustc.stderr.take().unwrap()).lines().map(Result::unwrap) {
        let is_early = line.contains("\"emit\":\"metadata\"");
        if is_early {
            unsafe { kill(process, stop) };
        }
        eprintln!("{line}");
        if is_early {
            let is_well = happens();
            unsafe { kill(process, go_on) };
            assert!(is_well);
        }
    }
    rustc.wait().unwrap()
}

fn main() {
    let is_nothing = args_os().any(|it| it == "-");
    let name = args_os().skip_while(|it| it != "--crate-name").nth(1).filter(|_| !is_nothing).unwrap_or("___".into());
    let mut log = std::fs::File::options().append(true).create(true).open(var_os("CHISPA_COMPILED").unwrap()).unwrap();
    log.write_all(format!("{}\n", name.display()).as_bytes()).unwrap();
    let us = PathBuf::from(args_os().next().unwrap());
    let real = PathBuf::from(var_os("REAL_RUSTC").unwrap()).with_file_name(us.file_name().unwrap());
    let mut rustc = Command::new(real);
    rustc.args(args_os().skip(1));
    let script = |variable: &str| var_os(variable).filter(|_| name != "___");
    let is_well = |script: &OsStr| Command::new("/bin/sh").arg("-c").arg(script).arg(&name).status().unwrap().success();
    let run = |script: OsString| assert!(is_well(&script));
    script("BEFOREHAND").map(&run);
    // Cargo asks too, about a crate with that name.
    var_os("WHEN_ASKED").filter(|_| is_nothing && !args_os().any(|it| it == "___")).map(&run);
    let status = match (script("HALFWAY"), script("MEANWHILE")) {
        (None, None) => panic!("{}", rustc.exec()),
        (None, _) => rustc.status().unwrap(),
        (Some(script), _) => halfway(rustc, || is_well(&script)),
    };
    script("MEANWHILE").map(&run);
    exit(status.code().unwrap());
}
"#;

/// The stand-in, which is compiled once for all the tests. It is not a script, because a Mac does not let the
/// programs that come with it pass on some variables.
fn compiler() -> &'static Path {
    static COMPILED: OnceLock<PathBuf> = OnceLock::new();
    COMPILED.get_or_init(|| {
        let program = Path::new(env!("CARGO_TARGET_TMPDIR")).join("compiler");
        let mut rustc = Command::new(ours().join("rustc"));
        rustc.args(["--crate-name=compiler", "--edition=2024", "-", "-o"]).arg(&program).stdin(Stdio::piped());
        let mut rustc = rustc.spawn().unwrap();
        rustc.stdin.take().unwrap().write_all(COMPILER.as_bytes()).unwrap();
        assert!(rustc.wait().unwrap().success());
        program
    })
}

pub struct Desk {
    dir: TempDir,
    builds: AtomicUsize,
}

/// A worktree of the repository of a desk.
pub struct Worktree<'a> {
    pub path: PathBuf,
    desk: &'a Desk,
}

/// The crates that rustc got, in alphabetical order.
///
/// The tests say what an Apple Mac compiles. The rest cannot see what macros do and do not know their linker,
/// so they compile that, and more. What comes out has to be right everywhere.
#[derive(Debug, Clone)]
pub struct Compiled {
    crates: Vec<String>,
    /// Whether there can be more of them than a test says.
    or_more: bool,
}

impl<const N: usize> PartialEq<[&str; N]> for Compiled {
    fn eq(&self, expected: &[&str; N]) -> bool {
        *self == &expected[..]
    }
}

impl PartialEq<&[&str]> for Compiled {
    fn eq(&self, expected: &&[&str]) -> bool {
        if self.or_more { expected.iter().all(|it| self.has(it)) } else { self.crates == *expected }
    }
}

impl Compiled {
    fn of(mut crates: Vec<String>, or_more: bool) -> Self {
        crates.sort_unstable();
        Self { crates, or_more }
    }

    /// What several builds compiled together.
    pub fn all(builds: impl IntoIterator<Item = Self>) -> Self {
        Self::of(builds.into_iter().flat_map(|it| it.crates).collect(), !shares_everything())
    }

    pub fn has(&self, name: &str) -> bool {
        self.crates.iter().any(|it| it == name)
    }
}

/// Whether this machine can share all that can be shared. A library that somebody else puts in the compiler
/// keeps ours out.
pub fn shares_everything() -> bool {
    cfg!(all(target_os = "macos", target_arch = "aarch64")) && std::env::var_os("DYLD_INSERT_LIBRARIES").is_none()
}

/// Whether programs are not compiled again here, if somebody only wants a quick answer. Until 1.90 rustc does not tell
/// the linker which SDK to use.
pub fn links_again() -> bool {
    shares_everything() && !is_before(91)
}

/// Whether the tests are about a Rust that is older than 1.`minor`. What each of them lacks is in
/// `docs/architecture/sharing.md`, and a test that is about that stands aside.
pub fn is_before(minor: u32) -> bool {
    static MINOR: LazyLock<u32> =
        LazyLock::new(|| says(tools(), "release: 1.").split('.').next().unwrap().parse().unwrap());
    *MINOR < minor
}

/// How a build went.
#[derive(Debug)]
pub struct Built {
    pub compiled: Compiled,
    /// How many times it started, for those or only to say something about itself.
    pub started: usize,
    pub success: bool,
    /// What Cargo said to the person.
    pub said: String,
}

impl Desk {
    pub fn new() -> Self {
        Self::with(&[])
    }

    /// A repository with other files too, or with other contents for some of them.
    pub fn with(files: &[(&str, &str)]) -> Self {
        let desk = Self { dir: tempfile::tempdir().unwrap(), builds: AtomicUsize::new(0) };
        let repository = desk.path("repository");
        for (file, text) in FILES.iter().chain(files) {
            write(&repository.join(file), text);
        }
        desk.git(&["init", "--quiet"]);
        desk.commit();
        for toolchain in ["toolchain", "newer"].map(|it| desk.path(it)) {
            // Any file will do to tell this toolchain from others.
            fs::create_dir_all(toolchain.join("bin")).unwrap();
            for name in ["rustc", "clippy-driver"] {
                fs::copy(compiler(), toolchain.join("bin").join(name)).unwrap();
            }
            write(&toolchain.join("lib/librustc_driver.dylib"), toolchain.to_str().unwrap());
            write(&toolchain.join("lib/rustlib").join(host()).join("lib/libstd.rlib"), "1.100.1");
        }
        // If the first compile made these next to the worktree, it would look as if somebody had moved that in the
        // meantime.
        for folder in ["builds", "cache"] {
            DirBuilder::new().mode(0o700).create(desk.path(folder)).unwrap();
        }
        fs::write(desk.path("compiled"), "").unwrap();
        thread::sleep(Duration::from_millis(20));
        desk
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(name)
    }

    /// A new worktree of the last commit.
    pub fn worktree(&self, name: &str) -> Worktree<'_> {
        let path = self.path(name);
        self.git(&["worktree", "add", "--quiet", "--detach", path.to_str().unwrap()]);
        Worktree { path, desk: self }
    }

    /// The same, with a link to another disk in the place of the target directory.
    pub fn worktree_with_a_link(&self, name: &str) -> Worktree<'_> {
        let (worktree, folder) = (self.worktree(name), self.path("disk").join(name));
        fs::create_dir_all(&folder).unwrap();
        symlink(folder, worktree.path.join("target")).unwrap();
        worktree
    }

    /// Our program as Cargo starts it, in the repository. What a test starts like this belongs to one build.
    pub fn rustc(&self, line: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_chispa-rustc"));
        command
            .arg(self.path("toolchain/bin/rustc"))
            .args(line.split_whitespace())
            .current_dir(self.path("repository"))
            .env("CHISPA_CACHE_DIR", self.path("cache"))
            // Whoever counts what was compiled cannot have it done again now and then.
            .env("CHISPA_CHECKS", "0")
            .env("CHISPA_COMPILED", self.path("compiled"))
            .env("REAL_RUSTC", real_rustc())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    /// Whether a text can be read somewhere in a file or a folder.
    pub fn is_written_in(&self, place: &str, text: &str) -> bool {
        Command::new("grep").args(["-r", "-a", "-q", "-F", text]).arg(self.path(place)).status().unwrap().success()
    }

    /// Writes a file in the repository, which no worktree sees until they are made from a later commit.
    pub fn write(&self, file: &str, text: &str) {
        write(&self.path("repository").join(file), text);
    }

    pub fn commit(&self) {
        self.git(&["add", "--all"]);
        let who = ["-c", "user.name=test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"];
        self.git(&[&who[..], &["commit", "--quiet", "--message", "files"]].concat());
    }

    fn git(&self, args: &[&str]) {
        let status = Command::new("git").args(args).current_dir(self.path("repository")).status().unwrap();
        assert!(status.success(), "git {args:?}");
    }
}

impl Worktree<'_> {
    pub fn write(&self, file: &str, text: &str) {
        write(&self.path.join(file), text);
    }

    pub fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path.join(file)).unwrap()
    }

    /// Replaces a text that is in a file.
    pub fn edit(&self, file: &str, from: &str, to: &str) {
        let text = self.read(file);
        assert!(text.contains(from), "{from:?} is not in {file}");
        self.write(file, &text.replace(from, to));
    }

    /// Cargo, with the cache between it and the compiler.
    pub fn cargo(&self, args: &str) -> Command {
        self.with_cache(self.plain_cargo(args), "toolchain")
    }

    /// The same for the Cargo that runs the tests, whatever version they are about, with a compiler of its own.
    pub fn newer_cargo(&self, args: &str) -> Command {
        self.with_cache(self.cargo_of(ours(), args), "newer")
    }

    fn with_cache(&self, mut cargo: Command, toolchain: &str) -> Command {
        cargo
            .env("RUSTC", self.desk.path(toolchain).join("bin/rustc"))
            .env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_chispa-rustc"))
            .env("CHISPA_CHECKS", "0")
            .env("CHISPA_CACHE_DIR", self.desk.path("cache"));
        cargo
    }

    /// Cargo as `cargo clippy` starts it, with these words for Clippy.
    pub fn clippy(&self, args: &str, lints: &str) -> Command {
        let mut command = self.cargo(&format!("check {args}"));
        let lints: String = lints.split_whitespace().map(|it| format!("{it}__CLIPPY_HACKERY__")).collect();
        command.env("CLIPPY_ARGS", lints);
        command.env("RUSTC_WORKSPACE_WRAPPER", self.desk.path("toolchain/bin/clippy-driver"));
        command
    }

    /// Cargo as it is without us, with nothing of whoever runs the tests.
    pub fn plain_cargo(&self, args: &str) -> Command {
        self.cargo_of(tools(), args)
    }

    /// The Cargo of a folder, with the tools that are there.
    fn cargo_of(&self, tools: &Path, args: &str) -> Command {
        let mut command = Command::new(tools.join("cargo"));
        for (name, _) in std::env::vars_os() {
            let is_theirs = |it: &str| ["CARGO", "RUST", "CLIPPY"].iter().any(|start| it.starts_with(start));
            // From 1.99 on, Cargo has rustc remember nothing on a server that says that it is one.
            if name.to_str().is_some_and(|it| is_theirs(it) || ["OUT_DIR", "CI"].contains(&it)) {
                command.env_remove(name);
            }
        }
        // Cargo finds the other tools of the toolchain in the path.
        let path = std::env::var_os("PATH").unwrap();
        let path = std::env::join_paths([tools.to_owned()].into_iter().chain(std::env::split_paths(&path))).unwrap();
        command
            .env("PATH", path)
            .args(args.split_whitespace())
            .current_dir(&self.path)
            .env("CARGO_BUILD_JOBS", "2")
            .env("CARGO_HOME", self.desk.path("cargo-home"))
            .env("CARGO_NET_OFFLINE", "true")
            .env("CARGO_TERM_COLOR", "never")
            .env("REAL_RUSTC", tools.join("rustc"));
        command
    }

    /// Runs a command of Cargo that has to work, and says what it compiled.
    #[track_caller]
    pub fn build(&self, args: &str) -> Compiled {
        let built = self.run(self.cargo(args));
        assert!(built.success, "{}", built.said);
        built.compiled
    }

    pub fn run(&self, cargo: impl BorrowMut<Command>) -> Built {
        let mut cargo = cargo;
        let cargo = cargo.borrow_mut();
        let log = self.desk.path(&format!("builds/{}", self.desk.builds.fetch_add(1, Ordering::Relaxed)));
        let Output { status, stderr, .. } = cargo.env("CHISPA_COMPILED", &log).output().unwrap();
        let mut compiled: Vec<_> = fs::read_to_string(log).unwrap_or_default().lines().map(str::to_owned).collect();
        let started = compiled.len();
        compiled.retain(|it| it != "___");
        let is_quick = cargo.get_envs().any(|(name, _)| name == RELINK_VARIABLE);
        let or_more = if is_quick { !links_again() } else { !shares_everything() };
        let (compiled, said) = (Compiled::of(compiled, or_more), String::from_utf8(stderr).unwrap());
        Built { compiled, started, success: status.success(), said }
    }

    /// The same with another target directory.
    #[track_caller]
    pub fn build_in(&self, target: &Path, args: &str) -> Compiled {
        let built = self.run(self.cargo(args).env("CARGO_TARGET_DIR", target));
        assert!(built.success, "{}", built.said);
        built.compiled
    }

    /// What a program prints, after making sure that it is what the same sources print without us.
    #[track_caller]
    pub fn output(&self, program: &str) -> String {
        let target = self.path.join("target");
        self.output_beside(&target, &target.join("plain"), program)
    }

    /// The same for one in another target directory. The way up from there can matter, so plain Cargo builds next to
    /// it.
    #[track_caller]
    pub fn output_in(&self, target: &Path, program: &str) -> String {
        self.output_beside(target, &target.with_file_name("plain"), program)
    }

    #[track_caller]
    fn output_beside(&self, target: &Path, plain: &Path, program: &str) -> String {
        let built = self.plain_cargo("build").env("CARGO_TARGET_DIR", plain).output().unwrap();
        assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
        let [ours, theirs] = [target, plain].map(|folder| {
            let output = Command::new(folder.join("debug").join(program)).output().unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        });
        assert_eq!(ours, theirs, "{program} is not what plain Cargo makes");
        ours
    }
}

#[track_caller]
pub fn wait_for(mut is_done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !is_done() {
        assert!(started.elapsed() < Duration::from_secs(60), "it takes too long");
        thread::sleep(Duration::from_millis(10));
    }
}

/// All the files under a folder.
pub fn files(folder: PathBuf) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).unwrap().map(|it| it.unwrap().path());
    entries.flat_map(|it| if it.is_dir() { files(it) } else { vec![it] }).collect()
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// The version for `older.rs`, if nobody asks for another one.
const OLDER: &str = "1.96.0";

/// Where the Cargo and the compiler that the tests are about are. They are those that run the tests, or older ones in
/// `older.rs`.
fn tools() -> &'static Path {
    static TOOLS: LazyLock<PathBuf> = LazyLock::new(|| {
        if env!("CARGO_CRATE_NAME") != "older" {
            return ours().into();
        }
        let version = env::var("CHISPA_OLDER_RUST").unwrap_or(OLDER.into());
        // This is how rustup keeps them.
        let toolchains = ours().ancestors().nth(2).unwrap();
        let tools = toolchains.join(format!("{version}-{}/bin", host()));
        if !tools.join("cargo").exists() {
            skip(&version);
        }
        tools
    });
    &TOOLS
}

/// Ends all the tests of this program, because each of them needs a version that is not here. A test cannot say that it
/// was skipped, and nobody would read what it prints if it passes.
fn skip(version: &str) -> ! {
    let is_needed = env::var_os("CI").is_some();
    let so = if is_needed { "and here they have to run" } else { "so they are SKIPPED" };
    let message = format!(
        "\n\nThese tests are about Rust {version}, which is not installed, {so}. To have it:\n\n    \
         rustup toolchain install {version} --profile minimal --component clippy\n\n"
    );
    io::stderr().write_all(message.as_bytes()).unwrap();
    process::exit(is_needed.into());
}

/// Where the Cargo that runs the tests is.
fn ours() -> &'static Path {
    Path::new(env!("CARGO")).parent().unwrap()
}

fn real_rustc() -> PathBuf {
    tools().join("rustc")
}

fn host() -> String {
    says(ours(), "host: ")
}

/// What the compiler of a folder says of itself, in the line that starts like this.
fn says(tools: &Path, start: &str) -> String {
    let said = Command::new(tools.join("rustc")).arg("-vV").output().unwrap();
    let said = String::from_utf8(said.stdout).unwrap();
    said.lines().find_map(|line| line.strip_prefix(start)).unwrap().to_owned()
}
