//! What an import can bring without saying it: traits, and all that comes with a `*`.

use super::*;

#[test]
fn an_import_is_a_piece_by_itself() {
    let import = |names: &str| format!("use std::collections::{{{names}}};\npub fn f() {{ 1 }}");
    assert_eq!(edit(&import("HashMap"), &import("BTreeMap, HashMap")), Same::Interface);
    let import = |names: &str| format!("{}\npub fn g<T>(a: HashMap<T, T>) {{ }}", import(names));
    assert_eq!(edit(&import("HashMap"), &import("BTreeMap, HashMap")), Same::Interface);
    assert_eq!(edit(&import("HashMap"), &import("HashSet as HashMap")), Same::Nothing);
}

#[test]
fn an_import_with_another_name_answers_to_that_one() {
    let library = |import: &str, name: &str| format!("{import} pub fn f<T>(a: {name}) {{ }}");
    assert_eq!(edit(&library("", "Two"), &library("use dep::One as Two;", "Two")), Same::Nothing);
    assert_eq!(edit(&library("", "One"), &library("use dep::One as Two;", "One")), Same::Interface);
}

#[test]
fn an_import_can_be_a_trait_with_a_method_that_others_need() {
    let generic = "pub fn f<T>(a: T) { a.size() }";
    let plain = "pub fn f(a: &str) { a.size() }";
    let add = |library: &str, import: &str| edit(library, &format!("{import} {library}"));
    assert_eq!(add(generic, "use dep::Size;"), Same::Nothing);
    assert_eq!(add(generic, "use dep::Size as _;"), Same::Nothing);
    assert_eq!(add(generic, "use std::io::Read;"), Same::Nothing);
    assert_eq!(add(generic, "use std::collections::HashMap;"), Same::Interface);
    assert_eq!(add(generic, "use std::fs;"), Same::Interface);
    assert_eq!(add(plain, "use dep::Size;"), Same::Interface);
    assert_eq!(add("pub fn f<T>(_: T) {}", "use dep::Size as _;"), Same::Interface);
    assert_eq!(add("pub fn f(a: std::fs::File, b: [u8; N]) {}", "use dep::Size;"), Same::Interface);
    for uses in [
        "pub const A: u8 = B::size();",
        "impl<T> S<T> { pub fn f(a: T) { a.size() } }",
        "impl T for [u8; A::SIZE] {}",
        "impl A { fn f<T>(a: T) { a.size() } } #[make] pub struct S(A, f);",
        "#[derive(Serialize)] #[serde(default = \"A::size\")] pub struct S;",
        "#[derive(Builder)] pub struct S { #[builder(default = \"self.size()\")] a: u8 }",
        "#[derive(Parser)] pub struct S { #[arg(default_value_t = A::size())] a: u8 }",
        "#[derive(Make)] #[make = \"A::size\"] pub struct S;",
        "pub fn f<T>() { match 0 { A::B => {} } }",
        "pub fn f<T>(a: T) { println!(\"{}\", a.size()) }",
        "make! { fn f<T>() { T::size() } }",
        "pub macro f($a:expr) { $a.size() }",
        "#[make] pub fn f() { a.size() }",
        "pub fn f<T>() { write!(a, \"b\") }",
        "pub fn f<T>() { std::writeln!(a) }",
        "pub fn f<T>() { indoc::writedoc!(a, \"b\") }",
        "pub fn f<T>() { println!(\"{}\", write!(a, \"b\")) }",
        "pub fn f<T>(a: T) { m!(a) } macro_rules! m { ($a:expr) => { $a.size() } }",
        "pub fn f<T>(a: T) { n!(a) } macro_rules! m { ($a:expr) => { $a.size() } } use m as n;",
    ] {
        assert_eq!(add(uses, "use dep::Size;"), Same::Nothing, "{uses}");
    }
    // What a macro of another crate writes cannot depend on what its users import.
    for uses in [
        "#[derive(Serialize)] #[serde(rename = \"a.b\")] pub struct S(std::fs::File);",
        "#[derive(serde::Serialize)] pub struct S(std::fs::File);",
        "pub fn f<T>(a: T) { println!(\"{}\", a) }",
    ] {
        assert_eq!(add(uses, "use dep::Size;"), Same::Interface, "{uses}");
    }
}

#[test]
fn we_know_what_an_import_of_the_same_crate_is() {
    let library = |import: &str, name: &str| {
        format!(
            "{import} pub fn f<T>(a: T) {{ a.size() }} mod m {{ pub struct S; pub trait Named {{ fn {name}(&self); }} }}"
        )
    };
    let add = |import: &str, name: &str| edit(&library("", name), &library(import, name));
    assert_eq!(add("use m::S;", "other"), Same::Interface);
    assert_eq!(add("use crate::m::Named as _;", "other"), Same::Interface);
    for import in
        ["use crate::m::Named;", "use crate::m::Named as _;", "use crate::m::Named as U;", "use m::{Named as _, S};"]
    {
        assert_eq!(add(import, "size"), Same::Nothing, "{import}");
    }
    assert_eq!(add("use crate::m::Unknown;", "other"), Same::Nothing);
    // Two things have the same name, and one of them is from another crate.
    for module in [
        "pub use dep::Size;",
        "pub fn Size() {} pub use dep::Size;",
        "pub use dep::*;",
        "make! {}",
        "pub use dep as o; pub use self::o::Size;",
        "pub struct Size; } mod k { pub mod m { pub use dep::Size; }",
    ] {
        let library = |import: &str| {
            format!("{import} pub fn f<T>(a: T) {{ a.size() }} mod m {{ {module} }} mod n {{ struct Size; }}")
        };
        assert_eq!(edit(&library(""), &library("use m::Size as _;")), Same::Nothing, "{module}");
    }
}

#[test]
fn a_module_can_be_called_like_the_standard_library() {
    let core = "mod core { pub trait Command { fn size(&self); } }";
    let uses = "pub fn f<T>(a: T) { a.size() }";
    let library = |import: &str| format!("{core} {import} {uses}");
    assert_eq!(edit(&library(""), &library("use core::Command as _;")), Same::Nothing);
    let library = |import: &str| format!("{core} pub mod m {{ use crate::core; {import} {uses} }}");
    assert_eq!(edit(&library(""), &library("use core::Command as _;")), Same::Nothing);
    // Until the edition of 2018, an import starts at the root.
    let library = |import: &str| format!("{core} pub mod m {{ {import} {uses} }}");
    assert_eq!(edit(&library(""), &library("use core::Command as _;")), Same::Nothing);
    let library = |import: &str| format!("mod a {{ pub use core::Command; }} pub mod m {{ {import} {uses} }}");
    assert_eq!(edit(&library(""), &library("use crate::a::Command as _;")), Same::Interface);
}

#[test]
fn others_can_need_a_type_and_not_who_imports_it() {
    let library = |import: &str| {
        format!("pub struct R; pub mod m {{ pub struct S; }} pub mod n {{ {import} pub fn f<T>(a: T) {{ a.size() }} }}")
    };
    for import in ["use crate::m::S;", "use crate::R;", "use super::R;"] {
        assert_eq!(edit(&library(""), &library(import)), Same::Interface, "{import}");
    }
}

#[test]
fn an_import_can_lead_to_another_one() {
    let library = |import: &str, name: &str| {
        format!(
            "pub mod a {{ {import} pub fn f<T>(a: T) {{ a.size() }} }} mod b {{ pub use super::c::Named; }} \
             mod c {{ pub use super::d::Named; }} mod d {{ pub trait Named {{ fn {name}(&self); }} }}"
        )
    };
    let add = |name: &str| edit(&library("", name), &library("use crate::b::Named;", name));
    assert_eq!(add("size"), Same::Nothing);
    assert_eq!(add("other"), Same::Interface);
    // We look for modules by their name, so it can seem that this one goes round and round.
    let library = |import: &str, kind: &str| {
        format!("{import} pub fn f<T>(a: T) {{ a.size() }} mod b {{ pub use self::b::S; mod b {{ pub {kind} }} }}")
    };
    let add = |kind: &str| edit(&library("", kind), &library("use b::S;", kind));
    assert_eq!(add("struct S;"), Same::Interface);
    assert_eq!(add("trait S { fn size(&self); }"), Same::Nothing);
}

#[test]
fn a_trait_and_who_imports_it_can_be_in_different_modules() {
    let traits =
        "mod m { pub trait A { fn size(&self); } pub trait B { fn size(&self); } pub trait C { fn other(); } }";
    let library = |import: &str| format!("{traits} pub mod n {{ {import} pub fn f<T>(a: T) {{ a.size() }} }}");
    for (before, after) in [("A", "B"), ("A as _", "B as _"), ("A as D", "B as D"), ("C", "{C, A}")] {
        let [before, after] = [before, after].map(|it| library(&format!("use crate::m::{it};")));
        assert_eq!(edit(&before, &after), Same::Nothing, "{after}");
    }
    assert_eq!(edit(&library(""), &library("use crate::m::C;")), Same::Interface);
    let library = |import: &str| format!("{} mod o {{ pub(crate) {import} }}", library("use crate::o::*;"));
    assert_eq!(edit(&library("use crate::m::A;"), &library("use crate::m::B;")), Same::Nothing);
}

#[test]
fn a_macro_can_write_the_methods_of_a_trait() {
    check(Same::Nothing, &["pub fn f<A>(a: A) { a.size() } trait T { make!(1); }"]);
}

#[test]
fn the_imports_of_another_module_can_come_with_a_star() {
    let add = |star: &str, rest: &str| {
        let library = |import: &str| {
            let rest = rest.replace("IMPORT", import);
            format!("pub mod m {{ use {star}; pub fn f<T>(a: T) {{ a.size() }} }} {rest}")
        };
        edit(&library(""), &library("pub(crate) use dep::Size;"))
    };
    for (star, rest) in [
        ("super::*", "IMPORT"),
        ("crate::*", "IMPORT"),
        ("super::a::*", "mod a { IMPORT }"),
        ("super::a::*", "mod a { pub(crate) use super::b::*; } mod b { IMPORT }"),
        ("super::b::*", "mod a { IMPORT } use a as b;"),
        ("super::a::*", "make! { mod a { IMPORT } } mod b { IMPORT }"),
        ("super::super::*", "mod b { IMPORT }"),
        ("super::a::*", "mod a { pub(crate) use super::m::*; IMPORT }"),
        ("super::a::*", "mod a {} mod c { mod a { IMPORT } }"),
        ("super::a::*", "mod a {} mod c { use dep as a; } IMPORT"),
    ] {
        assert_eq!(add(star, rest), Same::Nothing, "{star} {rest}");
    }
    for (star, rest) in [
        ("super::*", "mod a { IMPORT }"),
        ("linked::*", "IMPORT"),
        ("std::fmt::*", "IMPORT"),
        ("alloc::fmt::*", "extern crate alloc; IMPORT"),
        ("super::Kind::*", "IMPORT enum Kind { A }"),
    ] {
        assert_eq!(add(star, rest), Same::Interface, "{star} {rest}");
    }
}

#[test]
fn a_private_name_can_hide_a_trait_that_comes_with_a_star() {
    let add = |library: &str, names: &str| {
        let library = library.replace("USES", "pub fn f<T>(a: T) { a.size() }");
        edit(&library.replace("NAMES", ""), &library.replace("NAMES", names))
    };
    for library in [
        "use linked::*; USES NAMES",
        "use a::*; USES mod a { pub(crate) use linked::*; NAMES }",
        "use a::*; use b::*; USES mod a { pub(crate) use linked::*; } mod b { NAMES }",
        "use a::*; use b::*; USES mod a { pub(crate) use linked::*; } mod b { pub(crate) use super::c::*; } mod c { NAMES }",
        "use c::*; USES pub mod m { use super::*; use super::a::*; USES } mod a { pub(crate) use linked::*; } mod c { NAMES }",
        "pub fn f<T>(a: T) { use m::*; use n::*; a.size() } mod m { pub(crate) use linked::*; } mod n { NAMES }",
    ] {
        for names in ["pub(crate) struct Size;", "pub(crate) type Size = u8;", "pub(crate) use std::fs as Size;"] {
            assert_eq!(add(library, names), Same::Nothing, "{library} {names}");
        }
        // A function and a trait can have the same name.
        assert_eq!(add(library, "fn Size() {} const A: u8 = 1;"), Same::Interface, "{library}");
    }
    for nothing_to_hide in [
        "use dep::Size; USES NAMES",
        "use a::*; USES mod a { NAMES }",
        "use linked::*; pub fn f(a: u8) { a.size() } NAMES",
        "pub mod m { use linked::*; USES } NAMES",
    ] {
        assert_eq!(add(nothing_to_hide, "pub(crate) struct Other;"), Same::Interface, "{nothing_to_hide}");
    }
}

#[test]
fn a_name_that_hides_another_one_can_have_a_condition() {
    for library in [
        "use linked::*; pub fn f<T>(a: T) { a.size() } #[cfg(unix)] struct Size;",
        "use linked::*; pub fn f<T>(a: T) { a.size() } #[cfg(unix)] use std::fs as Size;",
        "pub use linked::*; #[cfg(unix)] fn other() {}",
        "pub use linked::*; #[cfg(unix)] use std::fs;",
    ] {
        assert_eq!(edit(library, &library.replace("unix", "windows")), Same::Nothing, "{library}");
    }
}

#[test]
fn a_star_can_be_inside_of_other_code() {
    for uses in ["pub fn f<T>(a: T) { use m::*; a.size() }", "make! { use m::*; fn f<T>(a: T) { a.size() } }"] {
        let library = |import: &str| format!("{uses} mod m {{ {import} }}");
        assert_eq!(edit(&library(""), &library("pub(crate) use dep::Size;")), Same::Nothing, "{uses}");
    }
    let library = |import: &str| format!("pub fn f(a: u8) {{ use m::*; a.size() }} mod m {{ {import} }}");
    assert_eq!(edit(&library(""), &library("pub(crate) use dep::Size;")), Same::Interface);
}

#[test]
fn a_private_name_can_hide_a_public_one() {
    let library = |names: &str| format!("pub use dep::*; {names}");
    assert_eq!(edit(&library(""), &library("fn other() {}")), Same::Nothing);
    assert_eq!(edit(&library(""), &library("use std::fs;")), Same::Nothing);
    assert_eq!(edit(&library("fn other() { 1 }"), &library("fn other() { 2 }")), Same::Interface);
    assert_eq!(edit(&library("fn other() {} use std::fs;"), &library("use std::fs; fn other() {}")), Same::Interface);
    let library = |names: &str| format!("pub use dep::*; pub mod m {{ pub use std::fs; use dep::*; {names} }}");
    assert_eq!(edit(&library(""), &library("fn other() {}")), Same::Interface);
    let library = |names: &str| format!("pub use m::*; mod m {{ pub use dep::*; }} {names}");
    assert_eq!(edit(&library(""), &library("fn other() {}")), Same::Nothing, "one star after another");
    let library = |names: &str| {
        format!(
            "mod m {{ pub(crate) use dep::*; {names} }} pub mod n {{ use super::m::*; pub fn f<T>() {{ other() }} }}"
        )
    };
    assert_eq!(edit(&library(""), &library("fn other() {}")), Same::Nothing, "from others of the same crate");
    // Here we know what the star brings.
    let library = |names: &str| format!("pub use m::*; mod m {{ pub fn f() {{}} }} {names}");
    assert_eq!(edit(&library(""), &library("fn other() {}")), Same::Interface);
    assert_eq!(edit(&library(""), &library("fn f() {}")), Same::Nothing);
}

#[test]
fn others_use_what_this_crate_was_linked_with() {
    let body = |body: &str| format!("pub fn f() {{ {body} }}");
    assert_eq!(edit(&body("1"), &body("linked::f()")), Same::Nothing);
    assert_eq!(edit(&body("cfg_if::f()"), &body("linked::f()")), Same::Nothing);
    assert_eq!(edit(&body("linked::f()"), &body("linked::g()")), Same::Interface);
    let digests =
        |body: &str| digests(&[("src/lib.rs", "mod b;"), ("src/b.rs", &format!("fn g() {{ {body} }}"))], &LIBRARY);
    assert_eq!(compare(&digests("1"), &digests("linked::f()")), Same::Nothing);
    assert_eq!(edit(&body("1"), &body("other::f()")), Same::Interface);
    assert_eq!(edit(&body("1"), &format!("use linked; {}", body("1"))), Same::Nothing);
    assert_eq!(edit(&body("1"), &body("make!(linked::f())")), Same::Nothing);
}

#[test]
fn any_method_of_a_trait_can_be_the_one_that_others_need() {
    let library = |import: &str| {
        format!(
            "{import} pub fn f<T>(a: T) {{ a.size() }} \
             mod m {{ pub trait Named {{ fn other(&self); fn size(&self); }} }}"
        )
    };
    assert_eq!(edit(&library(""), &library("use crate::m::Named as _;")), Same::Nothing);
    check(Same::Nothing, &["mod m { pub trait Named { fn size(a: [u8; 1]); } } pub fn f<A>(a: A) { a.size() }"]);
}

#[test]
fn a_crate_can_be_called_like_a_module() {
    let library = |import: &str| format!("mod dep {{ pub struct Size; }} {import} pub fn f<T>(a: T) {{ a.size() }}");
    assert_eq!(edit(&library(""), &library("use ::dep::Size as _;")), Same::Nothing);
    assert_eq!(edit(&library(""), &library("use dep::Size as _;")), Same::Interface);
}
