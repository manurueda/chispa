//! One edit of each kind that changes what a test does without a word in the test: rustc takes what it needs from
//! somewhere else, and it is up to us to find where that has gone.

use crate::kit::{Desk, is_for_mac};

/// Each test needs one thing of its own, and the numbers from 100 on say which.
const PROGRAM: &str = r##"
use std::any::{type_name, TypeId};
use std::arch::{asm, global_asm};
use std::cell::Cell;
use std::fmt::{Debug, Display, Formatter};
use std::future::Future;
use std::hint::black_box;
use std::ops::Deref;
use std::panic::Location;
use std::pin::pin;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::LazyLock;
use std::task::{Context, Waker};

#[inline(always)]
fn always() -> u32 { black_box(100) }
const NUMBER: u32 = 101;
const fn made(it: u32) -> usize { it as usize + 102 }
fn half() -> f64 { black_box(103.12345) }
fn wide() -> u128 { black_box(0x1040_1234_5678_9abc_def0_1234_5678_9abc) }
fn text() -> &'static str { "it is 105" }
macro_rules! written { () => { black_box(106) } }
macro_rules! spelled { ($it:ident) => { stringify!($it) } }
fn spells() -> &'static str { spelled!(a_107) }
fn times<const N: usize>() -> usize { black_box(N) }
fn many() -> usize { times::<108>() }
fn chooses(it: u32) -> u32 {
    match it { 0 => 7, 1 => 91, 2 => 44, 3 => 13, 4 => 109, 5 => 60, 6 => 2, 7 => 39, _ => 1 }
}

struct Deep { next: Option<&'static Deep>, value: u32 }
static DEEP: Deep = Deep { next: Some(&Deep { next: Some(&Deep { next: None, value: 110 }), value: 0 }), value: 0 };
static BYTES: [u8; 16] = *b"\0\0ab\0\0\0\0o\0\0\0\0\0\0\0";
static COUNT: AtomicU32 = AtomicU32::new(112);
static LAZY: LazyLock<u32> = LazyLock::new(|| black_box(113));
fn one() -> u32 { black_box(1) }
fn two() -> u32 { black_box(2) }
static TABLE: [fn() -> u32; 2] = [one, two];
#[repr(C, align(64))]
struct Room([u8; 64]);
static ROOM: Room = Room([115; 64]);
thread_local!(static OWN: Cell<u32> = const { Cell::new(116) });
thread_local!(static LATER: Cell<u32> = Cell::new(black_box(117)));

struct Dog;
trait Speaks { fn says(&self) -> u32 { black_box(118) } }
impl Speaks for Dog {}
trait Named { fn named(&self) -> u32; }
impl<T: Debug> Named for T { fn named(&self) -> u32 { black_box(119) } }
struct Meter;
trait Reads { fn read(&self) -> u32; }
impl Reads for Meter { fn read(&self) -> u32 { black_box(120) } }
struct First;
impl First { fn size(&self) -> u32 { black_box(1) } }
struct Second;
impl Second { fn size(&self) -> u32 { black_box(2) } }
use First as Inside;
struct Outside;
impl Deref for Outside { type Target = Inside; fn deref(&self) -> &Inside { &Inside } }
trait Walks { fn legs(&self) -> u32; fn arms(&self) -> u32 { 3 } }
impl Walks for Dog { fn legs(&self) -> u32 { 4 } }
fn legs(it: &dyn Walks) -> u32 { it.legs() }

struct Holder { _held: Held }
struct Held(u32);
impl Drop for Held { fn drop(&mut self) { black_box(123); } }
struct Quiet(u32);
struct Shown;
impl Display for Shown { fn fmt(&self, f: &mut Formatter) -> std::fmt::Result { f.write_str("a 125") } }
#[derive(PartialEq)]
struct Pair { a: u32, b: u32 }
struct Rank(u32);
fn ranks() -> Vec<Rank> { let mut all = vec![Rank(1), Rank(3), Rank(2)]; all.sort_by_key(|it| it.0); all }
fn hidden() -> impl Debug { 7_u8 }
struct Small { _a: u8 }
mod types { pub struct Old; pub struct New; }
use types::Old as Called;
use types::Old as Known;
async fn later() -> u32 { black_box(132) }

#[no_mangle]
extern "C" fn exported() -> u32 { black_box(133) }
#[no_mangle]
static SHARED: u32 = 134;
mod others { extern "C" { pub fn exported() -> u32; pub static SHARED: u32; pub fn assembled() -> u32; } }
const ANSWER: u32 = 135;
#[cfg(target_os = "macos")]
global_asm!(".globl _assembled", "_assembled:", "mov w0, {}", "ret", const ANSWER);
#[cfg(all(not(target_os = "macos"), target_arch = "aarch64"))]
global_asm!(".globl assembled", "assembled:", "mov w0, {}", "ret", const ANSWER);
#[cfg(target_arch = "x86_64")]
global_asm!(".globl assembled", "assembled:", "mov eax, {}", "ret", const ANSWER);
fn inline() { unsafe { asm!("nop") } }

struct Bye;
impl Drop for Bye { fn drop(&mut self) { black_box(3); } }
fn fails() { let _bye = (); if black_box(true) { panic!("no"); } }

#[cfg(test)]
mod tests {
    use super::*;

    #[test] fn t_always() { assert_eq!(always(), 100); }
    #[test] fn t_const() { assert!(black_box(0) < NUMBER); }
    #[test] fn t_const_fn() { assert!(!black_box(&[0_u8; made(1)][..]).is_empty()); }
    #[test] fn t_float() { assert!(half() > 0.0); }
    #[test] fn t_wide() { assert!(wide() > 0); }
    #[test] fn t_text() { assert!(!black_box(text()).is_empty()); }
    #[test] fn t_macro() { assert_eq!(written!(), 106); }
    #[test] fn t_stringify() { assert!(!black_box(spells()).is_empty()); }
    #[test] fn t_const_parameter() { assert_eq!(many(), 108); }
    #[test] fn t_match() { assert_eq!(chooses(black_box(4)), 109); }
    #[test] fn t_deep() { assert_eq!(black_box(&DEEP).next.unwrap().next.unwrap().value, 110); }
    #[test] fn t_bytes() { assert_eq!(black_box(&BYTES)[8], b'o'); }
    #[test] fn t_atomic() { assert_eq!(COUNT.load(Relaxed), 112); }
    #[test] fn t_lazy() { assert_eq!(*LAZY, 113); }
    #[test] fn t_functions() { assert_eq!(black_box(&TABLE)[0](), 1); }
    #[test] fn t_aligned() { assert_eq!(black_box(&ROOM) as *const Room as usize % 64, 0); }
    #[test] fn t_thread() { assert_eq!(OWN.get(), 116); }
    #[test] fn t_thread_lazy() { assert_eq!(LATER.get(), 117); }
    #[test] fn t_default() { assert_eq!(Dog.says(), 118); }
    #[test] fn t_blanket() { assert_eq!(5_u8.named(), 119); }
    #[test] fn t_lookup() { assert_eq!(Meter.read(), 120); }
    #[test] fn t_deref() { assert_eq!(Outside.size(), 1); }
    #[test] fn t_vtable() { assert_eq!(legs(black_box::<&dyn Walks>(&Dog)), 4); }
    #[test] fn t_drop() { drop(black_box(Holder { _held: Held(1) })); }
    #[test] fn t_new_drop() { drop(black_box(vec![Quiet(1)])); }
    #[test] fn t_display() { assert_eq!(format!("{Shown}"), "a 125"); }
    #[test] fn t_derive() { assert!(black_box(Pair { a: 1, b: 2 }) == Pair { a: 1, b: 2 }); }
    #[test] fn t_sort() { assert_eq!(ranks()[0].0, 1); }
    #[test] fn t_hidden() { assert_eq!(size_of_val(&hidden()), 1); }
    #[test] fn t_size() { assert_eq!(black_box(size_of::<Small>()), 1); }
    #[test] fn t_type_name() { assert!(!black_box(type_name::<Called>()).is_empty()); }
    #[test] fn t_type_id() { assert!(black_box(TypeId::of::<Known>()) != TypeId::of::<u8>()); }
    #[test] fn t_async() { assert!(pin!(later()).poll(&mut Context::from_waker(Waker::noop())).is_ready()); }
    #[test] fn t_exported() { assert_eq!(unsafe { others::exported() }, 133); }
    #[test] fn t_exported_data() { assert_eq!(unsafe { others::SHARED }, 134); }
    #[test] fn t_global_asm() { assert_eq!(unsafe { others::assembled() }, 135); }
    #[test] fn t_asm() { inline(); }
    #[test] #[should_panic] fn t_unwinds() { fails(); }
    #[test] fn t_line() { assert!(line() > 0); }
    #[test] fn t_location() { assert!(black_box(called()) > 0); }
    // LLVM makes one function of all those that do the same, so this one does what no other does.
    #[test] fn t_nothing() { black_box("nothing"); }
}

#[track_caller]
fn caller() -> u32 { Location::caller().line() }
fn line() -> u32 { black_box(line!()) }
fn called() -> u32 { caller() }
"##;

/// Each edit, and the test that it changes.
const EDITS: [(&str, &str, &str); 45] = [
    ("black_box(100)", "black_box(200)", "t_always"),
    ("NUMBER: u32 = 101", "NUMBER: u32 = 201", "t_const"),
    ("usize + 102", "usize + 202", "t_const_fn"),
    ("103.12345", "203.12345", "t_float"),
    ("0x1040_", "0x2040_", "t_wide"),
    ("it is 105", "it is 205", "t_text"),
    ("black_box(106) } }", "black_box(206) } }", "t_macro"),
    ("spelled!(a_107)", "spelled!(a_207)", "t_stringify"),
    ("times::<108>", "times::<208>", "t_const_parameter"),
    ("4 => 109", "4 => 209", "t_match"),
    ("value: 110", "value: 210", "t_deep"),
    ("\\0o\\0", "\\0p\\0", "t_bytes"),
    ("AtomicU32::new(112)", "AtomicU32::new(212)", "t_atomic"),
    ("black_box(113)", "black_box(213)", "t_lazy"),
    ("[one, two]", "[two, one]", "t_functions"),
    ("#[repr(C, align(64))]", "#[repr(C)]", "t_aligned"),
    ("Room([115; 64])", "Room([215; 64])", "t_aligned"),
    ("Cell::new(116)", "Cell::new(216)", "t_thread"),
    ("black_box(117)", "black_box(217)", "t_thread_lazy"),
    ("black_box(118)", "black_box(218)", "t_default"),
    ("impl Speaks for Dog {}", "impl Speaks for Dog { fn says(&self) -> u32 { 218 } }", "t_default"),
    ("black_box(119)", "black_box(219)", "t_blanket"),
    ("struct Meter;", "struct Meter; impl Meter { fn read(&self) -> u32 { black_box(220) } }", "t_lookup"),
    ("use First as", "use Second as", "t_deref"),
    ("struct Outside;", "struct Outside; impl Outside { fn size(&self) -> u32 { black_box(3) } }", "t_deref"),
    (
        "fn legs(&self) -> u32; fn arms(&self) -> u32 { 3 }",
        "fn arms(&self) -> u32 { 3 } fn legs(&self) -> u32;",
        "t_vtable",
    ),
    ("black_box(123)", "black_box(223)", "t_drop"),
    (
        "struct Quiet(u32);",
        "struct Quiet(u32); impl Drop for Quiet { fn drop(&mut self) { black_box(224); } }",
        "t_new_drop",
    ),
    ("write_str(\"a 125\")", "write_str(\"a 225\")", "t_display"),
    ("struct Pair { a: u32, b: u32 }", "struct Pair { b: u32, a: u32 }", "t_derive"),
    ("|it| it.0)", "|it| 9 - it.0)", "t_sort"),
    ("{ 7_u8 }", "{ 7_u16 }", "t_hidden"),
    ("{ _a: u8 }", "{ _a: u16 }", "t_size"),
    ("Old as Called", "New as Called", "t_type_name"),
    ("Old as Known", "New as Known", "t_type_id"),
    ("black_box(132)", "black_box(232)", "t_async"),
    ("black_box(133)", "black_box(233)", "t_exported"),
    ("SHARED: u32 = 134", "SHARED: u32 = 234", "t_exported_data"),
    ("ANSWER: u32 = 135", "ANSWER: u32 = 235", "t_global_asm"),
    ("asm!(\"nop\") }", "asm!(\"nop\", \"nop\") }", "t_asm"),
    ("let _bye = ();", "let _bye = Bye;", "t_unwinds"),
    ("panic!(\"no\")", "panic!(\"yes\")", "t_unwinds"),
    ("fn line()", "\nfn line()", "t_line"),
    ("fn called()", "\nfn called()", "t_location"),
    ("fn line() -> u32 { black_box(line!()) }", "fn line() -> u32 { black_box(column!()) }", "t_line"),
];

/// Tries each edit by itself, and says which ones do not change the test that they should, or change one that has
/// nothing to do with any of them.
fn wrong(desk: &Desk) -> Vec<String> {
    let passed = desk.groups(PROGRAM).unwrap();
    let one = |(before, after, test): &(&str, &str, &str)| {
        assert_eq!(PROGRAM.matches(before).count(), 1, "{before}");
        let changed = desk.changed(&passed, &PROGRAM.replace(before, after));
        let has = |it: &str| changed.split(' ').any(|name| name == format!("tests::{it}"));
        // On a Mac, what the strictest data wants counts for all that is next to it.
        let is_apart = !(is_for_mac() && before.contains("align"));
        let is_wrong = !has(test) || (is_apart && has("t_nothing"));
        is_wrong.then(|| format!("{before} -> {after}: {test} is not all of {changed:?}"))
    };
    EDITS.iter().filter_map(one).collect()
}

#[test]
fn what_an_edit_changes_behind_a_test_is_found() {
    assert_eq!(wrong(&Desk::new(&[])), [""; 0]);
}

#[test]
fn it_is_found_if_rustc_compiles_only_what_has_changed() {
    assert_eq!(wrong(&Desk::incremental()), [""; 0]);
}

#[test]
fn it_is_found_if_the_program_is_optimized() {
    assert_eq!(wrong(&Desk::new(&["-Copt-level=3"])), [""; 0]);
}
