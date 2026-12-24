//! The tools and settings around the source.

use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt;
use std::thread;

use super::*;
use crate::{Environment, Id, Key, Shadow, tells_rustc};

/// A machine with tools that only say their version, so that nothing depends on the real one.
struct Machine {
    repo: Repo,
    key: Key,
    variables: Vec<(OsString, OsString)>,
}

impl Machine {
    fn new() -> Self {
        let repo = Repo::new();
        let mut machine = Self { key: Key::open(&repo.beside("state")).unwrap(), repo, variables: Vec::new() };
        machine.rustc("1.100.1");
        machine.tool("bin/cargo", "printf 'cargo 1.100.1 (abcdefabcd 2026-11-01)\\n'");
        machine.tool("bin/cc", "");
        machine.repo.write("../toolchain/lib/rustlib/components", "rustc\n");
        machine.set("HOME", machine.repo.beside("home"));
        machine.set("PATH", machine.path(&["bin"]));
        machine
    }

    fn tool(&self, name: &str, script: &str) {
        let name = format!("../{name}");
        // Whoever only asks for a version does not want that rustup installs anything.
        self.repo.write(&name, &format!("#!/bin/sh\n[ \"$RUSTUP_AUTO_INSTALL\" = 0 ] || exit 1\n{script}\n"));
        self.repo.mode(&name, 0o755);
    }

    fn rustc(&self, version: &str) {
        let sysroot = self.repo.beside("toolchain");
        let version = format!("rustc {version} (0123456789 2026-11-01)\\nhost: aarch64-apple-darwin\\n");
        let script = format!("[ \"$1\" = --print ] && echo '{}' || printf '{version}'", sysroot.display());
        self.tool("bin/rustc", &script);
    }

    fn path(&self, dirs: &[&str]) -> OsString {
        let dirs = dirs.iter().map(|it| self.repo.beside(it)).chain(["/usr/bin".into(), "/bin".into()]);
        std::env::join_paths(dirs).unwrap()
    }

    fn set(&mut self, name: &str, value: impl AsRef<OsStr>) {
        self.variables.retain(|it| it.0 != name);
        self.variables.push((name.into(), value.as_ref().into()));
    }

    fn observe(&self) -> Environment {
        Environment::observe_with(&self.variables, &self.repo.dir, &self.key, true).unwrap()
    }

    fn id(&self) -> Id {
        self.observe().id()
    }

    fn note(&self, name: &str) -> Option<String> {
        self.observe().notes().into_iter().find(|it| it.0 == name).map(|it| it.1)
    }
}

#[test]
fn configurations_do_not_include_others_forever() {
    let machine = Machine::new();
    let repo = &machine.repo;
    // If they include each other, Cargo will say so.
    repo.write(".cargo/config.toml", "include = [\"more.toml\"]\n");
    repo.write(".cargo/more.toml", "include = [\"config.toml\"]\n");
    machine.observe();
    // There are two ways from each directory to the next one, so in the last one each file has millions of names.
    for it in 0..25 {
        repo.write(&format!("conf/{it}/next.toml"), "include = [\"a/next.toml\", \"b/next.toml\"]\n");
        repo.link(&format!("conf/{it}/a"), &format!("../{}", it + 1));
        repo.link(&format!("conf/{it}/b"), &format!("../{}", it + 1));
    }
    repo.write("conf/25/next.toml", "");
    repo.write(".cargo/config.toml", "include = [\"../conf/0/next.toml\"]\n");
    let observed = Environment::observe_with(&machine.variables, &repo.dir, &machine.key, true);
    let said = observed.unwrap_err().to_string();
    assert!(said.ends_with("it includes too many files"), "{said}");
}

#[test]
fn it_is_the_same_until_something_that_matters_changes() {
    let mut machine = Machine::new();
    let mut last = machine.id();
    assert_eq!(machine.id(), last);
    let mut assert_new = |machine: &Machine, what: &str| {
        let now = machine.id();
        assert_ne!(now, last, "{what}");
        last = now;
    };
    assert_eq!(machine.note("rustc").unwrap(), "1.100.1 (0123456789 2026-11-01)");
    machine.rustc("1.100.2");
    assert_new(&machine, "another compiler");
    assert_eq!(machine.observe().cargo(), Some((1, 100)));
    machine.tool("bin/cargo", "echo cargo 1.101.0-nightly");
    assert_new(&machine, "another Cargo");
    assert_eq!(machine.observe().cargo(), Some((1, 101)));
    machine.repo.write("../toolchain/lib/librustc_driver.dylib", "built again");
    assert_new(&machine, "a compiler that somebody builds, with the same version");
    machine.repo.write("../toolchain/lib/rustlib/wasm32-unknown-unknown/lib/libcore.rlib", "");
    assert_new(&machine, "another target");
    machine.tool("bin/cc", "echo another linker");
    assert_new(&machine, "another linker");
    machine.tool("more/cc", "echo a linker in front of it");
    machine.set("PATH", machine.path(&["more", "bin"]));
    assert_new(&machine, "a linker found before");
    machine.set("RUSTFLAGS", "--cfg x");
    assert_new(&machine, "flags");
    machine.set("SOMETHING_THAT_A_TEST_READS", "1");
    assert_new(&machine, "a variable that nobody knows");
    machine.set("SOMETHING_THAT_A_TEST_READS", "2");
    assert_new(&machine, "its value");
    machine.repo.write("../.cargo/config.toml", "[build]\n");
    assert_new(&machine, "configuration above the worktree");
    machine.repo.write("../home/.cargo/config.toml", "[build]\n");
    assert_new(&machine, "configuration of the user");
    machine.repo.write(
        "../cargo home/config.toml",
        "include = [\"more.toml\", { path = \"missing.toml\", optional = true }]\n",
    );
    machine.set("CARGO_HOME", machine.repo.beside("cargo home"));
    assert_new(&machine, "another home for Cargo");
    machine.repo.write("../cargo home/more.toml", "[build]\nrustc-wrapper = \"cache tool\"\n");
    assert_new(&machine, "what a configuration includes");
    machine.tool("more/cache", "echo a program of a configuration");
    assert_new(&machine, "a program that a configuration names");
    machine.repo.write(".cargo/config.toml", "[target.x]\nlinker = \"tools/link\"\n");
    machine.tool("work/tools/link", "echo a program next to its configuration");
    assert_new(&machine, "a program that the configuration of the worktree names");
    machine.repo.write("conf/own/more.toml", "[target.x]\nrunner = [\"run\", \"-v\"]\n");
    machine.repo.write(".cargo/config.toml", "include = [\"../conf/own/more.toml\"]\n");
    assert_eq!(machine.id(), machine.id());
    let without = machine.id();
    machine.tool("work/conf/run", "echo not found by a name alone");
    assert_eq!(machine.id(), without);
    machine.repo.write("conf/own/more.toml", "[target.x]\nrunner = [\"./run\", \"-v\"]\n");
    assert_new(&machine, "a program two directories above the included file that names it");
    machine.set("CC_aarch64_apple_darwin", "wrapped -O2");
    assert_new(&machine, "a compiler for C by its variable");
    machine.tool("more/wrapped", "echo that compiler");
    assert_new(&machine, "a program that a variable names");
    machine.tool("other/rustc", "echo rustc 1.101.0-nightly");
    machine.set("RUSTC", machine.repo.beside("other/rustc"));
    assert_new(&machine, "a compiler by its variable");
    assert_eq!(machine.note("rustc").unwrap(), "1.101.0-nightly");
}

/// What rustup does with a toolchain: it looks for the one that somebody chose, and starts its program.
const RUSTUP: &str = r#"
[ "${0##*/}" = rustup ] && echo "rustup ${RUSTUP_SAYS:-1.29.3} (edbc831ce 2026-11-02)" && exit
own=$RUSTUP_HOME/settings.toml
choose() {
    dir=$(pwd -P)
    while [ -n "$dir" ]; do
        sed -n "s|^\"$dir\" = \"\(.*\)\"|\1|p" "$own" | grep . && return
        cat "$dir/rust-toolchain" 2> /dev/null && return
        [ -f "$dir/rust-toolchain.toml" ] && sed -n 's/^[a-z]* = "\(.*\)"/\1/p' "$dir/rust-toolchain.toml" && return
        dir=${dir%/*}
    done
    sed -n 's/^default_toolchain = "\(.*\)"/\1/p' "$own" "$RUSTUP_OVERRIDE_UNIX_FALLBACK_SETTINGS" 2> /dev/null
}
chosen=${RUSTUP_TOOLCHAIN:-$(choose | head -1)}
exec "$(cd "$RUSTUP_HOME/toolchains" && cd "$chosen" && pwd -P)/bin/${0##*/}" "$@"
"#;

impl Machine {
    /// The same with rustup in front, and two toolchains.
    fn with_rustup() -> Self {
        let mut machine = Self::new();
        machine.set("RUSTUP_HOME", machine.repo.beside("rustup"));
        ["1.100.1", "1.100.2"].iter().for_each(|it| machine.toolchain(it));
        machine.settings("default_toolchain = \"1.100.1\"\n");
        machine.tool("bin/rustup", RUSTUP);
        for name in ["rustc", "cargo"].map(|it| machine.repo.beside("bin").join(it)) {
            fs::remove_file(&name).unwrap();
            symlink("rustup", name).unwrap();
        }
        machine
    }

    fn settings(&self, text: &str) {
        self.repo.write("../rustup/settings.toml", text);
    }

    /// Its programs write down that somebody asks them. If there is something to do meanwhile, they do it.
    fn toolchain(&self, name: &str) {
        self.repo.write(&format!("../rustup/toolchains/{name}/lib/rustlib/x/lib/libstd.rlib"), "");
        let [asked, meanwhile] = ["asked", "meanwhile"].map(|it| self.repo.beside(it).display().to_string());
        for tool in ["rustc", "cargo"] {
            let say = format!("[ $1 = --print ] && echo \"${{0%/bin/*}}\" && exit\necho '{tool} {name}'");
            let script = format!("echo {tool} >> '{asked}'\n[ -f '{meanwhile}' ] && . '{meanwhile}'\n{say}");
            self.tool(&format!("rustup/toolchains/{name}/bin/{tool}"), &script);
        }
    }

    /// The version of the compiler, and whether somebody had to ask the tools for it.
    fn asked(&self) -> (String, bool) {
        self.asked_in(&self.repo.dir)
    }

    fn asked_in(&self, dir: &Path) -> (String, bool) {
        let log = self.repo.beside("asked");
        let _ = fs::remove_file(&log);
        let notes = Environment::observe_with(&self.variables, dir, &self.key, true).unwrap().notes();
        let version = notes.into_iter().find(|it| it.0 == "rustc").unwrap().1;
        let times = fs::read_to_string(log).unwrap_or_default().lines().count();
        assert!([0, 3].contains(&times), "{times}");
        (version, times > 0)
    }
}

fn new(version: &str) -> (String, bool) {
    (version.into(), true)
}

fn known(version: &str) -> (String, bool) {
    (version.into(), false)
}

#[test]
fn the_tools_are_asked_again_only_when_they_may_say_something_else() {
    let mut machine = Machine::with_rustup();
    assert_eq!(machine.asked(), new("1.100.1"));
    assert_eq!(machine.asked(), known("1.100.1"));
    machine.repo.write("src/lib.rs", "edited\n");
    machine.set("TERM", "another");
    assert_eq!(machine.asked(), known("1.100.1"), "none of this has to do with them");

    // The files of the toolchain.
    machine.repo.write("../rustup/toolchains/1.100.1/lib/librustc_driver.dylib", "built again");
    assert_eq!(machine.asked(), new("1.100.1"));
    machine.repo.write("../rustup/toolchains/1.100.1/lib/rustlib/wasm32-unknown-unknown/lib/libcore.rlib", "");
    assert_eq!(machine.asked(), new("1.100.1"), "another target");
    let cargo = machine.repo.beside("rustup/toolchains/1.100.1/bin/cargo");
    fs::write(&cargo, fs::read(&cargo).unwrap()).unwrap();
    assert_eq!(machine.asked(), new("1.100.1"), "its programs");
    let toolchains = machine.repo.beside("rustup/toolchains");
    fs::rename(toolchains.join("1.100.1"), toolchains.join("old")).unwrap();
    symlink("1.100.2", toolchains.join("1.100.1")).unwrap();
    assert_eq!(machine.asked(), new("1.100.2"), "a link to another one");
    assert_eq!(machine.asked(), known("1.100.2"));
    fs::remove_file(toolchains.join("1.100.1")).unwrap();
    symlink("old", toolchains.join("1.100.1")).unwrap();
    assert_eq!(machine.asked(), new("1.100.1"), "where it leads now, though the other one is still as it was");

    let memory = machine.repo.beside("state/tools");
    let text = fs::read_to_string(&memory).unwrap();
    fs::write(&memory, text.replace(' ', " 00")).unwrap();
    assert_eq!(machine.asked(), new("1.100.1"), "a memory that somebody has touched is none");
    assert_eq!(machine.asked(), known("1.100.1"));
    machine.tool("bin/rustup", "exit 1");
    let observed = Environment::observe_with(&machine.variables, &machine.repo.dir, &machine.key, true);
    assert!(observed.is_err(), "another rustup");
}

#[test]
fn it_is_known_which_toolchain_somebody_has_chosen() {
    let mut machine = Machine::with_rustup();
    let (here, above) =
        (fs::canonicalize(&machine.repo.dir).unwrap(), fs::canonicalize(machine.repo.beside("")).unwrap());
    assert_eq!(machine.asked(), new("1.100.1"));
    machine.settings("default_toolchain = \"1.100.2\"\n");
    assert_eq!(machine.asked(), new("1.100.2"), "another one by default");
    let of_everybody = machine.repo.beside("everybody.toml");
    machine.set("RUSTUP_OVERRIDE_UNIX_FALLBACK_SETTINGS", &of_everybody);
    machine.settings("");
    fs::write(&of_everybody, "default_toolchain = \"1.100.1\"\n").unwrap();
    assert_eq!(machine.asked(), new("1.100.1"), "whoever takes care of the machine");
    fs::write(&of_everybody, "default_toolchain = \"1.100.2\"\n").unwrap();
    assert_eq!(machine.asked(), new("1.100.2"));

    machine.repo.write("../rust-toolchain", "1.100.1\n");
    assert_eq!(machine.asked(), new("1.100.1"), "a file above");
    machine.repo.write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.100.2\"\n");
    assert_eq!(machine.asked(), new("1.100.2"), "a file here");
    machine.repo.write("rust-toolchain", "1.100.1\n");
    assert_eq!(machine.asked(), new("1.100.1"), "the older name goes first");
    ["rust-toolchain", "rust-toolchain.toml"].iter().for_each(|it| fs::remove_file(here.join(it)).unwrap());
    assert_eq!(machine.asked(), known("1.100.1"), "as before");

    // The same words, but whoever is nearer wins.
    let overrides = |dir: &Path, name: &str| format!("[overrides]\n\"{}\" = \"{name}\"\n", dir.display());
    machine.settings(&overrides(&here, "1.100.2"));
    assert_eq!(machine.asked(), new("1.100.2"), "this directory in the settings");
    let below = here.join("src");
    machine.repo.write("src/rust-toolchain", "1.100.1\n");
    assert_eq!(machine.asked_in(&below), new("1.100.1"));
    fs::remove_file(below.join("rust-toolchain")).unwrap();
    assert_eq!(machine.asked_in(&below), known("1.100.2"));
    machine.settings(&overrides(&above, "1.100.2"));
    assert_eq!(machine.asked(), new("1.100.2"), "both above");
    // Nobody is lost if it goes through a link.
    symlink(&below, machine.repo.beside("link")).unwrap();
    machine.repo.write("rust-toolchain", "1.100.1\n");
    assert_eq!(machine.asked_in(&machine.repo.beside("link")), new("1.100.1"));

    machine.set("RUSTUP_TOOLCHAIN", "1.100.2");
    assert_eq!(machine.asked(), new("1.100.2"), "a variable");
    assert_eq!(machine.asked(), known("1.100.2"));
}

#[test]
fn whoever_is_not_known_is_asked_each_time() {
    let assert_unknown = |machine: &Machine, version: &str, why: &str| {
        assert_eq!([machine.asked(), machine.asked()], [new(version), new(version)], "{why}");
    };
    let mut machine = Machine::with_rustup();
    machine.set("RUSTUP_SAYS", "1.30.0");
    assert_unknown(&machine, "1.100.1", "a rustup that may look somewhere else");
    machine.set("RUSTUP_SAYS", "1.28.2");
    assert_eq!([machine.asked(), machine.asked()], [new("1.100.1"), known("1.100.1")]);
    let other = machine.repo.beside("rustup/toolchains/1.100.2");
    machine.repo.write("rust-toolchain.toml", &format!("[toolchain]\npath = \"{}\"\n", other.display()));
    assert_unknown(&machine, "1.100.2", "a path can lead anywhere");
    fs::remove_file(machine.repo.dir.join("rust-toolchain.toml")).unwrap();
    machine.set("RUSTUP_TOOLCHAIN", &other);
    assert_unknown(&machine, "1.100.2", "in a variable too");

    let mut machine = Machine::with_rustup();
    let cargo = machine.repo.beside("rustup/toolchains/1.100.1/bin/cargo");
    fs::rename(&cargo, machine.repo.beside("cargo of another toolchain")).unwrap();
    machine.tool("bin/rustup", &RUSTUP.replace("exec", "[ \"${0##*/}\" = cargo ] && chosen=1.100.2\nexec"));
    assert_unknown(&machine, "1.100.1", "a toolchain without Cargo");
    machine.tool("bin/rustup", RUSTUP);
    machine.toolchain("1.100.1");

    machine.tool("mine/rustc", "exec \"${0%/*}/../bin/rustc\" \"$@\"");
    machine.set("PATH", machine.path(&["mine", "bin"]));
    assert_unknown(&machine, "1.100.1", "nobody knows what that script looks at");
    // With nobody in between, only the files of the toolchain count.
    machine.set("PATH", machine.path(&["rustup/toolchains/1.100.2/bin"]));
    assert_eq!([machine.asked(), machine.asked()], [new("1.100.2"), known("1.100.2")]);
}

#[test]
fn whoever_asks_again_is_never_told_what_they_said_before() {
    let machine = Machine::with_rustup();
    let again = || Environment::observe_with(&machine.variables, &machine.repo.dir, &machine.key, false).unwrap();
    let before = machine.id();
    assert_eq!(again().id(), before);
    // This is nowhere where we look, so we would never know.
    machine.repo.write("../meanwhile", "[ $1 = -vV ] && echo \"${0##*/} 9.9.9\" && exit\n");
    assert_eq!(machine.asked(), known("1.100.1"));
    assert_ne!(again().id(), before);
    assert_eq!(machine.asked(), known("9.9.9"), "and it is remembered for the others");
}

#[test]
fn what_changes_while_the_tools_answer_is_not_remembered() {
    let of_toolchain = ["lib/librustc_driver.dylib", "bin/rustc"].map(|it| format!("toolchains/1.100.1/{it}"));
    for changed in of_toolchain.into_iter().chain(["settings.toml".into()]) {
        let machine = Machine::with_rustup();
        machine.repo.write("../rustup/toolchains/1.100.1/lib/librustc_driver.dylib", "");
        let file = machine.repo.beside("rustup").join(&changed);
        let (text, time) = (fs::read(&file).unwrap(), fs::metadata(&file).unwrap().modified().unwrap());
        let change = format!("echo '# more' >> '{}'", file.display());
        machine.repo.write("../meanwhile", &format!("[ $1 = -vV ] && {change} && echo \"${{0##*/}} 9.9.9\" && exit"));
        assert_eq!(machine.asked(), new("9.9.9"));
        fs::remove_file(machine.repo.beside("meanwhile")).unwrap();
        // Somebody puts it back, so it is again as it was when they were asked.
        fs::write(&file, text).unwrap();
        fs::File::open(&file).unwrap().set_modified(time).unwrap();
        assert_eq!([machine.asked(), machine.asked()], [new("1.100.1"), known("1.100.1")], "{changed}");
    }
}

#[test]
fn what_the_source_says_is_in_the_name_of_the_source() {
    let machine = Machine::new();
    let before = machine.id();
    machine.repo.write(".cargo/config.toml", "[build]\nrustflags = [\"--cfg\", \"one\"]\n");
    machine.repo.write("src/.cargo/config.toml", "[build]\n");
    let from_below = Environment::observe_with(&machine.variables, &machine.repo.dir.join("src"), &machine.key, true);
    assert_eq!((machine.id(), from_below.unwrap().id()), (before, before));
}

#[test]
fn it_says_whether_every_build_tells_rustc_something() {
    let machine = Machine::new();
    let words = "-Cllvm-args=-something-that-nobody-says";
    let tells = |dir: &str| tells_rustc(&machine.repo.dir.join(dir), words).unwrap();
    assert!(!tells(""));
    machine.repo.write("deep/.cargo/config.toml", &format!("[build]\nrustflags = [{words:?}]\n"));
    assert!(tells("deep") && !tells(""), "only those below hear it");
}

/// What a real Cargo does about it is in `cargo.rs`.
#[test]
fn it_says_who_is_already_in_front_of_rustc() {
    let mut machine = Machine::new();
    let wrapper = |machine: &Machine| machine.observe().wrapper().map(Path::to_path_buf);
    let settings = "[build]\nrustc-workspace-wrapper = \"another\"\n[env]\nrustc-wrapper = \"no\"\n";
    machine.repo.write("../home/.cargo/config.toml", settings);
    machine.set("RUSTC_WORKSPACE_WRAPPER", "another");
    assert_eq!(wrapper(&machine), None, "one for the workspace is something else");
    // Somebody has asked for it, though it is not there.
    machine.repo.write("../home/.cargo/config.toml", "[build]\nrustc-wrapper = \"nowhere\"\n");
    assert_eq!(wrapper(&machine), Some("nowhere".into()));
    machine.repo.write(".cargo/config.toml", "build.rustc-wrapper = \"tools/nowhere\"\n");
    assert_eq!(wrapper(&machine), Some(machine.repo.dir.join("tools/nowhere")));
    machine.set("CARGO_BUILD_RUSTC_WRAPPER", "/whole/nowhere");
    assert_eq!(wrapper(&machine), Some("/whole/nowhere".into()));
    machine.set("RUSTC_WRAPPER", "");
    assert_eq!(wrapper(&machine), None, "somebody wants none");
}

#[test]
fn the_terminal_and_the_session_do_not_matter() {
    let mut machine = Machine::new();
    let before = machine.id();
    for name in [
        "_",
        "PWD",
        "OLDPWD",
        "SHLVL",
        "TERM",
        "TERM_SESSION_ID",
        "COLUMNS",
        "SSH_AUTH_SOCK",
        "TMPDIR",
        "SSH_CONNECTION",
        "GPG_TTY",
        "HISTFILE",
        "LESS",
        "LESS_TERMCAP_md",
        "GIT_DIR",
        "GIT_INDEX_FILE",
        "GIT_AUTHOR_DATE",
        "GIT_CONFIG_PARAMETERS",
        "GIT_EDITOR",
        "GIT_EXEC_PATH",
        "GIT_PREFIX",
        "GIT_REFLOG_ACTION",
        "GITHEAD_53e8e220a77d4f5f4e23a4d1707b90a9a00b23c9",
        "CLAUDE_CODE_SESSION_ID",
        "GEMINI_CLI",
        "AI_AGENT",
        "VSCODE_PID",
        "CARGO_MAKEFLAGS",
        "MAKEFLAGS",
        "CARGO_TARGET_DIR",
        "CARGO_TERM_COLOR",
        "CHISPA_HOME",
        "RUSTUP_TOOLCHAIN",
        "npm_config_cache",
        "XPC_SERVICE_NAME",
        "__CFBundleIdentifier",
        "TRACEPARENT",
    ] {
        machine.set(name, "something");
        assert_eq!(machine.id(), before, "{name}");
    }
    // Git puts its own programs first when it runs a hook.
    fs::create_dir_all(machine.repo.beside("libexec/git-core")).unwrap();
    machine.set("PATH", machine.path(&["libexec/git-core", "bin", "bin"]));
    assert_eq!(machine.id(), before);
    // Nor does it matter which worktree it is, or where in it.
    fs::create_dir(machine.repo.dir.join("src")).unwrap();
    let observe = |dir: PathBuf| Environment::observe_with(&machine.variables, &dir, &machine.key, true).unwrap().id();
    assert_eq!((observe(machine.repo.dir.join("src")), observe(machine.repo.beside("bin"))), (before, before));
}

/// A script writes some of these into the program, and others say to a test what it has to do.
#[test]
fn what_a_project_calls_like_the_terminal_or_like_git_matters() {
    let mut machine = Machine::new();
    for name in [
        "GIT_BRANCH",
        "GIT_COMMIT",
        "GIT_CONFIG_GLOBAL",
        "GIT_HASH",
        "GEMINI_API_KEY",
        "CLAUDE_API_KEY",
        "HISTORY_LIMIT",
        "LESSONS",
        "OTEL_SERVICE_NAME",
        "SSH_TEST_HOST",
    ] {
        let before = machine.id();
        machine.set(name, "something");
        assert_ne!(machine.id(), before, "{name}");
    }
}

/// Whoever goes by the name of an environment has to know which variables they can forget about.
#[test]
fn the_name_is_another_one_whenever_a_variable_that_it_covers_changes() {
    let mut machine = Machine::new();
    for name in ["SOMETHING", "CC", "RUSTFLAGS", "CARGO_PROFILE_DEV_DEBUG"] {
        assert!(Environment::covers(name), "{name}");
        let ids = ["one", "another"].map(|value| {
            machine.set(name, value);
            machine.id()
        });
        assert_ne!(ids[0], ids[1], "{name}");
    }
    let others = ["PATH", "SDKROOT", "SHLVL", "CARGO_HOME", "CARGO_PKG_NAME", "RUST_RECURSION_COUNT"];
    assert!(!others.iter().any(|it| Environment::covers(it)));
    assert_eq!(Environment::covers("CPATH"), cfg!(not(target_os = "macos")), "Apple can have added it");
}

/// On a Mac, `/usr/bin/git` starts the real one with variables that whoever commits does not have.
#[test]
#[cfg(target_os = "macos")]
fn what_apple_adds_for_a_hook_does_not_matter_unless_somebody_else_compiles() {
    let mut machine = Machine::new();
    let sdk = |machine: &Machine| fs::canonicalize(machine.repo.beside("Xcode/SDKs/MacOSX.sdk")).unwrap();
    machine.repo.write("../Xcode/SDKs/MacOSX27.0.sdk/SDKSettings.json", "{}");
    symlink("MacOSX27.0.sdk", machine.repo.beside("Xcode/SDKs/MacOSX.sdk")).unwrap();
    machine.set("DEVELOPER_DIR", machine.repo.beside("Xcode"));
    machine.set("PATH", "/usr/bin:/bin");
    machine.set("RUSTC", machine.repo.beside("bin/rustc"));
    // There is no Cargo there, but there is in the path of people.
    machine.repo.write("../only cargo/cargo", "");
    fs::copy(machine.repo.beside("bin/cargo"), machine.repo.beside("only cargo/cargo")).unwrap();
    machine.set("PATH", machine.path(&["only cargo"]));
    let hook = |machine: &mut Machine| {
        let before = machine.id();
        machine.set("SDKROOT", sdk(machine));
        assert_eq!(machine.id(), before);
        machine.set("CPATH", "/usr/local/include");
        machine.set("LIBRARY_PATH", "/usr/local/lib");
        let inside = machine.id();
        machine.variables.retain(|it| !["SDKROOT", "CPATH", "LIBRARY_PATH"].contains(&it.0.to_str().unwrap()));
        inside == before
    };
    assert_eq!(machine.note("SDK").unwrap(), "MacOSX27.0");
    assert!(hook(&mut machine));
    machine.set("CC", "clang");
    assert!(hook(&mut machine), "that is Apple's too");
    machine.set("CC", machine.repo.beside("bin/cc"));
    assert!(!hook(&mut machine));
    machine.set("CC", "cc");
    machine.set("PATH", machine.path(&["only cargo", "bin"]));
    assert!(!hook(&mut machine));

    let before = machine.id();
    for (name, value) in [("CPATH", "/opt/include"), ("SDKROOT", "/nowhere"), ("DEVELOPER_DIR", "/nowhere")] {
        machine.set(name, value);
        assert_ne!(machine.id(), before, "{name}");
    }
}

#[test]
fn values_never_leave() {
    let mut machine = Machine::new();
    machine.set("API_TOKEN", "hunter2");
    let environment = machine.observe();
    let shown = format!("{environment:?} {:?} {}", environment.notes(), environment.id());
    assert!(shown.contains("API_TOKEN") && !shown.contains("hunter2"));
    let hash = machine.note("API_TOKEN").unwrap();
    assert!(!blake3::hash(b"hunter2").to_hex().contains(&hash), "whoever tries values would find it");
    // Nor can somebody who knows everything else try values until the name fits.
    machine.key = Key::open(&machine.repo.beside("another state")).unwrap();
    assert_ne!(machine.note("API_TOKEN").unwrap(), hash);
    assert_ne!(machine.id(), environment.id());
}

/// Somebody will write them to a log one day.
#[test]
fn values_are_not_in_what_is_shown_to_programmers() {
    let mut machine = Machine::new();
    machine.set("RUSTC_WRAPPER", "/hunter2/wrapper");
    machine.repo.set("API_TOKEN", Path::new("hunter2"));
    let (repo, environment) = (&machine.repo, machine.observe());
    let shadow = Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap();
    let shown = format!("{environment:?} {:?} {:?} {shadow:?}", repo.worktree(), repo.snapshot());
    assert!(shown.contains("RUSTC_WRAPPER") && shown.contains("Worktree"));
    assert!(!shown.contains("hunter2"), "{shown}");
}

#[test]
fn without_tools_it_says_why() {
    let mut machine = Machine::new();
    machine.repo.write("../bin/rustc", "#!/bin/sh\necho 'error: toolchain 1.2.3 is not installed' >&2\nexit 1\n");
    let observe = |machine: &Machine| {
        Environment::observe_with(&machine.variables, &machine.repo.dir, &machine.key, true).unwrap_err().to_string()
    };
    assert_eq!(observe(&machine), "cannot name rustc: error: toolchain 1.2.3 is not installed");
    // It does not say where, because that is the value of a variable.
    machine.set("RUSTC", "/nowhere/rustc");
    assert_eq!(observe(&machine), "cannot name rustc: it does not start: No such file or directory (os error 2)");
}

#[test]
fn this_machine_has_what_it_takes() {
    let repo = Repo::new();
    let key = Key::open(&repo.beside("state")).unwrap();
    let environment = Environment::observe(Path::new(env!("CARGO_MANIFEST_DIR")), &key).unwrap();
    let names: Vec<_> = environment.notes().into_iter().map(|it| it.0).collect();
    let expected: &[&str] = if cfg!(target_os = "macos") {
        &["rustc", "cargo", "cc", "ld", "SDK", "system"]
    } else {
        &["rustc", "cargo", "cc", "ld", "system"]
    };
    for name in expected {
        assert!(names.iter().any(|it| it == name), "{name} is not in {names:?}");
    }
}

#[test]
fn a_key_is_made_once_and_only_for_us() {
    let repo = Repo::new();
    let home = repo.beside("a/state");
    let hash = |key: &Key| key.hash(b"something");
    let first = Key::open(&home).unwrap();
    assert_eq!(hash(&Key::open(&home).unwrap()), hash(&first));
    let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o777;
    assert_eq!((mode(&home), mode(&home.join("key"))), (0o700, 0o600));
    assert_eq!(fs::read_dir(&home).unwrap().count(), 1);
    // Half of a key is none.
    fs::write(home.join("key"), "short").unwrap();
    let second = Key::open(&home).unwrap();
    assert_ne!(hash(&second), hash(&first));
    assert_eq!(hash(&Key::open(&home).unwrap()), hash(&second));
    // Nobody waits forever for something that can never be read.
    fs::remove_file(home.join("key")).unwrap();
    symlink("nowhere", home.join("key")).unwrap();
    assert!(Key::open(&home).is_err());

    let home = repo.beside("together");
    let keys: Vec<_> = thread::scope(|scope| {
        let open = || hash(&Key::open(&home).unwrap());
        let all: Vec<_> = (0..16).map(|_| scope.spawn(open)).collect();
        all.into_iter().map(|it| it.join().unwrap()).collect()
    });
    assert!(keys.iter().all(|it| *it == keys[0]));
}
