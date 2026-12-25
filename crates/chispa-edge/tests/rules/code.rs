//! What rustc has to compile again.

use super::*;

#[test]
fn comments_and_spaces_are_not_code() {
    assert_eq!(edit("fn f() { g(1, 2) }", "// A comment.\nfn f()\n{\n    g(1, /* another */ 2)\n}\n"), Same::Code);
    assert_eq!(edit("fn f() { g(1, 2) }", "fn f() { g(1, 3) }"), Same::Interface);
}

#[test]
fn what_documentation_says_is_not_code() {
    check(
        Same::Code,
        &[
            "//! Page 1.\n",
            "/// Page 1.\nfn f() {}",
            "struct S {\n    /// Page 1.\n    a: u8,\n}",
            "#[doc = \"1\"] fn f() {}",
        ],
    );
    assert_eq!(edit("/// One.\nfn f() {}", "/// One.\n///\n/// Two.\nfn f() {}"), Same::Code);
}

#[test]
fn a_comment_that_rustc_does_not_accept_is_code() {
    // It has a letter that shows what follows in another order.
    assert_eq!(edit("fn f() {}", "fn f() {} // \u{202e} One."), Same::Interface);
    assert_eq!(edit("fn f() {}", "/// \u{2066}\nfn f() {}"), Same::Interface);
}

#[test]
fn an_attribute_can_have_a_text_that_is_not_documentation() {
    check(Same::Nothing, &["#[deprecated = \"1\"] pub fn f() {}", "#[link_section = \"1\"] static A: u8 = 0;"]);
    check(Same::Nothing, &["#[doc(alias = \"1\")] pub fn f() {}", "#[doc = concat!(\"1\")] pub fn f() {}"]);
}

#[test]
fn whether_there_is_documentation_is_code() {
    // Because of `missing_docs`.
    assert_eq!(edit("pub fn f() {}", "/// One.\npub fn f() {}"), Same::Interface);
    assert_eq!(edit("//! One.\npub fn f() {}", "//! One.\n/// Two.\npub fn f() {}"), Same::Interface);
}

#[test]
fn a_macro_can_read_documentation() {
    check(
        Same::Nothing,
        &[
            "#[derive(Parser)] struct S {\n    /// Page 1.\n    a: u8,\n}",
            "/// Page 1.\n#[command] pub fn f() {}",
            "#[cfg_attr(unix, command)]\n/// Page 1.\npub fn f() {}",
            "#[cfg_attr(not(test), command)]\n/// Page 1.\npub fn f() {}",
            "#[command] mod m {\n    /// Page 1.\n    fn f() {}\n}",
            "make! {\n    /// Page 1.\n    struct S;\n}",
            "#[macro_export] macro_rules! m { () => {\n    /// Page 1.\n    struct S;\n} }",
            "use other::Debug;\n/// Page 1.\n#[derive(Debug)] pub struct S;",
        ],
    );
    check(
        Same::Code,
        &[
            "/// Page 1.\n#[derive(Debug, Clone)] pub struct S;",
            "use std::fmt::Debug; use core::hash::Hash;\n/// Page 1.\n#[derive(Debug, Hash)] pub struct S;",
            "/// Page 1.\n#[must_use] pub fn f() -> u8 { 0 }",
            "/// Page 1.\n#[macro_export] macro_rules! m { () => {} }",
        ],
    );
}

#[test]
fn tests_are_not_code_unless_they_are_compiled() {
    let texts = [
        "#[cfg(test)] mod tests { fn f() { 1 } }",
        "#[cfg(all(test, unix))] fn f() { 1 }",
        "#[cfg(not(not(test)))] const A: u8 = 1;",
        "pub struct S { pub a: u8, #[cfg(test)] b: [u8; 1], c: u8 }",
        "pub enum E { A, #[cfg(test)] B = 1 }",
        "impl S { #[cfg(test)] pub fn f() { 1 } }",
        "impl S { #[inline] pub fn f() { #[cfg(test)] { 1 } } }",
        "pub trait T { #[cfg(test)] fn f() { 1 } }",
        "extern \"C\" { #[cfg(test)] fn f(a: [u8; 1]); }",
        "pub fn f<T>() { #[cfg(test)] let a = 1; #[cfg(test)] { 1 } #[cfg(test)] g!(1); #[cfg(test)] g(1); }",
        "pub fn f<T>() { match a { #[cfg(test)] 1 => {} _ => {} } S { #[cfg(test)] a: 1, ..b } }",
        "mod m { #![cfg(test)] pub fn f() { 1 } }",
        "#![cfg(test)] pub fn f() { 1 }",
        "#[cfg_attr(test, path = \"1.rs\")] pub struct S;",
        "#[cfg_attr(test, command)]\n/// Page 1.\npub struct S;",
    ];
    check(Same::Code, &texts[..13]);
    let tests = Compile { is_test: true, ..LIBRARY };
    for text in texts {
        let digests = |text: &str| digests(&[("src/lib.rs", text)], &tests);
        assert_eq!(compare(&digests(text), &digests(&text.replace('1', "2"))), Same::Nothing, "{text}");
    }
    let digests = |text: &str| digests(&[("src/lib.rs", text)], &tests);
    assert_eq!(compare(&digests(""), &digests("#[cfg(not(test))] fn f() {}")), Same::Code);
}

#[test]
fn a_whole_test_can_come_and_go() {
    assert_eq!(
        edit("pub fn f() {}", "pub fn f() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn f() {}\n}"),
        Same::Code
    );
    assert_eq!(edit("pub fn f() {}", "pub fn f() {} #[cfg(test)] mod tests;"), Same::Code);
    assert_eq!(edit("impl S { pub fn f() {} }", "#[cfg(test)] impl S {} impl S { pub fn f() {} }"), Same::Code);
    let calls = "pub fn f<T>() { Self::g() }";
    assert_eq!(
        edit(&format!("impl S {{ {calls} }}"), &format!("impl S {{ {calls} #[cfg(test)] fn g() {{}} }}")),
        Same::Code
    );
    assert_eq!(edit("impl S {}", "impl S { #[cfg(test)] fn f() { make!(macro_rules! a {}) } }"), Same::Code);
    for test in ["use linked;", "use linked::*;", "macro_rules! a { () => { macro_rules! b {} } }"] {
        let after = format!("pub fn f() {{ 1 }} #[cfg(test)] mod tests {{ {test} }}");
        assert_eq!(edit("pub fn f() { 1 }", &after), Same::Code, "{test}");
        assert_eq!(edit("pub fn f() { 2 }", &after), Same::Interface, "{test}");
        assert_eq!(edit("#![cfg(test)]", &format!("#![cfg(test)] {test}")), Same::Code, "{test}");
    }
    assert_eq!(edit("pub struct S { a: u8, b: u8 }", "pub struct S { a: u8, #[cfg(test)] c: u8, b: u8 }"), Same::Code);
    assert_eq!(edit("pub fn f() {}", "pub fn f() {}\n#[cfg(not(test))]\npub mod m {}"), Same::Nothing);
}

#[test]
fn a_condition_that_we_cannot_check_is_code() {
    check(Same::Nothing, &["#[cfg(unix)] pub const A: u8 = 1;", "#[cfg(any(test, unix))] pub const A: u8 = 1;"]);
}

#[test]
fn a_macro_receives_the_tests_that_are_in_its_code() {
    check(Same::Nothing, &["#[make] mod m { #[cfg(test)] fn f() { 1 } }"]);
}

#[test]
fn a_macro_can_write_the_spaces() {
    assert_eq!(edit("make!(a+b);", "make!(a + b);"), Same::Nothing);
    assert_eq!(edit("make! { <p>a b</p> }", "make! { <p>a  b</p> }"), Same::Nothing);
    assert_eq!(edit("make!(a + b);", "  make!(a + b); // One."), Same::Code);
}

#[test]
fn a_macro_can_read_where_each_line_starts() {
    let python = "python! {\n    if a:\n        b()\n        c()\n}";
    assert_eq!(edit(python, &python.replace("        c", "    c")), Same::Nothing);
    assert_eq!(edit(python, &python.replace("a:", "a: # One.").replace('#', "//")), Same::Code);
    assert_eq!(edit(python, &format!("// One.\n\n{}", python.replace("a:", "a:\n\n    // Two."))), Same::Code);
    let body = |python: &str| format!("#[make]\nfn f() {{\n    a();\n    {python}\n}}");
    assert_eq!(edit(&body("b!();"), &body("    b!();")), Same::Nothing);
}

#[test]
fn who_asks_for_the_line_gets_all_the_text() {
    for asks in ["line!()", "column!()", "std::line!()", "make!(line!())"] {
        let text = format!("fn f() {{ {asks} }}");
        assert_eq!(edit(&text, &format!("// A comment.\n{text}")), Same::Interface, "{asks}");
    }
    let renames = "pub use std::line as here; fn f() { here!() }";
    assert_eq!(edit(renames, &format!("// A comment.\n{renames}")), Same::Nothing);
    let makes = "#[macro_export] macro_rules! here { () => { line!() } }";
    assert_eq!(edit(makes, &format!("// A comment.\n{makes}")), Same::Nothing);
    let shows = "pub const HERE: u32 = line!();";
    assert_eq!(edit(shows, &format!("// A comment.\n{shows}")), Same::Nothing);
    // The macro writes it for others, also from inside of a private function.
    let passes = "macro_rules! make { ($a:expr) => { impl A for [(); $a] {} } } fn f() { make!(line!()) }";
    assert_eq!(edit(passes, &format!("// A comment.\n{passes}")), Same::Nothing);
    for quiet in ["use std::line;", "pub fn f() {}\n#[cfg(test)]\nmod tests { fn f() { line!() } }"] {
        assert_eq!(edit(quiet, &format!("// A comment.\n{quiet}")), Same::Code, "{quiet}");
    }
}
