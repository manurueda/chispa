//! Build scripts that have `make` or `cmake` compile something in C.
//!
//! Such a script does not ask for a turn. What it starts takes its threads from Cargo, and what we do in between must
//! change neither that nor what comes out.

use std::fs;
use std::process::Command;

use crate::desk::{ABOVE_C, Desk, Worktree, answering, files};

/// Compiles five sources, and writes down when it starts and ends with each one.
const MAKEFILE: &str = "\
OBJECTS = native.o 1.o 2.o 3.o 4.o

libnative.a: $(OBJECTS)
\tar rcs $@ $(OBJECTS)

%.o: $(HERE)/%.c
\t@echo + >> jobs; sleep 0.2; cc -c $< -o $@; echo - >> jobs
";

/// It tells `make` about the threads of Cargo, as those crates do that call it.
const WITH_MAKE: &str = r#"
use std::env::var;
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=native.c");
    let [here, out] = ["CARGO_MANIFEST_DIR", "OUT_DIR"].map(|it| var(it).unwrap());
    let _ = std::fs::remove_file(format!("{out}/jobs"));
    let mut make = Command::new("make");
    make.args(["-B", "-f", &format!("{here}/Makefile"), &format!("HERE={here}")]).current_dir(&out);
    let output = make.env("MAKEFLAGS", var("CARGO_MAKEFLAGS").unwrap()).output().unwrap();
    // Without its threads it says so, and goes on with one.
    assert!(output.status.success() && !String::from_utf8_lossy(&output.stderr).contains("jobserver"), "{output:?}");
    println!("cargo::rustc-link-lib=static=native");
    println!("cargo::rustc-link-search=native={out}");
}
"#;

/// The same as the crate `cmake` does it.
const WITH_CMAKE: &str = r#"
use std::env::var;
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=native.c");
    let [here, out] = ["CARGO_MANIFEST_DIR", "OUT_DIR"].map(|it| var(it).unwrap());
    let run = |words: &[&str]| {
        let mut cmake = Command::new("cmake");
        let output = cmake.args(words).env("MAKEFLAGS", var("CARGO_MAKEFLAGS").unwrap()).output().unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    run(&["-S", &here, "-B", &out, "-G", "Unix Makefiles"]);
    run(&["--build", &out]);
    println!("cargo::rustc-link-lib=static=native");
    println!("cargo::rustc-link-search=native={out}");
}
"#;

const CMAKE_LISTS: &str = "\
cmake_minimum_required(VERSION 3.10)
project(native C)
add_library(native STATIC native.c 1.c 2.c 3.c 4.c)
";

/// A program that prints three and what `leaf/native.c` answers, which this script compiles with four sources more.
fn desk(script: &str, more: (&str, &str)) -> Desk {
    let others = [1, 2, 3, 4].map(|it| (format!("leaf/{it}.c"), format!("int other_{it}(void) {{ return {it}; }}\n")));
    let others: Vec<_> = others.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    let native = answering(0);
    Desk::with(&[&ABOVE_C[..], &others[..], &[more, ("leaf/native.c", &native), ("leaf/build.rs", script)]].concat())
}

/// Builds in two worktrees that answer other things, one after the other and then the other way round.
fn each_worktree_has_its_own(one: &Worktree, two: &Worktree) {
    for (worktree, answer) in [(one, 0), (two, 1), (one, 1), (two, 0)] {
        worktree.write("leaf/native.c", &answering(answer));
        worktree.build("build -p tool");
        assert_eq!(worktree.output("tool"), format!("{}\n", answer + 3));
    }
}

/// How many sources it compiled at once.
fn at_once(worktree: &Worktree) -> usize {
    let built = files(worktree.path.join("target/debug/build"));
    let log = built.iter().find(|it| it.ends_with("out/jobs")).expect("make ran");
    let (mut now, mut most) = (0, 0);
    for line in fs::read_to_string(log).unwrap().lines() {
        now = if line == "+" { now + 1 } else { now - 1 };
        most = most.max(now);
    }
    most
}

#[test]
fn a_script_that_calls_make_has_the_threads_of_cargo_and_no_more() {
    let desk = desk(WITH_MAKE, ("leaf/Makefile", MAKEFILE));
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    each_worktree_has_its_own(&one, &two);
    // The last time there was nothing else to compile, and Cargo has two threads here.
    assert_eq!(at_once(&one), 2);
}

#[test]
fn a_script_that_calls_cmake_works_in_every_worktree() {
    if Command::new("cmake").arg("--version").output().is_err() {
        return;
    }
    let desk = desk(WITH_CMAKE, ("leaf/CMakeLists.txt", CMAKE_LISTS));
    let [one, two] = ["one", "two"].map(|it| desk.worktree(it));
    each_worktree_has_its_own(&one, &two);
}
