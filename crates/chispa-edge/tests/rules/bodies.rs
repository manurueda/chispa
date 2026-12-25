//! Which functions keep their body for themselves.

use super::*;

#[test]
fn others_only_call_a_plain_function() {
    check(
        Same::Interface,
        &[
            "pub fn f() -> u8 { 1 }",
            "fn f() -> u8 { 1 }",
            "pub fn f<'a>(a: &'a u8) -> &'a u8 { g(1) }",
            "pub unsafe extern \"C\" fn f() { 1 }",
            "pub fn f() -> Box<dyn Fn()> { 1 }",
            "#[inline(never)] #[cold] #[track_caller] #[must_use] pub fn f() -> u8 { 1 }",
            "#[allow(unused)] #[rustfmt::skip] pub fn f() -> u8 { 1 }",
            "#[cfg(unix)] #[deprecated] #[target_feature(enable = \"neon\")] pub fn f() -> u8 { 1 }",
            "#[no_mangle] pub fn f() -> u8 { 1 }",
            "#[unsafe(export_name = \"g\")] pub fn f() -> u8 { 1 }",
            "impl S { pub fn f(&self) -> u8 { 1 } }",
            "impl<'a> S<'a> { pub fn f(&self) -> u8 { 1 } }",
            "impl Drop for S { fn drop(&mut self) { 1 } }",
            "pub mod m { pub fn f() -> u8 { 1 } }",
            "pub fn f<T>() { fn g() { 1 } g() }",
            "pub trait T { fn f() { fn g() { 1 } g() } }",
            "#[make] pub struct S; pub fn f() -> u8 { 1 }",
            "impl<T> S<T> { pub fn g() {} } pub fn f() -> u8 { 1 }",
            "#[cfg_attr(test, inline)] pub fn f() -> u8 { 1 }",
            "pub fn f() { #[no_mangle] fn g() { 1 } }",
            "pub fn f() { #[cfg_attr(test, make)] fn g() { 1 } }",
            "pub fn f() { mod m { pub fn g() { 1 } } }",
        ],
    );
}

#[test]
fn others_compile_the_rest() {
    check(
        Same::Nothing,
        &[
            "pub fn f<T>() { 1 }",
            "pub fn f<const N: usize>() { 1 }",
            "pub fn f<'a, T>(a: &'a T) { 1 }",
            "pub fn f(a: impl Copy) { 1 }",
            "pub fn f(a: &[impl Copy]) { 1 }",
            "pub fn f() -> impl Copy { 1 }",
            "pub fn f() -> Result<impl Copy, ()> { 1 }",
            "pub const fn f() -> u8 { 1 }",
            "pub async fn f() { 1 }",
            "#[inline] pub fn f() { 1 }",
            "#[inline(always)] pub fn f() { 1 }",
            "#[cfg_attr(unix, inline)] pub fn f() { 1 }",
            "#[cfg_attr(not(test), inline)] pub fn f() { 1 }",
            "#[tokio::main] pub fn f() { 1 }",
            "#[cfg_attr(unix, tokio::main)] pub fn f() { 1 }",
            "impl<T> S<T> { pub fn f() { 1 } }",
            "impl<const N: usize> S<N> { pub fn f() { 1 } }",
            "impl<T> S<T> { pub fn f() { impl A {} } pub fn g() { 1 } }",
            "impl<T> Clone for S<T> { fn f() { 1 } }",
            "impl S { #[inline] pub fn f() { 1 } }",
            "impl S { pub fn f<T>() { 1 } }",
            "pub trait T { fn f() { 1 } }",
            "#[make] impl S { pub fn f() { 1 } }",
            "#[make] pub mod m { pub fn f() { 1 } }",
            "#[make] pub trait T { fn f() { 1 } }",
            "make! { pub fn f() { 1 } }",
        ],
    );
}

#[test]
fn a_body_that_writes_something_for_others_counts() {
    check(
        Same::Nothing,
        &[
            "pub fn f() { impl From<[u8; 1]> for A {} }",
            "pub fn f() { #[macro_export] macro_rules! m { () => { 1 } } }",
            "pub fn f() { #[no_mangle] fn g(a: [u8; 1]) {} }",
            "pub fn f() { #[derive(Serialize)] struct S([u8; 1]); }",
            "pub fn f() { make! { impl A for B { const C: u8 = 1; } } }",
        ],
    );
}

#[test]
fn something_for_others_can_be_inside_of_something_private() {
    check(
        Same::Nothing,
        &[
            "fn f() { impl From<[u8; 1]> for A {} }",
            "fn f<T>() { impl From<[u8; 1]> for A {} }",
            "const A: () = { impl From<[u8; 1]> for B {} };",
            "static A: () = { impl From<[u8; 1]> for B {} };",
            "struct S { a: [u8; { impl From<[u8; 1]> for B {} 0 }] }",
            "trait T { fn f() { impl From<[u8; 1]> for B {} } }",
            "struct S; impl S { fn f() { impl From<[u8; 1]> for B {} } }",
            "struct S; impl Drop for S { fn drop() { impl From<[u8; 1]> for B {} } }",
            "mod m { fn f() { #[macro_export] macro_rules! g { () => { 1 } } } }",
            "macro_rules! make { ($a:expr) => { impl A for [(); $a] {} } } fn f<T>() { make!(1) }",
            "macro_rules! make { ($a:expr) => { impl A for [(); $a] {} } } const A: () = { make!(1) };",
        ],
    );
}

#[test]
fn a_macro_of_the_crate_can_write_something_for_others() {
    let library = |macros: &str| format!("{macros} pub fn f() {{ make!(1); }}");
    let edit = |macros: &str| edit(&library(macros), &library(macros).replace('1', "2"));
    for quiet in ["$a", "#[inline] fn g() { $a }", "#[allow(unused)] let a = #($a);"] {
        assert_eq!(edit(&format!("macro_rules! make {{ ($a:expr) => {{ {quiet} }} }}")), Same::Interface, "{quiet}");
    }
    for loud in [
        "impl A for B { const C: u8 = $a; }",
        "#[start] fn g() { $a }",
        "#[derive(A)] struct S([u8; $a]);",
        "#[$meta] fn g() { $a }",
        "{ { #[no_mangle] fn g() { $a } } }",
    ] {
        assert_eq!(edit(&format!("macro_rules! make {{ ($a:expr) => {{ {loud} }} }}")), Same::Nothing, "{loud}");
    }
    // It does not write the patterns of its rules. Whoever calls it with one of these words has it in the call.
    for pattern in ["([impl]) => { 5 };", "(impl $b:ty) => { 5 };", "(#[$meta:meta] $b:ty) => { 5 };"] {
        assert_eq!(
            edit(&format!("macro_rules! make {{ {pattern} ($a:expr) => {{ $a }} }}")),
            Same::Interface,
            "{pattern}"
        );
    }
    let given = |body: &str| format!("macro_rules! make {{ ($($a:tt)*) => {{ $($a)* }} }} pub fn f() {{ {body}; 1 }}");
    assert_eq!(super::edit(&given("make!(3)"), &given("make!(3)").replace('1', "2")), Same::Interface);
    let given = given("make!(impl A for B {})");
    assert_eq!(super::edit(&given, &given.replace('1', "2")), Same::Nothing);
    // It is only important if it is called inside of something that others do not see.
    let make = "macro_rules! make { () => { impl A for B {} } }";
    check(
        Same::Interface,
        &[
            &format!("{make} make!(); pub fn f() {{ 1 }}"),
            &format!("{make} pub mod m {{ make!(); pub fn f() {{ 1 }} }}"),
            "use other::make as build; pub fn f() { build!(1) }",
        ],
    );
    let writes = "($a:expr) => { impl A for [(); $a] {} }";
    for macros in [
        format!("macro_rules! make {{ ($a:expr) => {{ other!($a) }} }} macro_rules! other {{ {writes} }}"),
        format!("macro_rules! other {{ {writes} }} use other as make;"),
        format!("macro_rules! other {{ () => {{ macro_rules! make {{ {writes} }} }} }} other!();"),
        format!("make_all! {{ macro_rules! make {{ {writes} }} }}"),
    ] {
        assert_eq!(edit(&macros), Same::Nothing, "{macros}");
    }
}

#[test]
fn when_others_see_everything_every_change_counts() {
    let text = "pub fn f() -> u8 { 1 }";
    for compile in [Compile { shows_everything: true, ..LIBRARY }, Compile { has_macros: true, ..LIBRARY }] {
        let digests = |text: &str| digests(&[("src/lib.rs", text)], &compile);
        assert_eq!(compare(&digests(text), &digests(&text.replace('1', "2"))), Same::Nothing);
        assert_eq!(compare(&digests(text), &digests("pub fn f() -> u8 { 1 } // One.")), Same::Code);
    }
}

#[test]
fn with_an_unfinished_language_every_change_counts() {
    check(
        Same::Nothing,
        &[
            "#![feature(type_alias_impl_trait)] pub fn f() -> u8 { 1 }",
            "#![cfg_attr(unix, feature(type_alias_impl_trait))] pub fn f() -> u8 { 1 }",
        ],
    );
    check(Same::Interface, &["#![cfg_attr(docsrs, feature(doc_cfg, doc_auto_cfg))] pub fn f() -> u8 { 1 }"]);
}

#[test]
fn a_stable_compiler_has_nothing_unfinished() {
    let compile = Compile { is_stable: true, ..LIBRARY };
    let digests = |body| {
        let library = format!("#![cfg_attr(fast, feature(type_alias_impl_trait))] pub fn f() -> u8 {{ {body} }}");
        digests(&[("src/lib.rs", &library)], &compile)
    };
    assert_eq!(compare(&digests(1), &digests(2)), Same::Interface);
}

#[test]
fn syntax_that_we_do_not_know_counts() {
    check(Same::Nothing, &["pub macro m($a:expr) { 1 }", "pub fn f() { macro m($a:expr) { 1 } }"]);
    assert_eq!(edit("pub macro m() { a+b }", "pub macro m() { a + b }"), Same::Nothing);
}
