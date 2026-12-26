//! Which tests can leave something for each other, so that they run together or not at all.

use crate::kit::{Desk, is_for_mac};

/// The groups of a program with more than one test, one in each line.
fn together(source: &str) -> String {
    let groups = Desk::new(&[]).groups(source).unwrap();
    let mut lines: Vec<_> =
        groups.into_iter().map(|it| it.tests).filter(|it| it.len() > 1).map(|it| it.join(" ")).collect();
    lines.sort();
    lines.join("\n")
}

#[test]
fn whoever_shares_data_that_can_change_goes_together() {
    let source = r#"
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
static COUNT: AtomicU32 = AtomicU32::new(0);
static WORDS: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static NUMBER: u32 = 7;
fn add() { COUNT.fetch_add(1, Relaxed); }
#[test] fn a() { add(); }
#[test] fn b() { assert!(COUNT.load(Relaxed) < 9); }
#[test] fn c() { WORDS.lock().unwrap().push(1); }
#[test] fn d() { assert!(WORDS.lock().unwrap().len() < 9); }
#[test] fn e() { assert_eq!(NUMBER, 7); }
#[test] fn f() { assert_eq!(NUMBER, 7); }
"#;
    assert_eq!(together(source), "a b\nc d");
}

#[test]
fn one_that_shares_with_two_brings_them_together() {
    let source = r#"
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
static ONE: AtomicU32 = AtomicU32::new(0);
static TWO: AtomicU32 = AtomicU32::new(0);
#[test] fn a() { ONE.store(1, Relaxed); }
#[test] fn b() { ONE.store(1, Relaxed); TWO.store(1, Relaxed); }
#[test] fn c() { TWO.store(1, Relaxed); }
#[test] fn d() {}
"#;
    assert_eq!(together(source), "a b c");
}

#[test]
fn what_each_thread_has_for_itself_is_not_shared() {
    let source = r#"
use std::cell::Cell;
thread_local!(static DEPTH: Cell<u32> = const { Cell::new(7) });
#[test] fn a() { DEPTH.set(8); }
#[test] fn b() { assert_eq!(DEPTH.get(), 7); }
"#;
    assert_eq!(together(source), "");
}

/// Some crates gather what others put in a section, and the linker says where that starts.
#[test]
fn whoever_looks_through_a_section_goes_with_all_that_change_something_in_it() {
    let source = r#"
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
#[used]
#[cfg_attr(target_os = "macos", link_section = "__DATA,counters")]
#[cfg_attr(not(target_os = "macos"), link_section = "counters")]
static COUNT: AtomicU32 = AtomicU32::new(0);
extern "C" {
    #[cfg_attr(target_os = "macos", link_name = "\u{1}section$start$__DATA$counters")]
    #[cfg_attr(not(target_os = "macos"), link_name = "__start_counters")]
    static START: AtomicU32;
}
#[test] fn a() { COUNT.fetch_add(1, Relaxed); }
#[test] fn b() { assert!(unsafe { START.load(Relaxed) } < 9); }
#[test] fn c() {}
"#;
    assert_eq!(together(source), "a b");
}

#[test]
fn what_a_thread_does_counts_for_the_test_that_starts_it() {
    let source = r#"
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
static COUNT: AtomicU32 = AtomicU32::new(0);
#[test] fn a() { std::thread::spawn(|| COUNT.fetch_add(1, Relaxed)).join().unwrap(); }
#[test] fn b() { assert!(COUNT.load(Relaxed) < 9); }
#[test] fn c() { std::thread::scope(|it| _ = it.spawn(|| std::fs::read("c"))); }
#[test] fn d() { assert!(std::fs::read("d").is_err()); }
#[test] fn e() { std::thread::spawn(|| ()).join().unwrap(); }
#[test] fn f() { std::thread::scope(|it| _ = it.spawn(|| std::thread::current().id())); }
"#;
    assert_eq!(together(source), "a b\nc d");
}

#[test]
fn what_everybody_does_is_not_shared() {
    let source = r#"
#[test] fn a() { println!("a"); assert_eq!(vec![1, 2].len(), 2, "with {}", 1); }
#[test] fn b() { println!("b"); assert_eq!(String::from("b"), "b"); }
#[test] #[should_panic] fn c() { panic!("c"); }
#[test] fn d() { assert!(std::panic::catch_unwind(|| panic!("d")).is_err()); }
#[test] fn e() -> Result<(), String> { "1".parse::<u8>().map(|_| ()).map_err(|it| it.to_string()) }
#[test] fn f() { assert!(std::thread::available_parallelism().unwrap().get() > 0); }
#[test] fn g() { println!("{:?} {}", std::time::Instant::now(), std::backtrace::Backtrace::capture()); }
"#;
    assert_eq!(together(source), "");
}

#[test]
fn whoever_can_change_something_of_the_process_goes_with_all_that_look_at_it() {
    let source = r#"
#[test] fn a() { unsafe { std::env::set_var("A", "1") }; }
#[test] fn b() { assert!(std::env::var("A").is_err()); }
#[test] fn c() { std::fs::write("c", "c").unwrap(); }
#[test] fn d() { assert!(std::fs::read("c").is_err()); }
#[test] fn e() { assert_eq!(1 + 1, 2); }
"#;
    assert_eq!(together(source), "a b c d");
}

#[test]
fn whoever_only_reads_something_of_the_process_is_noticed_once_somebody_changes_it() {
    let source = r#"
use std::ffi::{c_char, c_int};
extern "C" {
    fn setlocale(what: c_int, which: *const c_char) -> *mut c_char;
    fn getcwd(place: *mut c_char, size: usize) -> *mut c_char;
    fn pthread_self() -> usize;
    fn pthread_kill(thread: usize, signal: c_int) -> c_int;
    fn pthread_atfork(before: Option<extern "C" fn()>, one: Option<extern "C" fn()>, other: Option<extern "C" fn()>);
}
#[test] fn a() { CHANGES }
#[test] fn b() { assert!(std::env::var("A").is_err()); }
#[test] fn c() { assert!(std::env::var("A").is_err()); }
#[test] fn d() { println!("{}", std::io::Error::from_raw_os_error(2)); }
#[test] fn e() { assert!(std::fs::read("e").is_err()); }
#[test] fn f() { assert!(!unsafe { getcwd([0; 999].as_mut_ptr(), 999) }.is_null()); }
#[test] fn g() { assert!(!unsafe { getcwd([0; 999].as_mut_ptr(), 999) }.is_null()); }
"#;
    // On a Mac a lock can say in words of the system what went wrong, and there is one around the variables.
    let with_words_of_the_system = if is_for_mac() { "a b c d e" } else { "a d e" };
    for (changes, expected) in [
        ("", ""),
        ("unsafe { std::env::set_var(\"A\", \"1\") }", "a b c e"),
        ("unsafe { std::env::remove_var(\"A\") }", "a b c e"),
        ("unsafe { setlocale(6, c\"\".as_ptr()) };", with_words_of_the_system),
        ("unsafe { pthread_atfork(None, None, None) }", "a e"),
        ("unsafe { pthread_kill(pthread_self(), 0) };", "a e"),
        ("_ = std::env::set_current_dir(\"/\");", "a e f g"),
        // The other program starts somewhere else, and this one stays where it is.
        ("_ = std::process::Command::new(\"a\").current_dir(\"/\").spawn();", "a e"),
    ] {
        assert_eq!(together(&source.replace("CHANGES", changes)), expected, "{changes}");
    }
}

/// Code that it puts there while it runs could call the system, and nobody would see it.
#[test]
fn whoever_asks_the_system_for_memory_goes_with_those_that_call_it() {
    let source = r#"
use std::ffi::{c_int, c_void};
extern "C" { fn mprotect(place: *mut c_void, size: usize, how: c_int) -> c_int; }
#[test] fn a() { unsafe { mprotect(std::ptr::null_mut(), 0, 0) }; }
#[test] fn b() { assert!(std::fs::read("b").is_err()); }
#[test] fn c() { std::thread::spawn(|| vec![1]).join().unwrap(); }
"#;
    assert_eq!(together(source), "a b");
}

#[test]
fn if_one_changes_how_much_memory_there_is_all_go_together() {
    let source = r#"
use std::ffi::{c_int, c_void};
extern "C" { fn setrlimit(what: c_int, how: *const c_void) -> c_int; }
#[test] fn a() { unsafe { setrlimit(-1, std::ptr::null()) }; }
#[test] fn b() {}
#[test] fn c() {}
"#;
    assert_eq!(together(source), "a b c");
}

#[test]
fn if_one_says_what_a_panic_does_all_go_together() {
    let source = r#"
#[test] fn a() { std::panic::set_hook(Box::new(|_| ())); }
#[test] fn b() {}
#[test] fn c() {}
"#;
    assert_eq!(together(source), "a b c");
}

/// They run together or not at all, so what is behind any of them counts for all.
#[test]
fn an_edit_behind_any_test_of_a_group_changes_the_group() {
    let source = r#"
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
static COUNT: AtomicU32 = AtomicU32::new(0);
#[test] fn a() { COUNT.fetch_add(11, Relaxed); }
#[test] fn b() { COUNT.fetch_add(21, Relaxed); }
#[test] fn c() {}
"#;
    let desk = Desk::new(&[]);
    let passed = desk.groups(source).unwrap();
    for (before, after) in [("(11,", "(12,"), ("(21,", "(22,")] {
        assert_eq!(desk.changed(&passed, &source.replace(before, after)), "a b", "{before}");
    }
}

#[test]
fn functions_that_call_each_other_share_what_one_of_them_changes() {
    let source = r#"
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
static COUNT: AtomicU32 = AtomicU32::new(0);
fn ping(left: u32) { if left > 0 { pong(left - 1) } }
fn pong(left: u32) { COUNT.fetch_add(1, Relaxed); if left > 0 { ping(left - 1) } }
#[test] fn a() { ping(3); }
#[test] fn b() { pong(3); }
#[test] fn c() {}
"#;
    assert_eq!(together(source), "a b");
}

#[test]
fn whatever_runs_before_main_can_change_how_much_memory_there_is_for_all() {
    let source = r#"
use std::ffi::{c_int, c_void};
extern "C" { fn setrlimit(what: c_int, how: *const c_void) -> c_int; }
extern "C" fn one() { ONE_DOES }
extern "C" fn two() { TWO_DOES }
#[used]
#[cfg_attr(target_os = "macos", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(not(target_os = "macos"), link_section = ".init_array")]
static FIRST: extern "C" fn() = one;
#[used]
#[cfg_attr(target_os = "macos", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(not(target_os = "macos"), link_section = ".init_array")]
static SECOND: extern "C" fn() = two;
#[test] fn a() {}
#[test] fn b() {}
"#;
    let limits = "unsafe { setrlimit(-1, std::ptr::null()) };";
    for (one, two, expected) in [("", "", ""), (limits, "", "a b"), ("", limits, "a b")] {
        assert_eq!(together(&source.replace("ONE_DOES", one).replace("TWO_DOES", two)), expected, "{one} {two}");
    }
}
