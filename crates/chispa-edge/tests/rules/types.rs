//! Types, traits and what is implemented for them.

use super::*;

#[test]
fn all_of_a_type_that_others_need_counts() {
    check(
        Same::Nothing,
        &[
            "pub struct S { a: [u8; 1] }",
            "pub enum E { A([u8; 1]) }",
            "pub union U { a: [u8; 1] }",
            "pub trait T { fn f(a: [u8; 1]); }",
            "pub fn f(a: S) {} struct S { a: [u8; 1] }",
            "pub fn f() -> impl Copy { S } struct S { a: [u8; 1] }",
            "impl T for u8 { type A = S; } struct S { a: [u8; 1] }",
        ],
    );
}

#[test]
fn a_type_that_others_cannot_get_is_ours() {
    check(
        Same::Interface,
        &[
            "struct S { a: [u8; 1] }",
            "#[repr(C)] #[non_exhaustive] struct S { a: [u8; 1] }",
            "#[derive(Default)] enum E { #[default] A, B([u8; 1]) }",
            "struct S { a: [u8; 1] } impl S { pub fn new() -> Self {} }",
            "struct S { a: u8 } impl S { pub fn new(a: [u8; 1]) -> Self {} }",
            "struct S { a: u8 } impl Clone for S { fn clone(a: [u8; 1]) -> Self {} }",
            "struct S<T> { a: T } impl<T> Clone for S<T> { fn clone(&self) -> Self { 1 } }",
            "trait T { fn f(a: [u8; 1]); } impl T for u8 { fn f(a: [u8; 1]) {} }",
            "mod m { pub struct S { a: [u8; 1] } impl S { pub fn new(a: [u8; 1]) -> Self {} } }",
        ],
    );
}

#[test]
fn what_a_type_that_others_need_can_do_counts() {
    check(
        Same::Nothing,
        &[
            "pub struct S; impl S { pub fn f(a: [u8; 1]) {} }",
            "pub struct S; impl S { pub const A: u8 = 1; }",
            "pub struct S; impl S { make!(1); }",
            "pub struct S; impl T<[u8; 1]> for S {}",
            "pub struct S<T>(T); impl<T> S<T> where [T; 1]: Copy { pub fn f() {} }",
            "pub fn f(a: S) {} struct S; impl S { pub fn f(a: [u8; 1]) {} }",
            "pub struct S { a: A } struct A; impl Drop for A { fn drop(a: [u8; 1]) {} }",
        ],
    );
    check(
        Same::Interface,
        &[
            "pub struct S; impl S { fn f(a: [u8; 1]) {} }",
            "pub struct S; impl S { const A: u8 = 1; }",
            "pub struct S; impl S { #[cfg(not(test))] fn f(a: [u8; 1]) {} }",
        ],
    );
}

#[test]
fn a_private_method_counts_if_its_name_does() {
    check(Same::Nothing, &["pub struct S; impl S { fn f(a: [u8; 1]) {} } pub fn g<T>(s: S) { s.f(0) }"]);
}

#[test]
fn a_private_method_can_come_and_go() {
    let with = |private: &str| format!("pub struct S; impl S {{ pub fn f() {{}} {private} pub fn g() {{}} }}");
    assert_eq!(edit(&with(""), &with("fn h() {}")), Same::Interface);
    assert_eq!(edit(&with("fn h() {}"), &with("const A: u8 = 1; fn h() {} fn i() {}")), Same::Interface);
    assert_eq!(edit(&with(""), &with("pub fn h() {}")), Same::Nothing);
    assert_eq!(edit("pub struct S;", "pub struct S; impl S { fn f() {} }"), Same::Interface);
}

#[test]
fn we_only_know_the_types_of_the_same_module() {
    check(
        Same::Nothing,
        &[
            "type A = u8; impl T for A { fn f(a: [u8; 1]) {} }",
            "use dep::A; impl T for A { fn f(a: [u8; 1]) {} }",
            "struct A; impl T for &A { fn f(a: [u8; 1]) {} }",
            "struct A; impl T<A> for u8 { fn f(a: [u8; 1]) {} }",
            "struct A; impl<A> T for A { fn f(a: [u8; 1]) {} }",
            "trait A {} impl T for <u8 as A>::B { fn f(a: [u8; 1]) {} }",
            "pub struct A; mod m { struct A; impl ::A { pub fn f(a: [u8; 1]) {} } }",
            "mod m { struct A; impl ::A { pub fn f(a: [u8; 1]) {} } }",
            "#[cfg(unix)] struct A; #[cfg(not(unix))] use dep::A; impl T for A { fn f(a: [u8; 1]) {} }",
            "#[cfg(unix)] struct A; #[cfg(not(unix))] type A = u8; impl T for A { fn f(a: [u8; 1]) {} }",
        ],
    );
}

#[test]
fn something_loud_in_a_private_type_counts() {
    check(
        Same::Nothing,
        &[
            "struct S; impl S { #[no_mangle] pub extern \"C\" fn f(a: [u8; 1]) {} }",
            "pub struct S; #[make] impl S { fn f(a: [u8; 1]) {} }",
        ],
    );
}

#[test]
fn the_numbers_of_the_implementations_are_in_the_names_of_their_functions() {
    let (ours, theirs) = ("impl Ours { fn f() {} }", "impl Theirs { pub fn f() {} }");
    let types = "struct Ours; pub struct Theirs;";
    assert_eq!(edit(&format!("{types} {theirs}"), &format!("{types} {theirs} {ours}")), Same::Interface);
    assert_eq!(edit(&format!("{types} {theirs}"), &format!("{types} {ours} {theirs}")), Same::Nothing);
    let with = |condition: &str| format!("{types} #[cfg({condition})] {ours} {theirs}");
    assert_eq!(edit(&with("unix"), &with("windows")), Same::Nothing);
}

#[test]
fn the_numbers_of_what_macros_write_are_too() {
    // The first one writes nothing that others link to: all that it writes is `#[inline]`.
    let theirs = [
        "#[derive(Clone)] pub struct Theirs;",
        "#[derive(Clone)] pub struct Theirs<T>(T);",
        "#[derive(Clone)] pub enum Theirs<T> { A(T) }",
        "#[derive(Clone, Copy)] pub union Theirs<T: Copy> { a: T }",
        "#[derive(Error)] pub struct Theirs;",
        "make! { struct Theirs; }",
    ];
    for (number, theirs) in theirs.iter().enumerate() {
        let expected = if number == 0 { Same::Interface } else { Same::Nothing };
        let derive = "#[derive(Clone)] struct Ours;";
        assert_eq!(edit(theirs, &format!("{derive} {theirs}")), expected, "{theirs}");
        assert_eq!(edit(theirs, &format!("{theirs} {derive}")), Same::Interface, "{theirs}");
        // These are numbered before all that macros write, wherever they are.
        let block = "struct Ours; impl Ours {}";
        assert_eq!(edit(theirs, &format!("{theirs} {block}")), expected, "{theirs}");
    }
    let [one, ours, two] = ["make! { struct One; }", "#[derive(Clone)] struct Ours;", "make! { struct Two; }"];
    assert_eq!(edit(&[one, ours, two].join(" "), &[ours, one, two].join(" ")), Same::Nothing);
}

#[test]
fn a_derive_that_we_do_not_know_counts() {
    check(
        Same::Nothing,
        &[
            "#[derive(Serialize)] struct S { a: [u8; 1] }",
            "#[derive(serde::Clone)] struct S { a: [u8; 1] }",
            "use dep::{Other, Debug}; #[derive(Debug)] struct S { a: [u8; 1] }",
            "use dep::Other; use dep::Debug; #[derive(Debug)] struct S { a: [u8; 1] }",
        ],
    );
    check(Same::Interface, &["#[derive(Clone, Debug)] struct S { a: [u8; 1] }"]);
}
