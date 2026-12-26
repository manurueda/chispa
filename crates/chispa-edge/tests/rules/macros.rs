//! Macros that receive the definition of another one, or call one by a name that they receive.

use super::*;

/// Several ways to pass what somebody writes, as it is.
const PASS: [&str; 7] = [
    "macro_rules! when { ($($it:item)*) => { $(#[cfg(unix)] $it)* } }",
    "macro_rules! when { ($it:item) => { #[macro_export] $it } }",
    "macro_rules! when { ($($it:tt)*) => { $($it)* }; }",
    "macro_rules! when { ({ $($it:tt)+ }) => { $($it)+ }; ($a:expr; $($b:item)*) => { $($b)* } } use dep::*;",
    "macro_rules! when { ($($it:tt)*) => { $crate::with! { $($it)* } } } \
     macro_rules! with { ($($it:tt)*) => { cfg_if::cfg_if! { if #[cfg(unix)] { $($it)* } } } } use std::fmt::*;",
    "macro_rules! when { ($($it:item)*) => { with! { #![unix] $($it)* } } } \
     macro_rules! with { (#![$a:meta] $($it:item)*) => { $(#[cfg($a)] $it)* } }",
    "pass! { macro_rules! when { ($($it:item)*) => { $($it)* } } } macro_rules! pass { ($($it:tt)*) => { $($it)* } }",
];

/// And some that could write something else.
const REWRITE: [&str; 19] = [
    "",
    "use other::when;",
    "macro_rules! when { ($($it:item)*) => { $($it)* } } mod a { use other::when; }",
    "macro_rules! when { ($($it:item)*) => { $($it)* } } mod a { use other::changed as when; }",
    "macro_rules! when { ($($it:item)*) => { $($it)* } } mod a { use linked::*; }",
    "macro_rules! when { ($($it:item)*) => { $($it)* } } #[macro_use] extern crate linked;",
    "macro_rules! when { ($($it:item)*) => { $($it)* } } #[cfg_attr(unix, macro_use)] extern crate linked;",
    "macro_rules! when { ($($it:item)*) => { other! { $($it)* } } }",
    "macro_rules! when { ($($it:item)*) => { other::pass! { $($it)* } } } \
     macro_rules! pass { ($($it:tt)*) => { $($it)* } }",
    "macro_rules! when { ($($it:item)*) => { $(#[other::changed] $it)* } }",
    "macro_rules! when { ($a:meta; $($it:item)*) => { $(#[$a] $it)* }; ($($it:tt)*) => { $($it)* } }",
    "macro_rules! when { ($a:path; $($it:item)*) => { $a! { $($it)* } }; ($($it:tt)*) => { $($it)* } }",
    "macro_rules! when { ($a:ident ! $b:ident { $($c:tt)* }) => { $a! make { $($c)* } } }",
    "macro_rules! when { ([$a:ident $($b:tt)*] $($c:tt)*) => { $a $($c)* }; ($($it:tt)*) => { $($it)* } }",
    "macro_rules! when { ($a:tt $b:tt $c:tt { $($d:tt)* }) => { $a $b $c { $($d)* } } }",
    "macro_rules! when { ($($a:tt)!* { $($b:tt)* }) => { $($a)!* { $($b)* } } }",
    "macro_rules! when { ($($a:tt $b:tt)*) => { $($a $b)* } }",
    "macro_rules! when { (macro_rules! $a:ident $($b:tt)*) => { macro_rules! $a $($b)* } }",
    "macro_rules! when { ($($it:tt)*) => { with! { $($it)* } } } \
     macro_rules! with { ($a:tt $($b:tt)*) => { $a $($b)* } }",
];

#[test]
fn a_macro_can_receive_another_one_and_pass_it() {
    for pass in PASS {
        check(Same::Interface, &[&format!("{pass} when! {{ macro_rules! m {{ () => {{ 0 }} }} }} pub fn f() {{ 1 }}")]);
    }
    let either = "if #[cfg(unix)] { macro_rules! m { () => { 0 } } } else { macro_rules! m { () => { 3 } } }";
    check(
        Same::Interface,
        &[
            &format!("cfg_if! {{ {either} }} pub fn f() {{ m!(1) }}"),
            &format!("cfg_if::cfg_if! {{ {either} }} pub fn f() {{ m!(1) }}"),
            &format!("#[macro_use] extern crate cfg_if; cfg_if! {{ {either} }} pub fn f() {{ m!(1) }}"),
            &format!("use cfg_if::cfg_if as when; when! {{ {either} }} pub fn f() {{ m!(1) }}"),
            "pub fn f() { cfg_if! { if #[cfg(unix)] { macro_rules! m { () => { 1 } } } } }",
        ],
    );
}

#[test]
fn a_macro_that_could_write_a_different_one_hides_nothing() {
    for rewrite in REWRITE {
        check(
            Same::Nothing,
            &[&format!("{rewrite} when! {{ macro_rules! m {{ () => {{ 0 }} }} }} pub fn f() {{ 1 }}")],
        );
    }
}

#[test]
fn a_macro_that_we_do_not_see_well_hides_nothing() {
    let define = "macro_rules! m { () => { 0 } }";
    for unclear in [
        "macro_rules! $a { () => { 0 } }",
        "macro_rules! m",
        "macro_rules m",
        "macro_rules m { () => { 0 } }",
        "macro_rules! m { () => { macro_rules! n { () => { 0 } } } }",
        &format!("other! {{ {define} }}"),
        &format!("mod a {{ other::when! {{ {define} }} }}"),
        &format!("#[other::changed] {define}"),
        &format!("mod z {{}} #[other::changed] {define}"),
        &format!("#[other::changed] mod a {{ {define} }}"),
        &format!("#[cfg_attr(unix, changed)] {define}"),
        &format!("#[other::written({define})] mod a {{}}"),
    ] {
        check(Same::Nothing, &[&format!("{} when! {{ {unclear} }} pub fn f() {{ 1 }}", PASS[2])]);
    }
    for call in [format!("when![ {define} ];"), format!("when!( {define} );")] {
        check(Same::Nothing, &[&format!("use other::when; {call} pub fn f() {{ 1 }}")]);
    }
    for unclear in [
        &format!("#[other::changed] {define}"),
        &format!("#[other::changed] mod a {{ {define} }}"),
        &format!("#[other::written({define})] mod a {{}}"),
        &format!("#[other::changed] cfg_if! {{ if #[cfg(unix)] {{ {define} }} }}"),
    ] {
        check(Same::Nothing, &[&format!("{unclear} pub fn f() {{ 1 }}")]);
    }
    for clear in [define, &format!("when! {{ {define} }}"), &format!("#[allow(unused)] mod a {{ {define} }}")] {
        check(Same::Interface, &[&format!("{} when! {{ {clear} }} pub fn f() {{ 1 }}", PASS[2])]);
    }
}

#[test]
fn a_macro_that_another_one_passes_can_write_something_for_others() {
    let writes = "impl A for [(); $a] {}";
    for pass in PASS {
        let make = format!("{pass} when! {{ macro_rules! make {{ ($a:expr) => {{ {writes} }} }} }}");
        check(Same::Interface, &[&format!("{make} make!(0); pub fn f() {{ 1 }}")]);
        check(
            Same::Nothing,
            &[
                &format!("{make} pub fn f() {{ make!(1) }}"),
                &format!("{make} make!(1);"),
                &format!("{make} use make as build; pub fn f() {{ build!(1) }}"),
                &format!("{make} macro_rules! m {{ ($a:expr) => {{ make!($a) }} }} pub fn f() {{ m!(1) }}"),
                &format!("{make} when! {{ macro_rules! m {{ ($a:expr) => {{ make!($a) }} }} }} pub fn f() {{ m!(1) }}"),
            ],
        );
    }
}

#[test]
fn what_a_macro_that_another_one_passes_mentions_is_where_it_is_called() {
    let called = "pub mod a { pub fn f<T>() { m!() } fn helper(a: [u8; 1]) {} }";
    for pass in PASS {
        let library = |body: &str| format!("{pass} when! {{ macro_rules! m {{ () => {{ {body} }} }} }} {called}");
        check(Same::Nothing, &[&library("helper()")]);
        check(Same::Interface, &[&library("other()")]);
        // A method can be of any trait that there is where somebody calls the macro.
        let define = format!("{pass} when! {{ macro_rules! m {{ ($a:expr) => {{ $a.size() }} }} }}");
        let library = |import: &str| format!("{define} pub mod a {{ {import} pub fn f<T>(a: T) {{ m!(a) }} }}");
        assert_eq!(edit(&library(""), &library("use dep::Size;")), Same::Nothing);
    }
}

#[test]
fn a_macro_can_call_one_by_the_name_that_it_receives() {
    let make = "macro_rules! make { ($a:expr) => { impl A for [(); $a] {} } }";
    let quiet = "macro_rules! make { ($a:expr) => { $a } }";
    for apply in [
        "macro_rules! apply { ($m:ident, $a:expr) => { $m!($a) } }",
        "macro_rules! apply { ($m:path, $a:expr) => { $m! { $a } } }",
        "macro_rules! apply { ($($m:ident)::*, $a:expr) => { $($m)::*![$a] } }",
        "macro_rules! apply { ($($m:ident)::+, $a:expr) => { $($m)::+![$a] } }",
        "macro_rules! apply { ($($m:ident)?, $a:expr) => { $($m)?!($a) } }",
        "macro_rules! apply { ($m:ident, $a:expr) => { then!($m, $a) } } \
         macro_rules! then { ($m:ident, $a:expr) => { $m!($a) } }",
        "macro_rules! apply { ($m:ident, $a:expr) => { then!(($m, $a)) } } \
         macro_rules! then { ($a:tt) => { last! $a } } macro_rules! last { ($m:ident, $a:expr) => { $m!($a) } }",
    ] {
        check(Same::Nothing, &[&format!("{apply} {make} pub fn f() {{ apply!(make, 1) }}")]);
        check(Same::Interface, &[&format!("{apply} {quiet} pub fn f() {{ apply!(make, 1) }}")]);
        check(Same::Interface, &[&format!("{apply} {make} pub fn f() {{ 1 }}")]);
    }
}

#[test]
fn the_word_that_defines_macros_is_not_a_definition() {
    let token = "macro_rules! T { [macro_rules] => { 0 }; [fn] => { 3 } }";
    check(
        Same::Interface,
        &[
            &format!("{token} pub fn f() {{ T![macro_rules]; 1 }}"),
            &format!("{token} pub fn f() {{ assert!(g(T![macro_rules]), 1) }}"),
            "pub fn f() { linked::T![macro_rules]; 1 }",
            "#[linked::watched] fn f(macro_rules: u8) {} pub fn g() { 1 }",
        ],
    );
    check(
        Same::Nothing,
        &[
            "#[linked::watched] fn f() { macro_rules! m { () => { 0 } } } pub fn g() { 1 }",
            "pub fn f() { linked::T![macro_rules m { () => { 0 } }]; 1 }",
            "pub fn f() { linked::T!([macro_rules] m { () => { 0 } }); 1 }",
            "pub fn f() { linked::T!((macro_rules) ! m); 1 }",
            "pub fn f() { linked::T!([macro_rules], macro_rules! m { () => { 0 } }); 1 }",
        ],
    );
}

#[test]
fn a_macro_can_receive_the_word_and_define_another_one() {
    for define in [
        "macro_rules! define { ($word:ident) => { $word! m { () => { 0 } } } }",
        "macro_rules! define { ($word:ident $name:ident) => { $word! $name { () => { 0 } } } }",
        "macro_rules! define { ($word:tt) => { then! { $word } } } \
         macro_rules! then { ($word:ident) => { $word! m { () => { 0 } } } }",
    ] {
        check(Same::Nothing, &[&format!("{define} define!(macro_rules); pub fn f() {{ 1 }}")]);
        check(Same::Interface, &[&format!("{define} pub fn f() {{ 1 }}")]);
    }
}

#[test]
fn we_see_what_a_macro_writes_if_it_is_always_the_same() {
    let parts = |body: &str| format!("macro_rules! parts {{ () => {{ {body} }} }} parts!();");
    let add = "macro_rules! add { ($a:expr) => { $a + helper() } }";
    check(Same::Interface, &[&format!("{} pub fn f() {{ add!(1) }}", parts(add))]);
    check(
        Same::Nothing,
        &[
            &parts("macro_rules! add { ($a:expr) => { $a + 1 } }"),
            &format!("{} pub fn f<T>() {{ add!(0) }} fn helper() -> [u8; 1] {{}}", parts(add)),
            &format!(
                "{} pub fn f() {{ make!(1) }}",
                parts("macro_rules! make { ($a:expr) => { impl A for [(); $a] {} } }")
            ),
            &format!("{} pub fn f() {{ 1 }}", parts("other! { macro_rules! add { () => { 0 } } }")),
            &format!("{} pub fn f() {{ 1 }}", parts("#[other::changed] macro_rules! add { () => { 0 } }")),
            &format!("{} pub fn f() {{ 1 }}", parts("macro_rules! add { () => { macro_rules! a { ($a:tt) => {} } } }")),
        ],
    );
    for rules in ["($a:tt) => { ADD }", "() => { ADD }; ($a:tt) => { ADD }"] {
        let parts = format!("macro_rules! parts {{ {} }}", rules.replace("ADD", add));
        check(Same::Nothing, &[&format!("{parts} pub fn f() {{ 1 }}")]);
    }
}
