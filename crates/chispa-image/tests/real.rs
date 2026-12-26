//! What the compilers and linkers of this Mac make now, whatever their versions. The checker has to accept all of it,
//! and two links of the same objects have to do the same.
//!
//! Only a Mac with an Apple processor makes these programs. Anywhere else the tests are ignored, and say so.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_image::{Comparison, Conclusion, ObjectFiles, Report, check, compare};
use tempfile::TempDir;

/// Has panics that go through functions with something to clean up, a variable for each thread, a table of
/// functions, and data that changes.
const RUST: &str = r#"
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};

thread_local!(static DEPTH: Cell<u32> = const { Cell::new(7) });
static CALLS: AtomicU32 = AtomicU32::new(3);

pub trait Shape { fn area(&self) -> f64; }
struct Square(f64);
struct Circle(f64);
impl Shape for Square { #[inline(never)] fn area(&self) -> f64 { self.0 * self.0 } }
impl Shape for Circle { #[inline(never)] fn area(&self) -> f64 { self.0 * self.0 * 3.25 } }

struct Bye(&'static str);
impl Drop for Bye { fn drop(&mut self) { println!("bye {}", self.0); } }

#[unsafe(no_mangle)]
pub extern "C" fn total(count: u32) -> u32 {
    let _bye = Bye("total");
    let shapes: Vec<Box<dyn Shape>> = (0..count)
        .map(|it| if it % 2 == 0 { Box::new(Square(it.into())) as Box<dyn Shape> } else { Box::new(Circle(it.into())) })
        .collect();
    CALLS.fetch_add(1, Ordering::Relaxed);
    DEPTH.with(|it| it.set(it.get() + count));
    shapes.iter().map(|it| it.area() as u32).sum::<u32>() + DEPTH.with(Cell::get)
}
"#;

const RUST_MAIN: &str = r#"
fn main() {
    let caught = std::panic::catch_unwind(|| if total(5) > 1_000 { panic!("too much: {}", total(6)) });
    println!("{} {:?}", total(4), caught.is_ok());
}
"#;

const RUST_MACRO: &str = r#"
extern crate proc_macro;
#[proc_macro]
pub fn twice(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let mut both = input.clone();
    both.extend(input);
    both
}
"#;

/// Catches two kinds of exceptions, and has something that runs before it starts.
const CPLUSPLUS: &str = r#"
#include <cstdio>
#include <stdexcept>
#include <string>
struct Base { virtual ~Base() {} virtual int value() const = 0; };
struct One : Base { std::string name = "one"; int value() const override { return (int)name.size(); } };
static One first;
thread_local int depth = 5;
__attribute__((noinline)) int risky(const Base &it) {
    if (it.value() > depth) throw std::runtime_error("too much");
    if (it.value() == depth) throw 7;
    return it.value();
}
__attribute__((noinline)) int careful(const Base &it) {
    std::string kept = "kept";
    try { return risky(it) + (int)kept.size(); }
    catch (const std::runtime_error &error) { puts(error.what()); return 1; }
    catch (CAUGHT number) { return (int)number; }
}
int main() { return careful(first); }
"#;

const OBJECTIVE_C: &str = r#"
#import <Foundation/Foundation.h>
@interface Greeter : NSObject
@property(nonatomic, copy) NSString *name;
- (NSString *)greeting;
@end
@implementation Greeter
- (NSString *)greeting { return [NSString stringWithFormat:@"hello %@", self.name]; }
@end
__attribute__((constructor)) static void early(void) { setenv("EARLY", "1", 1); }
int main(void) {
    @autoreleasepool {
        Greeter *greeter = [Greeter new];
        greeter.name = @"you";
        NSLog(@"%@", greeter.greeting);
    }
    return 0;
}
"#;

const ENTITLEMENTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>com.apple.security.get-task-allow</key><true/></dict></plist>
"#;

/// The oldest systems for each way to say which pointers to adjust.
const VERSIONS: [&str; 2] = ["11.0", "12.0"];

/// To make a program smaller, the compiler shares pieces of code between functions that have nothing to do.
const SMALL: &str = "-C opt-level=z";

/// A directory to build things in.
struct Workshop(TempDir);

impl Workshop {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    /// Writes a source file.
    fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        fs::write(self.0.path().join(name), content).unwrap();
    }

    /// Runs a command there, for a version of the system.
    #[track_caller]
    fn run(&self, version: &str, command: &str) {
        let mut words = command.split_whitespace();
        let mut command = Command::new(words.next().unwrap());
        let output =
            command.args(words).current_dir(&self.0).env("MACOSX_DEPLOYMENT_TARGET", version).output().unwrap();
        assert!(output.status.success(), "{command:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.path().join(name)).unwrap()
    }

    /// What there is to say of a file, with its objects at hand.
    fn check(&self, name: &str) -> Report {
        check(&self.read(name), &mut ObjectFiles::default())
    }

    fn compare(&self, first: &str, second: &str) -> Comparison {
        compare(&self.read(first), &self.read(second))
    }

    /// Expects nothing wrong. What could not be checked can only be the objects that others built, which are not here.
    #[track_caller]
    fn accepts(&self, name: &str) {
        let report = self.check(name);
        assert_eq!(report.broken, [], "{name}");
        assert!(report.not_checked.iter().all(|it| it.rule == "debug-map/objects"), "{name}: {report:?}");
    }

    /// Expects two files to do the same.
    #[track_caller]
    fn are_equivalent(&self, first: &str, second: &str) {
        let comparison = self.compare(first, second);
        assert_eq!(comparison.conclusion(), Conclusion::Equivalent, "{comparison:?}");
    }
}

/// LLVM's linker, which comes with Rust.
fn lld() -> PathBuf {
    let output = Command::new("rustc").args(["--print", "sysroot"]).output().unwrap();
    let sysroot = String::from_utf8(output.stdout).unwrap();
    let linker = Path::new(sysroot.trim()).join("lib/rustlib/aarch64-apple-darwin/bin/gcc-ld/ld64.lld");
    assert!(linker.exists(), "there is no {}", linker.display());
    linker
}

#[test]
#[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), ignore = "needs a Mac with an Apple processor")]
fn what_rustc_builds_is_valid() {
    let shop = Workshop::new();
    shop.write("program.rs", RUST.to_owned() + RUST_MAIN);
    shop.write("library.rs", RUST);
    shop.write("macro.rs", RUST_MACRO);
    for version in VERSIONS {
        for options in ["-C debuginfo=0", "-C debuginfo=2", SMALL] {
            for (source, kind) in
                [("program", "bin"), ("library", "dylib"), ("library", "cdylib"), ("macro", "proc-macro")]
            {
                shop.run(version, &format!("rustc {source}.rs --crate-type {kind} {options} -o {kind}"));
                shop.accepts(kind);
            }
        }
    }
}

#[test]
#[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), ignore = "needs a Mac with an Apple processor")]
fn what_clang_builds_is_valid() {
    let shop = Workshop::new();
    shop.write("program.cc", CPLUSPLUS.replace("CAUGHT", "int"));
    shop.write("program.m", OBJECTIVE_C);
    shop.write("rights.plist", ENTITLEMENTS);
    for version in VERSIONS {
        for options in ["-O0 -g", "-O2", "-Oz"] {
            shop.run(version, &format!("c++ -std=c++17 {options} program.cc -o plus"));
            shop.accepts("plus");
            shop.run(version, &format!("c++ -std=c++17 {options} -dynamiclib program.cc -o plus.dylib"));
            shop.accepts("plus.dylib");
            shop.run(version, &format!("cc -fobjc-arc {options} program.m -framework Foundation -o objects"));
            shop.accepts("objects");
            // A signature with more parts, instead of the one of the linker.
            shop.run(version, "codesign --force --sign - --options runtime --entitlements rights.plist objects");
            shop.accepts("objects");
        }
    }
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "needs a Mac")]
fn what_comes_with_the_system_is_read() {
    for path in ["/bin/ls", "/usr/bin/true", "/usr/bin/ssh"] {
        let report = check(&fs::read(path).unwrap(), &mut ObjectFiles::default());
        assert_eq!(report.broken, [], "{path}");
    }
}

#[test]
#[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), ignore = "needs a Mac with an Apple processor")]
fn two_linkers_make_the_same_program() {
    let (shop, lld) = (Workshop::new(), lld().display().to_string());
    shop.write("program.rs", RUST.to_owned() + RUST_MAIN);
    shop.write("library.rs", RUST);
    shop.write("program.cc", CPLUSPLUS.replace("CAUGHT", "int"));
    for version in VERSIONS {
        for options in ["-C debuginfo=2", "-C opt-level=3 -C strip=symbols", SMALL] {
            for (source, kind) in [("program", "bin"), ("library", "cdylib")] {
                let build =
                    format!("rustc {source}.rs --crate-type {kind} {options} -C link-arg=-Wl,-install_name,library");
                let build =
                    if kind == "bin" { build.replace(" -C link-arg=-Wl,-install_name,library", "") } else { build };
                shop.run(version, &format!("{build} -o one"));
                shop.run(version, &format!("{build} -C link-arg=-fuse-ld={lld} -o other"));
                shop.accepts("other");
                shop.are_equivalent("one", "other");
                shop.are_equivalent("other", "one");
            }
        }
        for options in ["-O0", "-O2", "-Oz"] {
            shop.run(version, &format!("c++ -std=c++17 {options} -c program.cc -o program.o"));
            shop.run(version, "c++ program.o -o one");
            shop.run(version, &format!("c++ program.o -fuse-ld={lld} -o other"));
            shop.accepts("other");
            shop.are_equivalent("one", "other");
        }
    }
}

#[test]
#[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), ignore = "needs a Mac with an Apple processor")]
fn a_change_in_the_source_is_a_difference() {
    let shop = Workshop::new();
    let source = RUST.to_owned() + RUST_MAIN;
    // What it changes, for what, and where it has to be noticed.
    let changes = [
        ("self.0 * self.0 }", "self.0 + self.0 }", "Square"),
        ("3.25", "3.5", "Circle"),
        ("\"total\"", "\"tutal\"", "total"),
        ("Cell::new(7)", "Cell::new(8)", "DEPTH"),
        ("AtomicU32::new(3)", "AtomicU32::new(4)", "CALLS"),
        ("Box::new(Square(it.into()))", "Box::new(Circle(it.into()))", "total"),
        ("too much", "too many", "main"),
    ];
    shop.write("program.rs", &source);
    shop.run("12.0", "rustc program.rs -C opt-level=1 -C codegen-units=1 -o one");
    for (old, new, place) in changes {
        assert_eq!(source.matches(old).count(), 1, "{old}");
        shop.write("program.rs", source.replace(old, new));
        shop.run("12.0", "rustc program.rs -C opt-level=1 -C codegen-units=1 -o other");
        let comparison = shop.compare("one", "other");
        assert!(comparison.different.iter().any(|it| it.message.contains(place)), "{old}: {comparison:?}");
    }
    // The type that a function catches is only in its list of what to clean up.
    for (name, caught) in [("one", "int"), ("other", "long")] {
        shop.write("program.cc", CPLUSPLUS.replace("CAUGHT", caught));
        shop.run("12.0", &format!("c++ -std=c++17 -O1 program.cc -o {name}"));
    }
    let comparison = shop.compare("one", "other");
    assert!(comparison.different.iter().any(|it| it.message.contains("a panic in __Z7careful")), "{comparison:?}");
}

#[test]
#[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), ignore = "needs a Mac with an Apple processor")]
fn what_is_private_in_two_files_is_told_apart_or_not_compared() {
    let shop = Workshop::new();
    // Links the same two files in both orders. What is private to each one has the same names in the other.
    let both_orders = |more: &str| {
        for (name, value, work) in [("a", 1, "return ++state;"), ("b", 2, "state *= 5; return state - 1;")] {
            let main = if name == "a" { "int main(void) { return 0; }" } else { "" };
            let work = format!("__attribute__((used)) static int work(void) {{ {work} }}");
            shop.write(&format!("{name}.c"), format!("static int state = {value};\n{work}\n{more}\n{main}\n"));
        }
        shop.run("12.0", "cc -O1 a.c b.c -o one");
        shop.run("12.0", "cc -O1 b.c a.c -o other");
        shop.compare("one", "other")
    };
    // Each function has its own instructions, and says which variable is which.
    let comparison = both_orders("");
    assert_eq!(comparison.conclusion(), Conclusion::Equivalent, "{comparison:?}");
    // Nothing tells these pointers apart but what they are for. To take one for the other proves nothing.
    let comparison = both_orders("__attribute__((used)) static int *holder = &state;");
    assert_eq!(comparison.different, []);
    assert_eq!(comparison.conclusion(), Conclusion::NotCompared, "{comparison:?}");
}
