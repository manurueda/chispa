//! The compilers of others, for real. Nobody has to have them, so these tests only run if somebody asks for them and
//! says which one is here:
//!
//! ```sh
//! REAL_ENGINE=ohm cargo test -p chispa --test engines -- --ignored
//! ```
//!
//! [The machines of GitHub](../../../.github/workflows/engines.yml) do that every week, on Linux.

mod common;

use common::{Desk, LEAF};
use serde_json::Value;

fn engine() -> String {
    std::env::var("REAL_ENGINE").expect("REAL_ENGINE says which one is here")
}

/// Some are only asked whether the program is valid.
fn action() -> &'static str {
    if engine() == "forge" { "check" } else { "test" }
}

/// What it says, and stock Rust if it cannot tell.
fn ask(desk: &Desk) -> Value {
    desk.json(&[action(), "--workspace", "--engine", &engine()])
}

/// What it has earned here.
fn trust(desk: &Desk) -> Value {
    let all = desk.json(&["engines"])["engines"].take();
    all.as_array().unwrap().iter().find(|it| it["name"] == engine().as_str()).unwrap()["trust"].clone()
}

#[test]
#[ignore = "needs a compiler of others"]
fn it_keeps_every_rule() {
    let said = Desk::new().chispa(&["engines", "try", &engine()]);
    assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
}

#[test]
#[ignore = "needs a compiler of others"]
fn stock_rust_confirms_what_it_says() {
    let desk = Desk::new();
    let first = ask(&desk);
    assert_eq!(
        (&first["verdict"], &first["engine"]["name"]),
        (&"provisional_pass".into(), &engine().into()),
        "{first}"
    );
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_pass");

    desk.project.write("leaf/src/lib.rs", "pub fn add(a: u64, b: u64) -> u64 {\n    a + b;\n}\n");
    let mistake = ask(&desk);
    assert_eq!((&mistake["verdict"], &mistake["errors"][0]["code"]), (&"provisional_fail".into(), &"E0308".into()));
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_fail");
    let trust = trust(&desk);
    assert_eq!((&trust["compared"], &trust["wrong"]), (&2.into(), &0.into()), "{trust}");
}

/// Something is not used, and the source says that this is an error.
const LINT: &str = "#![deny(unused_variables)]\npub fn add(a: u64, b: u64) -> u64 {\n    let c = a;\n    a + b\n}\n";

/// Makes the program another one if it is not stock Rust that builds it. A mistake of an engine looks like that.
fn only_stock_rust_refuses(desk: &Desk) {
    let script = r#"fn main() {
    println!("cargo::rustc-check-cfg=cfg(fast)");
    if std::env::var("OUT_DIR").unwrap().contains("/ENGINE/") {
        println!("cargo::rustc-cfg=fast");
    }
}
"#;
    desk.project.write("leaf/build.rs", &script.replace("ENGINE", &engine()));
    let refused = "#[cfg(not(fast))]\ncompile_error!(\"stock Rust refuses this\");\n";
    desk.project.write("leaf/src/lib.rs", &format!("{LEAF}{refused}"));
}

#[test]
#[ignore = "needs a compiler of others"]
fn when_it_is_wrong_stock_rust_says_so_and_nobody_uses_it_again() {
    let desk = Desk::new();
    only_stock_rust_refuses(&desk);
    let first = ask(&desk);
    assert_eq!(first["verdict"], "provisional_pass", "{first}");
    let end = desk.json(&["wait"]);
    assert_eq!(end["verdict"], "contradicted", "{end}");
    assert_eq!(trust(&desk)["is_out"], true);
}

/// What stock Rust says in the end, when nothing that they have said was wrong.
fn end(desk: &Desk) -> Value {
    ask(desk);
    let end = desk.json(&["wait"]);
    assert_eq!(trust(desk)["wrong"], 0, "{end}");
    end["verdict"].clone()
}

/// Each version of Rust has more of them, so one that has another version cannot tell.
#[test]
#[ignore = "needs a compiler of others"]
fn a_lint_is_not_held_against_anybody() {
    let desk = Desk::new();
    desk.project.write("leaf/src/lib.rs", LINT);
    assert_eq!(end(&desk), "confirmed_fail");
}

#[test]
#[ignore = "needs a compiler of others"]
fn what_does_not_link_is_not_held_against_anybody() {
    let desk = Desk::new();
    let nowhere = "unsafe extern \"C\" {\n    safe fn there_is_no_such_function();\n}\n\n#[test]\nfn calls_it() {\n    there_is_no_such_function();\n}\n";
    desk.project.write("leaf/tests/outside.rs", nowhere);
    // Whoever only checks does not link.
    assert_eq!(end(&desk), if action() == "test" { "confirmed_fail" } else { "confirmed_pass" });
}

/// The project pins one, and some of them bring their own. Whoever reads a verdict has to know which one it was.
#[test]
#[ignore = "needs a compiler of others"]
fn its_version_says_which_rust_it_had() {
    let desk = Desk::new();
    desk.project.write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.96.1\"\n");
    let script = r#"fn main() {
    let rustc = std::process::Command::new(std::env::var_os("RUSTC").unwrap()).arg("-V").output().unwrap();
    println!("cargo::warning={}", String::from_utf8(rustc.stdout).unwrap());
}
"#;
    desk.project.write("leaf/build.rs", script);
    let run = |program: &str, args: &[&str]| {
        // `cargo test` has chosen one for all that it starts.
        let output = desk.command(program).env_remove("RUSTUP_TOOLCHAIN").args(args).output().unwrap();
        (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
    };
    // If it is not here yet, rustup gets it now.
    assert!(run("rustc", &["-V"]).0.starts_with("rustc 1.96.1 "));
    let (said, text) = run("chispa", &[action(), "-p", "leaf", "--json", "--engine", &engine()]);
    let said: Value = serde_json::from_str(&said).unwrap();
    let version = said["engine"]["version"].as_str().unwrap();
    let rust = version.rsplit_once("Rust ").map_or(version, |it| it.1);
    assert!(text.contains(&format!(": rustc {rust}\n")), "{version}: {text}");
}
