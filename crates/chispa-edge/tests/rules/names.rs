//! Private things, which others need only if something that they need mentions them.

use super::*;

const VISIBLE: &str = "pub fn call<T>(t: T) { helper(t) }";

/// Adds some private code to a library with a function that others compile and one that they only call.
fn add(private: &str) -> Same {
    let library = |body: &str, private: &str| format!("{VISIBLE}\npub fn f() {{ {body} }}\n{private}");
    edit(&library("1", ""), &library("2", private))
}

#[test]
fn nobody_sees_a_private_thing_that_they_do_not_need() {
    for private in [
        "fn other() -> u8 { 1 }",
        "fn other<T>() {}",
        "const OTHER: u8 = 1;",
        "static OTHER: u8 = 1;",
        "type Other = u8;",
        "struct Other { a: u8 }",
        "enum Other { A }",
        "union Other { a: u8 }",
        "trait Other { const A: u8; type B; fn a(); }",
        "macro_rules! other { () => { impl u8 {} } }",
        "mod other { pub fn a() {} struct S; impl S {} }",
        "pub(crate) fn other() {}",
        "pub(super) fn other() {}",
    ] {
        assert_eq!(add(private), Same::Interface, "{private}");
    }
}

#[test]
fn a_private_thing_with_a_name_that_they_need_counts() {
    for private in [
        "fn helper(a: u8) {}",
        "const helper: u8 = 1;",
        "struct helper;",
        "mod helper {}",
        "use dep::helper;",
        "use dep::other as helper;",
        "mod m { pub(crate) fn helper() {} }",
        "fn r#helper() {}",
    ] {
        assert_eq!(add(private), Same::Nothing, "{private}");
    }
}

#[test]
fn a_private_thing_is_only_for_its_module_and_those_inside() {
    let calls = "pub mod a { pub fn f<T>() { helper() } }";
    for private in ["fn helper(a: [u8; 1]) {}", "use dep1::helper;", "struct S; impl S { fn helper(a: [u8; 1]) {} }"] {
        for other in ["", "pub use std::fs;", "use std::fs::*;"] {
            check(Same::Interface, &[&format!("{calls} mod b {{ {other} {private} }}")]);
        }
        check(Same::Nothing, &[&format!("{private} pub mod a {{ pub fn f<T>(s: S) {{ super::helper() }} }}")]);
    }
    check(Same::Nothing, &[&format!("{calls} mod b {{ pub(super) fn helper(a: [u8; 1]) {{}} }}")]);
}

#[test]
fn what_a_macro_mentions_is_where_it_is_called() {
    let call = "pub mod a { pub fn f<T>() { m!() } fn helper(a: [u8; 1]) {} }";
    check(Same::Nothing, &[&format!("macro_rules! m {{ () => {{ helper() }} }} {call}")]);
    check(Same::Nothing, &["#[macro_use] mod b { macro_rules! m { () => { 1 } } } pub fn f<T>() { m!() }"]);
}

#[test]
fn what_they_need_of_a_private_function_is_how_to_call_it() {
    check(
        Same::Nothing,
        &[
            "pub fn call<T>(t: T) { helper(0) } fn helper(a: [u8; 1]) {}",
            "pub fn call<T>(t: T) { helper(0) } fn helper<T>(a: T) { 1 }",
        ],
    );
    check(Same::Interface, &["pub fn call<T>(t: T) { helper(0) } fn helper(a: u8) { 1 }"]);
}

#[test]
fn names_lead_to_more_names() {
    check(
        Same::Nothing,
        &[
            "pub const A: u8 = B; const B: u8 = C; const C: u8 = 1;",
            "pub struct A { b: B } struct B { c: C } type C = [u8; 1];",
            "pub fn f(a: [u8; N]) {} const N: usize = 1;",
            "pub fn f<T>() { g() } const fn g() -> u8 { 1 }",
            "pub fn f<T>() { let g = m::g; } mod m { pub const g: u8 = 1; }",
            "pub trait T { const A: u8 = B; } const B: u8 = 1;",
            "pub fn f<T>() { u8::A } trait T { const A: [u8; 1]; }",
            "pub enum E { A = B } const B: isize = 1;",
            "#[inline] pub fn f() { g!() } macro_rules! g { () => { h() } } fn h() -> [u8; 1] {}",
        ],
    );
    check(
        Same::Interface,
        &[
            "pub fn f() { g() } fn g() { h() } fn h() -> [u8; 1] {}",
            "pub const A: u8 = 0; const B: u8 = C; const C: u8 = 1;",
        ],
    );
}

#[test]
fn a_macro_can_find_a_name_in_a_text() {
    check(
        Same::Nothing,
        &[
            "pub fn f<T>() { print!(\"{A}\") } const A: u8 = 1;",
            "pub fn f<T>() { print!(\"\\n{A:?}\") } const A: u8 = 1;",
            "#[derive(Serialize)] pub struct S { #[serde(default = \"m::zero\")] a: u8 } mod m { pub fn zero() -> [u8; 1] {} }",
            "#[derive(Serialize)] pub struct S { #[serde(with = \"in::m\")] a: u8 } mod m { fn zero() -> [u8; 1] {} }",
            "#[derive(Serialize)] pub struct S { #[serde(with = \"H\")] a: u8 } struct H; impl H { fn write<T>() { 1 } }",
            "#[derive(Serialize)] pub struct S { #[serde(with = \"m::H\")] a: u8 } mod m { pub struct H; } impl m::H { fn write<T>() { 1 } }",
            "#[derive(Serialize)] pub struct S { #[serde(with = \"n\")] a: u8 } mod m { fn zero() -> [u8; 1] {} } use m as n;",
            "pub fn f<T>() { print!(\"{cafe\u{301}}\") } const caf\u{e9}: u8 = 1;",
            "make! { [<get_ $a>]() } fn get_it() -> [u8; 1] {}",
        ],
    );
    check(
        Same::Interface,
        &[
            "pub const A: &str = \"B\"; const B: u8 = 1;",
            "/// B\n#[derive(Serialize)] pub struct S; const B: u8 = 1;",
            "#[deprecated(note = \"B\")] pub fn f() {} const B: u8 = 1;",
        ],
    );
}

#[test]
fn what_others_always_need() {
    check(
        Same::Nothing,
        &[
            "extern crate dep1;",
            "#[make] use dep1::a;",
            "extern \"C\" { fn f(a: [u8; 1]); }",
            "make!(1);",
            "const _: () = assert!(1 == 1);",
            "use dep1::*;",
            "#[no_mangle] fn f() -> [u8; 1] {}",
            "#[unsafe(export_name = \"g\")] fn f() -> [u8; 1] {}",
            "#[used] static A: u8 = 1;",
            "#[link_section = \"x\"] static A: u8 = 1;",
            "#[macro_export] macro_rules! m { () => { 1 } }",
            "#[cfg_attr(not(test), macro_export)] macro_rules! m { () => { 1 } }",
            "#[make] fn f() { 1 }",
            "#[global_allocator] static A: B<1> = B;",
            "#[macro_use] mod m1 {}",
            "#![no_std1]",
        ],
    );
}

#[test]
fn a_module_for_the_compiler_does_not_need_the_rest() {
    check(
        Same::Interface,
        &["#[macro_use] mod m {} fn f(a: [u8; 1]) {}", "#[path = \"n\"] mod m {} fn f(a: [u8; 1]) {}"],
    );
}

#[test]
fn what_is_public_in_a_private_module_is_needed_by_its_name() {
    let library = |public: &str| format!("{public} mod m {{ pub fn f() {{}} pub fn g(a: [u8; 1]) {{}} }}");
    let change = |public: &str| check(Same::Nothing, &[&library(public)]);
    check(Same::Interface, &[&library(""), &library("pub use m::f;"), &library("pub fn h<T>() { m::f() }")]);
    change("pub use m::g;");
    change("pub use m::*;");
    change("pub use m;");
    change("pub use m as n;");
    change("use m as n; pub use n::*;");
    change("pub fn h<T>() { m::g(0) }");
    change("make! { pub use m::*; }");
    change("macro_rules! open { () => { pub use m::*; } } open!();");
    change("#[make] mod n { use super::m; }");
    check(
        Same::Nothing,
        &[
            "pub mod m { pub mod n { pub fn g(a: [u8; 1]) {} } }",
            "mod m { pub mod n { pub fn g(a: [u8; 1]) {} } } pub use m::n;",
        ],
    );
    check(
        Same::Interface,
        &["pub mod m { mod n { pub fn g(a: [u8; 1]) {} } }", "mod m { pub mod n { pub fn g(a: [u8; 1]) {} } }"],
    );
    for up in ["super::*", "super::{self as up}", "super::super::m::{self as up}"] {
        let library = format!("pub use m::n; mod m {{ pub fn g(a: [u8; 1]) {{}} pub mod n {{ pub use {up}; }} }}");
        check(Same::Nothing, &[&library]);
    }
    check(Same::Nothing, &["pub use m::me; mod m { pub fn g(a: [u8; 1]) {} pub use self::{self as me}; }"]);
}

#[test]
fn a_macro_sees_only_the_macros_above_it() {
    let two =
        ["macro_rules! m { () => { 1 } }", "pub mod a { pub fn f<T>() { m!() } }", "macro_rules! m { () => { 2 } }"];
    assert_eq!(edit(&two.join(" "), &[two[0], two[2], two[1]].join(" ")), Same::Nothing);
    // We do not see which macros a macro writes.
    for writes in ["include!(\"macros.rs\");", "#[cfg_attr(not(test), make)] struct S;"] {
        let uses = "mod a { impl T for u8 { const A: u8 = m!(); } }";
        assert_eq!(edit(&[writes, uses].join(" "), &[uses, writes].join(" ")), Same::Nothing, "{writes}");
    }
}

#[test]
fn lints_and_documentation_are_not_for_others() {
    assert_eq!(edit("pub fn f() {}", "#[allow(unused)] pub fn f() {}"), Same::Interface);
    assert_eq!(edit("pub fn f() {}", "#![warn(unused)]\n//! One.\npub fn f() {}"), Same::Interface);
    assert_eq!(edit("#[make] pub fn f() {}", "#[make] #[allow(unused)] pub fn f() {}"), Same::Nothing);
    assert_eq!(edit("pub fn f() {}", "#[must_use] pub fn f() {}"), Same::Nothing);
}
