//! Everything that can go from one of the two parts of a program to the other.

use crate::project::{KNOWN, Project};

/// Compiles the C of a crate and leaves the rest to rustc.
pub const BUILD: &str = r#"
use std::process::Command;

fn main() {
    let out = std::env::var("OUT_DIR").unwrap();
    let name = std::env::var("CARGO_PKG_NAME").unwrap();
    let mut cc = Command::new("/usr/bin/cc");
    cc.args(["-c", "-g", "-fPIC", "-fexceptions", "native.c", "-o"]).arg(format!("{out}/native.o"));
    if cfg!(target_os = "macos") {
        cc.arg("-mmacosx-version-min=11.0");
    }
    assert!(cc.status().unwrap().success());
    let archive = format!("{out}/lib{name}_native.a");
    assert!(Command::new("ar").args(["crs", &archive, &format!("{out}/native.o")]).status().unwrap().success());
    println!("cargo::rerun-if-changed=native.c");
    println!("cargo::rustc-link-search=native={out}");
    println!("cargo::rustc-link-lib=static={name}_native");
}
"#;

/// The downloaded crate: it is in the other image than whoever uses it.
const LOW: &str = r#"
use std::any::{Any, TypeId};
use std::backtrace::Backtrace;
use std::cell::{Cell, RefCell};
use std::panic::{self, UnwindSafe};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

pub static CALLS: AtomicUsize = AtomicUsize::new(0);
static GONE: Mutex<Vec<String>> = Mutex::new(Vec::new());

thread_local! {
    pub static PLAIN: Cell<u32> = const { Cell::new(7) };
    pub static NOISY: RefCell<Vec<Noisy>> = RefCell::new(Vec::new());
}

/// Says when it goes away.
pub struct Noisy(pub &'static str);

impl Drop for Noisy {
    fn drop(&mut self) {
        GONE.lock().unwrap().push(self.0.into());
    }
}

/// What has gone away since the last time, in order.
pub fn gone() -> Vec<String> {
    std::mem::take(&mut GONE.lock().unwrap())
}

pub fn count() -> usize {
    CALLS.fetch_add(1, Ordering::SeqCst) + 1
}

#[inline(never)]
pub fn fail(why: &str) -> ! {
    let _noisy = Noisy("low");
    panic!("low fails: {why}")
}

pub fn call(f: &mut dyn FnMut()) {
    let _noisy = Noisy("low");
    f()
}

pub fn catch(f: impl FnOnce() + UnwindSafe) -> Box<dyn Any + Send> {
    panic::catch_unwind(f).unwrap_err()
}

/// The same, but all of it is compiled here.
pub fn catch_plain(f: fn()) -> Box<dyn Any + Send> {
    panic::catch_unwind(f).unwrap_err()
}

pub fn largest<T: PartialOrd + Copy>(items: &[T]) -> Option<T> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    items.iter().copied().reduce(|a, b| if b > a { b } else { a })
}

pub trait Shape {
    fn area(&self) -> f64;

    fn describe(&self) -> String {
        format!("{:.1}", self.area())
    }
}

pub struct Square(pub f64);

impl Shape for Square {
    fn area(&self) -> f64 {
        self.0 * self.0
    }
}

pub fn describe(shapes: &[Box<dyn Shape>]) -> String {
    shapes.iter().map(|it| it.describe()).collect::<Vec<_>>().join(" ")
}

pub fn is_text(it: &dyn Any) -> bool {
    it.type_id() == TypeId::of::<Vec<String>>() && it.is::<Vec<String>>()
}

pub fn trace() -> String {
    Backtrace::force_capture().to_string()
}

unsafe extern "C-unwind" {
    fn low_through(f: extern "C-unwind" fn(i32) -> i32, n: i32) -> i32;
    fn low_calls() -> i32;
    fn low_hidden(n: i32) -> i32;
}

/// Its code is in the program, which has to find what the C of this crate hides.
pub fn next<T: Into<i32>>(it: T) -> i32 {
    unsafe { low_hidden(it.into()) }
}

pub fn through(f: extern "C-unwind" fn(i32) -> i32, n: i32) -> i32 {
    unsafe { low_through(f, n) }
}

pub fn calls_of_c() -> i32 {
    unsafe { low_calls() }
}

#[unsafe(no_mangle)]
pub extern "C" fn low_answer() -> i32 {
    42
}
"#;

const LOW_C: &str = "__attribute__((visibility(\"hidden\"))) int low_hidden(int n) { return n + 1; }\n\
    static int calls;\n\
    int low_calls(void) { return calls; }\n\
    int low_through(int (*f)(int), int n) { calls++; return f(n) + 1; }\n";

/// A crate that people edit, between the program and the downloaded one.
const MIDDLE: &str = r#"
use derived::Name;

#[derive(Name)]
pub struct Middle;

pub fn count() -> usize {
    low::count()
}

pub fn counter() -> *const std::sync::atomic::AtomicUsize {
    &low::CALLS
}

pub fn plain() -> u32 {
    low::PLAIN.replace(9)
}

pub fn noise(text: &'static str) {
    low::NOISY.with_borrow_mut(|it| it.push(low::Noisy(text)));
}

pub fn call(f: &mut dyn FnMut()) {
    let _noisy = low::Noisy("middle");
    low::call(f)
}

pub fn once() -> String {
    format!("{} {}", twice::NAME, twice::count())
}

unsafe extern "C-unwind" {
    fn middle_through(f: extern "C-unwind" fn(i32) -> i32, n: i32) -> i32;
}

/// Through C twice, once in each part.
pub fn through(f: extern "C-unwind" fn(i32) -> i32, n: i32) -> i32 {
    unsafe { middle_through(f, n) + middle_through(f, n) }
}

#[unsafe(no_mangle)]
pub extern "C-unwind" fn middle_back(f: extern "C-unwind" fn(i32) -> i32, n: i32) -> i32 {
    low::through(f, n)
}
"#;

const MIDDLE_C: &str = "extern int low_answer(void);\n\
    extern int middle_back(int (*f)(int), int n);\n\
    int middle_through(int (*f)(int), int n) { return middle_back(f, n) + low_answer(); }\n";

const DERIVED: &str = r#"
use proc_macro::{TokenStream, TokenTree};

#[proc_macro_derive(Name)]
pub fn name(item: TokenStream) -> TokenStream {
    let mut words = item.into_iter().skip_while(|it| !matches!(it, TokenTree::Ident(it) if it.to_string() == "struct"));
    let name = words.nth(1).unwrap().to_string();
    format!("impl {name} {{ pub fn name() -> &'static str {{ {name:?} }} }}").parse().unwrap()
}
"#;

const TWICE: &str = "pub const NAME: &str = env!(\"CARGO_PKG_VERSION\");\n\
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);\n\
    pub fn count() -> usize { CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 }\n";

/// The tests of the program. What they print is compared too.
const TESTS: &str = r#"
use std::cell::RefCell;
use std::panic::{self, AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::thread;

use derived::Name;
use low::{Noisy, Shape, Square};

thread_local! { static MINE: RefCell<Option<Noisy>> = const { RefCell::new(None) }; }

#[derive(Debug, PartialEq)]
struct Payload(u32);

#[test]
fn a_static_is_only_one() {
    low::CALLS.store(10, Ordering::SeqCst);
    assert_eq!((middle::count(), low::count()), (11, 12));
    assert_eq!(middle::counter(), &raw const low::CALLS);
    low::largest(&[1, 2]);
    low::largest(&["a", "b"]);
    assert_eq!(low::CALLS.load(Ordering::SeqCst), 14);
}

#[test]
fn a_thread_local_is_only_one() {
    assert_eq!((low::PLAIN.get(), middle::plain(), low::PLAIN.get()), (7, 7, 9));
    let other = thread::spawn(|| (low::PLAIN.replace(1), middle::plain(), low::PLAIN.get()));
    assert_eq!(other.join().unwrap(), (7, 1, 9));
}

#[test]
fn what_a_thread_leaves_goes_away_with_it() {
    low::gone();
    let work = || {
        middle::noise("of middle");
        MINE.set(Some(Noisy("mine")));
        low::NOISY.with_borrow_mut(|it| it.push(Noisy("of low")));
    };
    thread::spawn(work).join().unwrap();
    println!("{:?}", low::gone());
}

#[test]
fn a_panic_goes_from_one_to_the_other() {
    low::gone();
    let payload = catch_unwind(|| low::fail("one")).unwrap_err();
    println!("{:?} {:?}", payload.downcast_ref::<String>(), low::gone());
    let payload = low::catch(|| panic!("two {}", 2));
    println!("{:?} {:?}", payload.downcast_ref::<String>(), low::gone());
    let payload = low::catch_plain(|| panic!("three"));
    println!("{:?} {:?}", payload.downcast_ref::<&str>(), low::gone());
    let payload = catch_unwind(|| middle::call(&mut || low::call(&mut || panic!("four")))).unwrap_err();
    println!("{:?} {:?}", payload.downcast_ref::<&str>(), low::gone());
}

#[test]
fn the_program_can_be_run_from_anywhere() {
    let mut program = std::process::Command::new(env!("CARGO_BIN_EXE_app"));
    let output = program.current_dir("/").env_clear().output().unwrap();
    println!("{output:?}");
}

#[test]
fn a_payload_keeps_its_type() {
    let payload = low::catch(|| panic::panic_any(Payload(5)));
    assert_eq!(payload.downcast_ref::<Payload>(), Some(&Payload(5)));
    let payload = low::catch(AssertUnwindSafe(move || panic::resume_unwind(payload)));
    assert_eq!(*payload.downcast::<Payload>().unwrap(), Payload(5));
    assert!(low::is_text(&vec![String::new()]) && !low::is_text(&vec![1]));
}

#[test]
fn a_panic_goes_through_c() {
    extern "C-unwind" fn twice(n: i32) -> i32 {
        if n > 5 { panic!("{n} is a lot") } else { 2 * n }
    }
    assert_eq!(middle::through(twice, 2), 2 * (2 * 2 + 1 + 42));
    let payload = catch_unwind(|| middle::through(twice, 6)).unwrap_err();
    println!("{:?} {} {}", payload.downcast_ref::<String>(), low::calls_of_c(), low::next(1i16));
}

#[test]
fn the_hook_is_of_all() {
    let before = panic::take_hook();
    panic::set_hook(Box::new(|info| println!("{:?} {}", info.payload_as_str(), info.location().unwrap())));
    let results = [catch_unwind(|| low::fail("hook")).is_err(), catch_unwind(|| panic!("mine")).is_err()];
    panic::set_hook(before);
    assert_eq!(results, [true, true]);
}

#[test]
#[should_panic(expected = "low fails: on purpose")]
fn a_panic_of_the_other_can_be_what_we_want() {
    low::fail("on purpose")
}

#[test]
fn threads_and_their_panics() {
    let result = thread::Builder::new().name("worker".into()).spawn(|| low::fail("far away")).unwrap().join();
    println!("{:?}", result.unwrap_err().downcast_ref::<String>());
    let mut total = 0;
    let scoped = catch_unwind(AssertUnwindSafe(|| {
        thread::scope(|scope| {
            scope.spawn(|| total += low::largest(&[1, 3, 2]).unwrap());
        })
    }));
    assert!(scoped.is_ok() && total == 3);
}

struct Circle;

impl Shape for Circle {
    fn area(&self) -> f64 {
        3.14159
    }
}

#[test]
fn traits_go_both_ways() {
    assert_eq!(low::describe(&[Box::new(Circle), Box::new(Square(2.0))]), "3.1 4.0");
    assert_eq!(low::largest(&['a', 'c', 'b']), Some('c'));
}

#[derive(Name)]
struct Here;

#[test]
fn macros_and_two_versions_of_a_crate() {
    assert_eq!((Here::name(), middle::Middle::name()), ("Here", "Middle"));
    println!("{} {} {}", middle::once(), middle::once(), twice::count());
    assert_eq!(twice::NAME, "2.0.0");
}
"#;

const MAIN: &str = r#"
#[derive(derived::Name)]
struct Bomb;

impl Drop for Bomb {
    fn drop(&mut self) {
        panic!("another one")
    }
}

#[inline(never)]
fn deep(n: u64) -> u64 {
    if std::hint::black_box(n) == 0 { 0 } else { deep(n + 1) + n }
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("trace") => middle::call(&mut || println!("{}", low::trace())),
        Some("panic") => middle::call(&mut || low::fail("in the program")),
        Some("abort") => {
            let _bomb = Bomb;
            low::fail("first")
        }
        Some("overflow") => println!("{}", deep(1)),
        Some("exit") => {
            println!("{}", low::count());
            std::process::exit(7)
        }
        _ => println!("{} {} {} {}", low::count(), middle::count(), twice::NAME, Bomb::name()),
    }
}
"#;

fn project() -> Project {
    let versions = "[package]\nname = 'twice'\nedition = '2024'\nversion = ";
    let both = "[dependencies]\nlow.path = '../low'\nderived.path = '../derived'\n";
    Project::new(
        "app,middle",
        &[
            ("app/Cargo.toml", &format!("{both}middle.path = '../middle'\ntwice.path = '../twice-2'\n")),
            ("app/src/main.rs", MAIN),
            ("app/tests/all.rs", TESTS),
            ("app/examples/shown.rs", "fn main() { println!(\"{} {}\", low::count(), middle::count()); }\n"),
            ("middle/Cargo.toml", &format!("{both}twice.path = '../twice-1'\n")),
            ("middle/build.rs", BUILD),
            ("middle/native.c", MIDDLE_C),
            ("middle/src/lib.rs", MIDDLE),
            ("low/Cargo.toml", ""),
            ("low/build.rs", BUILD),
            ("low/native.c", LOW_C),
            ("low/src/lib.rs", LOW),
            ("derived/Cargo.toml", "[lib]\nproc-macro = true\n"),
            ("derived/src/lib.rs", DERIVED),
            ("twice-1/Cargo.toml", &format!("{versions}'1.0.0'\n")),
            ("twice-1/src/lib.rs", TWICE),
            ("twice-2/Cargo.toml", &format!("{versions}'2.0.0'\n")),
            ("twice-2/src/lib.rs", TWICE),
        ],
    )
}

#[test]
fn the_tests_of_a_program_say_the_same() {
    let project = project();
    let linked = project.build("test --quiet -p app -- --test-threads=1 --show-output");
    linked.assert_shared(&["all", "app", "shown"]);
}

#[test]
fn an_example_is_one_more_program() {
    let project = project();
    project.build("run --quiet -p app --example shown").assert_shared(&["shown"]);
}

/// The first library of the command line that has a function is the one that all of a program uses.
#[test]
fn a_function_that_the_system_has_too_is_the_same_one() {
    let function = "unsafe extern \"C\" { fn j0(x: f64) -> f64; }\n\n";
    let main = "fn main() { println!(\"{} {}\", unsafe { j0(0.0) }, low::bessel(0.0)); }\n";
    let low = "pub fn bessel(x: f64) -> f64 { unsafe { j0(x) } }\n";
    for (asks, says) in [("", "1000 1000\n"), ("println!(\"cargo::rustc-link-lib=m\");", "1 1\n")] {
        let project = Project::new(
            "app",
            &[
                ("app/Cargo.toml", "[dependencies]\nlow.path = '../low'\n"),
                ("app/build.rs", &format!("fn main() {{ {asks} }}\n")),
                ("app/src/main.rs", &format!("{function}{main}")),
                ("low/Cargo.toml", ""),
                ("low/build.rs", BUILD),
                ("low/native.c", "double j0(double x) { return x + 1000; }\n"),
                ("low/src/lib.rs", &format!("{function}{low}")),
            ],
        );
        let linked = project.build("build --quiet");
        let said = project.compare(|linker| project.program(linker, "app"));
        if KNOWN {
            assert_eq!(said.output, says);
            assert_eq!(
                linked.reason("app").map(|it| it.contains("_j0 comes from")),
                (!asks.is_empty()).then_some(true)
            );
        }
    }
}

#[test]
fn a_program_does_and_says_the_same_even_when_it_goes_wrong() {
    let project = project();
    project.build("build --quiet -p app").assert_shared(&["app"]);
    for what in ["", "exit", "trace", "panic", "abort", "overflow"] {
        let said = project.compare(|linker| {
            let mut program = project.program(linker, "app");
            program.arg(what).env("RUST_BACKTRACE", if what == "trace" { "full" } else { "1" });
            program
        });
        let expected = match what {
            "trace" => "low::trace\n             at ",
            "panic" => "low fails: in the program",
            "abort" => "panic in a destructor during cleanup",
            "overflow" => "has overflowed its stack",
            "exit" => "1\n",
            _ => "1 2 2.0.0 Bomb\n",
        };
        assert!(format!("{}{}", said.output, said.errors).contains(expected), "{what}: {said:?}");
    }
}
