//! What becomes of the answers that somebody got with a result of the shared cache that was wrong.
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Desk, Said};

/// Nobody sees that somebody asks this, and it is not the same for everybody.
const LEAVES_CORES: &str = r#"unsafe extern "C" { fn getrlimit(what: i32, limits: *mut [u64; 2]) -> i32; }

fn leaves_cores() -> bool {
    let mut limits = [0; 2];
    assert_eq!(unsafe { getrlimit(4, &mut limits) }, 0);
    limits[0] > 0
}
"#;

/// A repository where `leaf` has something in its code that depends on that, and `plain` prints it.
fn desk() -> Desk {
    let desk = Desk::new();
    let package = |name: &str| format!("[package]\nname = {name:?}\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    desk.project.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\", \"mac\", \"plain\"]\nresolver = \"3\"\n");
    desk.project.write("mac/Cargo.toml", &format!("{}\n[lib]\nproc-macro = true\n", package("mac")));
    let mac = "#[proc_macro]\npub fn leaves(_: proc_macro::TokenStream) -> proc_macro::TokenStream {\n    \
               leaves_cores().to_string().parse().unwrap()\n}\n";
    desk.project.write("mac/src/lib.rs", &format!("{LEAVES_CORES}\n{mac}"));
    desk.project.write("leaf/Cargo.toml", &format!("{}\n[dependencies]\nmac.path = \"../mac\"\n", package("leaf")));
    desk.project.write("leaf/src/lib.rs", "pub fn left() -> bool {\n    mac::leaves!()\n}\n");
    let test = "#[test]\nfn is_as_it_was_when_it_was_compiled() {\n    assert_eq!(leaf::left(), leaves_cores());\n}\n";
    desk.project.write("leaf/tests/outside.rs", &format!("{LEAVES_CORES}\n{test}"));
    desk.project.write("plain/Cargo.toml", &format!("{}\n[dependencies]\nleaf.path = \"../leaf\"\n", package("plain")));
    desk.project.write("plain/src/main.rs", "fn main() {\n    println!(\"{}\", leaf::left());\n}\n");
    assert!(desk.command("cargo").args(["generate-lockfile", "--offline"]).status().unwrap().success());
    assert!(desk.commit("second").status.success());
    desk
}

/// Asks where a program that breaks may leave its memory in a file, or where not. Whoever confirms checks so many of
/// each hundred results.
fn chispa(desk: &Desk, dir: &Path, leaves_cores: bool, checks: &str, args: &[&str]) -> Said {
    let shell = format!("ulimit -S -c {}; exec chispa \"$@\"", u8::from(leaves_cores));
    let mut command = desk.command("/bin/sh");
    command.args(["-c", &shell, "sh"]).args(args).current_dir(dir).env("CHISPA_CHECKS", checks);
    let output = command.output().unwrap();
    let text = |it: Vec<u8>| String::from_utf8(it).unwrap();
    Said { code: output.status.code(), out: text(output.stdout), err: text(output.stderr) }
}

#[track_caller]
fn prints(program: PathBuf) -> String {
    let Ok(output) = Command::new(&program).output() else { panic!("{} is not there", program.display()) };
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn no_answer_from_before_counts() {
    let desk = desk();
    let one = desk.project.root();
    let two = desk.home.path().join("two");
    assert!(desk.git(&["worktree", "add", "-q", two.to_str().unwrap()]).status.success());
    let ask = |dir: &Path, leaves_cores, checks, args: &[&str]| chispa(&desk, dir, leaves_cores, checks, args);
    // With a macro in the workspace, Cargo gives other names to the same libraries when it is about to test them.
    for command in ["build", "test", "check"] {
        assert_eq!(ask(one, false, "0", &[command]).code, Some(0));
    }
    let is_known = |leaves_cores| ask(one, leaves_cores, "0", &["check"]).err.contains("Reused the answer");
    assert!(is_known(false));
    let said = ask(one, false, "0", &["wait"]);
    assert!(said.out.contains("CONFIRMED  passed"), "{}{}", said.out, said.err);

    // Here everything should be compiled again, and nobody knows that yet.
    assert_eq!(ask(&two, true, "0", &["build"]).code, Some(0));
    assert_eq!(prints(two.join("target/debug/plain")), "false\n");
    // Another question about the same, because everybody already knows the answer to the other one.
    ask(&two, true, "100", &["test", "--workspace"]);
    let list = desk.home.path().join("chispa/state/mistakes");
    desk.until("somebody finds out", || list.exists());

    // The one that was here before hears of it too.
    for dir in [one, &two] {
        let said = ask(dir, true, "0", &["status"]);
        assert!(said.out.starts_with("THE CACHE WAS WRONG  about leaf 0.1.0, "), "{}", said.out);
        assert!(said.out.contains("Not the same here: what the shared cache was wrong about."), "{}", said.out);
    }
    let said = ask(&two, true, "0", &["test"]);
    assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
    assert!(said.out.starts_with("THE CACHE WAS WRONG"), "{}", said.out);
    assert_eq!(prints(two.join("target/chispa/debug/plain")), "true\n");
    let said = ask(&two, true, "0", &["wait"]);
    assert!(said.out.starts_with("CONFIRMED  passed"), "once is enough: {}{}", said.out, said.err);
    // Where the person builds it is put right as well.
    assert_eq!(ask(&two, true, "0", &["build"]).code, Some(0));
    assert_eq!(prints(two.join("target/debug/plain")), "true\n");

    assert!(ask(&two, true, "0", &["doctor"]).out.contains("The shared cache was wrong about leaf 0.1.0"));
    assert!(ask(&two, true, "0", &["cache"]).out.contains("IT WAS WRONG 1 times"));
    // Whoever has it shared again does not get the old answers with it.
    let cache = desk.home.path().join("chispa/cache");
    fs::remove_dir_all(cache.join("wrong")).unwrap();
    assert!(!is_known(false), "nobody has asked that again");
}
