//! What a real Cargo does: in a copy it builds again what it should and nothing else, and it obeys the configuration
//! that we say.

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::thread;
use std::time::{Duration, SystemTime};

use super::*;
use crate::Shadow;
use crate::environment::wrapper_in;
use crate::shell::Shell;

/// A workspace of three crates, each one built on the one before, and one that is alone.
struct Workspace {
    repo: Repo,
    copy: Shadow,
}

const NAMES: [&str; 4] = ["first", "second", "third", "alone"];

impl Workspace {
    fn new() -> Self {
        Self::with_rule("/target\n")
    }

    /// With a line for the ignore file about the target directory, or without one.
    fn with_rule(about_target: &str) -> Self {
        let repo = Repo::new();
        repo.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n");
        repo.write(".gitignore", &format!("{about_target}/crates/third/generated.txt\n"));
        for (at, name) in NAMES.iter().enumerate() {
            let needs = match at {
                1 | 2 => format!("[dependencies]\n{0} = {{ path = \"../{0}\" }}\n", NAMES[at - 1]),
                _ => String::new(),
            };
            let package = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{needs}");
            repo.write(&format!("crates/{name}/Cargo.toml"), &package);
            repo.write(&format!("crates/{name}/src/lib.rs"), "pub fn number() -> u32 { 1 }\n");
        }
        repo.write("crates/third/build.rs", "fn main() { println!(\"cargo::rerun-if-changed=generated.txt\"); }\n");
        repo.write("crates/third/generated.txt", "made by a script\n");
        let lock = NAMES.map(|name| match name {
            "second" => {
                "[[package]]\nname = \"second\"\nversion = \"0.1.0\"\ndependencies = [\n \"first\",\n]\n".into()
            }
            "third" => "[[package]]\nname = \"third\"\nversion = \"0.1.0\"\ndependencies = [\n \"second\",\n]\n".into(),
            name => format!("[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\n"),
        });
        let mut lock = lock;
        lock.sort();
        repo.write("Cargo.lock", &format!("version = 4\n\n{}", lock.join("\n")));
        repo.commit();
        let copy = Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap();
        Self { repo, copy }
    }

    /// Brings the copy up to date and builds there. Says what Cargo had to build.
    fn build(&mut self) -> BTreeSet<String> {
        self.build_in(None)
    }

    /// The same in a target directory, or in the one that Cargo takes if nobody says anything.
    fn build_in(&mut self, target: Option<PathBuf>) -> BTreeSet<String> {
        let updated = self.copy.update(&self.repo.snapshot()).unwrap();
        assert!(updated.missing.is_empty());
        // Cargo looks at times, and a test is faster than a person.
        thread::sleep(Duration::from_millis(20));
        let mut command = Command::new(tools().join("cargo"));
        command.args(["build", "--workspace", "--offline", "--locked", "--message-format=json", "-j", "2"]);
        command.current_dir(self.copy.root()).env_clear();
        command.env("PATH", std::env::var_os("PATH").unwrap());
        command.env("RUSTC", tools().join("rustc"));
        command.env("CARGO_HOME", self.repo.beside("cargo home"));
        command.envs(target.map(|it| ("CARGO_TARGET_DIR", it)));
        let output = command.output().unwrap();
        let (said, errors) = (String::from_utf8(output.stdout).unwrap(), String::from_utf8_lossy(&output.stderr));
        assert!(output.status.success(), "{errors}");
        let built = said.lines().filter(|it| it.contains("\"compiler-artifact\"") && it.contains("\"fresh\":false"));
        let name =
            |line: &str| NAMES.iter().find(|name| line.contains(&format!("crates/{name}/"))).unwrap().to_string();
        built.map(name).collect()
    }

    /// Everything that Cargo has made in the copy, with what the system says of it.
    fn made(&self) -> BTreeMap<PathBuf, (u64, u64, SystemTime)> {
        let mut made = BTreeMap::new();
        let mut paths = vec![self.copy.root().join("target")];
        while let Some(path) = paths.pop() {
            let about = fs::symlink_metadata(&path).unwrap();
            if about.is_dir() {
                paths.extend(fs::read_dir(&path).unwrap().map(|it| it.unwrap().path()));
            }
            made.insert(path, (about.ino(), about.len(), about.modified().unwrap()));
        }
        made
    }
}

/// The directory of the tools that run this test.
pub(super) fn tools() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO").unwrap()).with_file_name("")
}

/// Files with what they say, and variables.
type Case = (&'static [(&'static str, &'static str)], &'static [(&'static str, &'static str)]);

const NEAR: &str = ".cargo/config.toml";
const FAR: &str = "../.cargo/config.toml";
const HOME: &str = "../cargo/config.toml";
const ONE: &str = "[build]\nrustc-wrapper = \"one\"\n";
const TWO: &str = "[build]\nrustc-wrapper = \"two\"\n";
const NONE: &str = "[build]\nrustc-wrapper = \"\"\n";
/// There is one with this name in several places.
const BELOW: &str = "[build]\nrustc-wrapper = \"tools/below\"\n";
const WRAPPERS: [Case; 24] = [
    (&[], &[]),
    (&[(NEAR, ONE)], &[]),
    (&[(NEAR, ONE)], &[("RUSTC_WRAPPER", "")]),
    (&[(NEAR, ONE)], &[("CARGO_BUILD_RUSTC_WRAPPER", "")]),
    (&[(NEAR, ONE)], &[("CARGO_BUILD_RUSTC_WRAPPER", "two")]),
    (&[], &[("RUSTC_WRAPPER", "one"), ("CARGO_BUILD_RUSTC_WRAPPER", "two")]),
    (&[], &[("RUSTC_WRAPPER", ""), ("CARGO_BUILD_RUSTC_WRAPPER", "two")]),
    (&[(NEAR, ONE), (FAR, TWO)], &[]),
    (&[(NEAR, NONE), (FAR, TWO)], &[]),
    (&[(NEAR, "[build]\njobs = 1\n"), (FAR, TWO)], &[]),
    (&[(".cargo/config", ONE), (NEAR, TWO)], &[]),
    (&[(HOME, ONE)], &[]),
    (&[(HOME, ONE), (FAR, TWO)], &[]),
    (&[(NEAR, "include = [\"a.toml\", \"b.toml\"]\n"), (".cargo/a.toml", ONE), (".cargo/b.toml", TWO)], &[]),
    (&[(NEAR, "include = [\"a.toml\", \"b.toml\"]\n"), (".cargo/a.toml", ONE), (".cargo/b.toml", "")], &[]),
    (&[(NEAR, "include = [\"a.toml\"]\nbuild.rustc-wrapper = \"two\"\n"), (".cargo/a.toml", ONE)], &[]),
    (
        &[
            (NEAR, "include = [\"a.toml\"]\n"),
            (".cargo/a.toml", "include = [\"b.toml\"]\nbuild.rustc-wrapper = \"two\"\n"),
            (".cargo/b.toml", ONE),
        ],
        &[],
    ),
    (&[(NEAR, "include = [{ path = \"a.toml\", optional = true }]\n"), (FAR, ONE)], &[]),
    (&[(NEAR, BELOW)], &[]),
    (&[(FAR, BELOW)], &[]),
    (&[(HOME, BELOW)], &[]),
    (&[(NEAR, "include = [\"deep/a.toml\"]\n"), (".cargo/deep/a.toml", BELOW)], &[]),
    (&[(NEAR, "include = [\"../a.toml\"]\n"), ("a.toml", BELOW)], &[]),
    (&[], &[("RUSTC_WRAPPER", "tools/below")]),
];

/// Starts Cargo, and sees which program it puts in front of rustc.
fn check_wrapper(case: Case) {
    let mut repo = Repo::new();
    repo.write("Cargo.toml", "[package]\nname = \"leaf\"\nedition = \"2024\"\n[workspace]\n");
    repo.write("src/lib.rs", "");
    for place in ["../bin/one", "../bin/two", "../tools/below", "tools/below", ".cargo/tools/below"] {
        repo.program(place, "#!/bin/sh\necho \"$0\" > \"$SEEN\"\nexec \"$@\"\n");
    }
    let path = std::env::var_os("PATH").unwrap();
    let path = [repo.beside("bin"), tools()].into_iter().chain(std::env::split_paths(&path));
    repo.set("PATH", Path::new(&std::env::join_paths(path).unwrap()));
    let (seen, home, target) = (repo.beside("seen"), repo.beside("cargo"), repo.beside("target"));
    repo.set("SEEN", &seen);
    repo.set("CARGO_HOME", &home);
    repo.set("CARGO_TARGET_DIR", &target);
    case.0.iter().for_each(|(path, text)| repo.write(path, text));
    case.1.iter().for_each(|(name, value)| repo.set(name, Path::new(value)));

    let mut cargo = Command::new(tools().join("cargo"));
    // It asks rustc about the machine, and builds nothing.
    cargo.args(["tree", "--offline"]).current_dir(&repo.dir).env_clear().envs(repo.environment.clone());
    let output = cargo.output().unwrap();
    assert!(output.status.success(), "{case:?}: {}", String::from_utf8_lossy(&output.stderr));
    let real = fs::read_to_string(seen).ok().map(|it| fs::canonicalize(it.trim_end()).unwrap());

    let shell = Shell { variables: &repo.environment, dir: &repo.dir };
    let ours = wrapper_in(shell).unwrap().map(|it| fs::canonicalize(shell.find(it).unwrap().unwrap()).unwrap());
    assert_eq!(ours, real, "{case:?}");
}

#[test]
fn cargo_puts_in_front_of_rustc_who_we_say() {
    crate::pool::each(WRAPPERS.to_vec(), |case, _| {
        check_wrapper(case);
        Ok(())
    })
    .unwrap();
}

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(ToString::to_string).collect()
}

/// By itself Cargo does not see it. What it remembers is where the link led, or for a file outside of the package and
/// in older versions only its name, and nobody has written any of these files since then.
#[test]
fn it_builds_what_depends_on_a_link_that_leads_somewhere_else() {
    for (folder, from_there) in [("crates/alone/shared", "../shared"), ("shared", "../../../shared")] {
        let mut workspace = Workspace::new();
        let library = "crates/alone/src/lib.rs";
        for file in ["one", "two"] {
            workspace.repo.write(&format!("{folder}/{file}.rs"), "pub fn number() {}\n");
        }
        workspace.repo.remove(library);
        workspace.repo.link(library, &format!("{from_there}/one.rs"));
        assert_eq!(workspace.build(), names(&NAMES));
        workspace.repo.remove(library);
        workspace.repo.link(library, &format!("{from_there}/two.rs"));
        assert_eq!(workspace.build(), names(&["alone"]), "{folder}");
        workspace.repo.write(&format!("{folder}/three.rs"), "pub fn number() {}\n");
        workspace.repo.remove(library);
        workspace.repo.link(library, &format!("{from_there}/three.rs"));
        assert_eq!(workspace.build(), names(&["alone"]), "{folder}: the file is as new as the link to it");
        workspace.repo.remove(library);
        workspace.repo.write(library, "pub fn number() {}\n");
        assert_eq!(workspace.build(), names(&["alone"]), "{folder}: a file has taken its place");
        assert_eq!(workspace.build(), names(&[]));
    }
}

#[test]
fn it_builds_what_depends_on_a_change_and_nothing_else() {
    let mut workspace = Workspace::new();
    assert_eq!(workspace.build(), names(&NAMES));
    assert_eq!(workspace.build(), names(&[]));

    // The change has a time from before the first build, as when somebody goes back in an editor or in Git.
    let edit = |workspace: &Workspace, path: &str, text: &str| {
        workspace.repo.write(path, text);
        let file = fs::File::options().write(true).open(workspace.repo.dir.join(path)).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)).unwrap();
    };
    let two = "pub fn number() -> u32 { 2 }\n";
    let one = "pub fn number() -> u32 { 1 }\n";
    edit(&workspace, "crates/second/src/lib.rs", two);
    assert_eq!(workspace.build(), names(&["second", "third"]));
    edit(&workspace, "crates/alone/src/lib.rs", two);
    assert_eq!(workspace.build(), names(&["alone"]));

    // Back to the first one. What Cargo has is from the other.
    edit(&workspace, "crates/second/src/lib.rs", one);
    edit(&workspace, "crates/alone/src/lib.rs", one);
    assert_eq!(workspace.build(), names(&["second", "third", "alone"]));
    assert_eq!(workspace.build(), names(&[]));

    // Saved again without a change, committed, and in another branch and back.
    workspace.repo.write("crates/first/src/lib.rs", one);
    workspace.repo.commit();
    assert_eq!(workspace.build(), names(&[]));
    workspace.repo.git(["checkout", "-q", "-b", "other"]);
    edit(&workspace, "crates/first/src/lib.rs", two);
    workspace.repo.commit();
    workspace.repo.git(["checkout", "-q", "main"]);
    assert_eq!(workspace.build(), names(&[]));

    // What Git ignores counts for Cargo.
    edit(&workspace, "crates/third/generated.txt", "made again\n");
    assert_eq!(workspace.build(), names(&["third"]));
    assert_eq!(workspace.build(), names(&[]));

    // A file that goes away and one that comes.
    edit(&workspace, "crates/second/src/lib.rs", "mod more;\npub use more::number;\n");
    edit(&workspace, "crates/second/src/more.rs", one);
    assert_eq!(workspace.build(), names(&["second", "third"]));
    workspace.repo.remove("crates/second/src/more.rs");
    edit(&workspace, "crates/second/src/lib.rs", one);
    assert_eq!(workspace.build(), names(&["second", "third"]));
}

/// As many do with a schema, or for another language. Whoever has built in the worktree has that file there, and Git
/// ignores it.
#[test]
fn what_a_build_script_writes_next_to_the_source_is_as_in_the_worktree() {
    let (made, text) = ("crates/second/src/made.rs", "pub fn number() -> u32 { 1 }\n");
    let with_script = || {
        let workspace = Workspace::with_rule(&format!("/target\n/{made}\n"));
        let script = format!(
            "fn main() {{\n    println!(\"cargo::rerun-if-changed=build.rs\");\n    \
             std::fs::write(\"src/made.rs\", {text:?}).unwrap();\n}}\n"
        );
        workspace.repo.write("crates/second/build.rs", &script);
        workspace.repo.write("crates/second/src/lib.rs", "mod made;\npub use made::number;\n");
        workspace
    };
    let mut workspace = with_script();
    workspace.repo.write(made, text);
    assert_eq!(workspace.build(), names(&NAMES));
    assert_eq!(workspace.build(), names(&[]), "no script runs again");
    // There it has run again, and it says the same.
    workspace.repo.write(made, text);
    assert_eq!(workspace.build(), names(&[]));

    // Nobody has built in this one. So what the script leaves in the copy goes, and it has to write it each time.
    let mut workspace = with_script();
    assert_eq!(workspace.build(), names(&NAMES));
    for _ in 0..2 {
        assert_eq!(workspace.build(), names(&["second", "third"]));
    }
}

#[test]
fn what_cargo_makes_in_the_copy_stays_there() {
    // The last one is a project that forgot to ignore it.
    for rule in ["/target\n", "target/\n", ""] {
        let mut workspace = Workspace::with_rule(rule);
        assert_eq!(workspace.build(), names(&NAMES));
        let update = |workspace: &mut Workspace, written: &[&str]| {
            let before = workspace.made();
            let updated = workspace.copy.update(&workspace.repo.snapshot()).unwrap();
            assert_eq!((updated.written, updated.removed), (paths(written), paths(&[])), "{rule:?}");
            assert_eq!(workspace.made(), before, "{rule:?}");
        };
        update(&mut workspace, &[]);
        update(&mut workspace, &[]);
        assert_eq!(workspace.build(), names(&[]), "{rule:?}");
        workspace.repo.write("crates/third/src/lib.rs", "pub fn number() -> u32 { 3 }\n");
        update(&mut workspace, &["crates/third/src/lib.rs"]);
        assert_eq!(workspace.build(), names(&["third"]), "{rule:?}");
    }
}

#[test]
fn somebody_who_cannot_build_there_has_another_place() {
    let mut workspace = Workspace::new();
    let place = Some(workspace.copy.target("stock"));
    assert_eq!(workspace.build_in(place.clone()), names(&NAMES));
    assert_eq!(workspace.build_in(place), names(&[]));
    assert!(!workspace.copy.root().join("target").exists());
}

/// People with a worktree for each agent often have them around a repository that has no files of its own.
#[test]
fn it_builds_in_the_copy_of_a_worktree_of_a_bare_repository() {
    let mut workspace = Workspace::new();
    let linked = workspace.repo.beside("linked");
    workspace.repo.git(["worktree", "add", "-q", linked.to_str().unwrap()]);
    workspace.repo.git(["config", "core.bare", "true"]);
    workspace.repo.dir = linked;
    workspace.copy = Shadow::open(&workspace.repo.beside("copies"), &workspace.repo.worktree()).unwrap();
    // Cargo asks which files there are in the package that has a build script.
    assert_eq!(workspace.build(), names(&NAMES));

    // Older versions of Cargo ask another library, which knows a worktree by this file.
    let link = workspace.copy.root().join(".git");
    let dir = fs::read_to_string(&link).unwrap();
    let back = Path::new(dir.trim().strip_prefix("gitdir: ").unwrap()).join("gitdir");
    assert_eq!(fs::read_to_string(back).unwrap().trim(), link.to_str().unwrap());
}

#[test]
fn a_build_that_fails_is_not_forgotten() {
    let mut workspace = Workspace::new();
    workspace.build();
    workspace.repo.write("crates/second/src/lib.rs", "pub fn number() -> u32 { \"no\" }\n");
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| workspace.build()));
    assert!(failed.is_err());
    workspace.repo.write("crates/second/src/lib.rs", "pub fn number() -> u32 { 3 }\n");
    assert_eq!(workspace.build(), names(&["second", "third"]));
}
