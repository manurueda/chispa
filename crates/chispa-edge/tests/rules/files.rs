//! Crates of several files.

use super::*;

/// Changes `1` to `2` in one of the files.
fn change(files: &[(&str, &str)], name: &str) -> Same {
    let text = files.iter().find(|(it, _)| *it == name).unwrap().1.replace('1', "2");
    let after: Vec<_> =
        files.iter().map(|(it, before)| (*it, if *it == name { text.as_str() } else { *before })).collect();
    assert_ne!(files, after);
    compare(&digests(files, &LIBRARY), &digests(&after, &LIBRARY))
}

#[test]
fn a_name_counts_in_any_file() {
    let helper = ("src/b.rs", "pub(crate) fn helper(a: [u8; 1]) {}");
    assert_eq!(change(&[("src/lib.rs", "mod b; pub fn f<T>() { b::helper() }"), helper], "src/b.rs"), Same::Nothing);
    assert_eq!(change(&[("src/lib.rs", "mod b; pub fn f() { b::helper() }"), helper], "src/b.rs"), Same::Interface);
}

#[test]
fn a_file_counts_if_it_calls_a_macro_that_writes_for_others() {
    let library = "macro_rules! make { ($a:expr) => { impl A for [(); $a] {} } } mod a; mod b;";
    let files = |a, b| [("src/lib.rs", library), ("src/a.rs", a), ("src/b.rs", b)];
    let calls = "fn f() { make!(0) }";
    for own in ["fn f() { make!(1) }", "fn f() { make!(0) } fn g() { 1 }", "fn f() { make!(0) } fn g(a: [u8; 1]) {}"] {
        assert_eq!(change(&files(own, ""), "src/a.rs"), Same::Nothing, "{own}");
    }
    assert_eq!(change(&files("fn f() { make!(0) } // 1", ""), "src/a.rs"), Same::Code);
    // Nobody mentions what is in the other file, but what the macro writes could.
    for other in ["fn g(a: [u8; 1]) {}", "fn g<T>() { 1 }", "struct S([u8; 1]);", "const C: u8 = 1;"] {
        assert_eq!(change(&files(calls, other), "src/b.rs"), Same::Nothing, "{other}");
        assert_eq!(change(&files("make!(0);", other), "src/b.rs"), Same::Interface, "{other}");
    }
    for other in ["fn g() { 1 }", "pub fn g() { other!(1) }", "impl S { fn g(&self) { 1 } }"] {
        assert_eq!(change(&files(calls, other), "src/b.rs"), Same::Interface, "{other}");
    }
    let starts =
        compare(&digests(&files("", "fn g() {}"), &LIBRARY), &digests(&files("", "fn g() { make!(0) }"), &LIBRARY));
    assert_eq!(starts, Same::Nothing);
}

#[test]
fn what_is_public_in_a_file_depends_on_who_declares_it() {
    let public = ("src/a.rs", "pub fn f(a: [u8; 1]) {}");
    assert_eq!(change(&[("src/lib.rs", "pub mod a;"), public], "src/a.rs"), Same::Nothing);
    assert_eq!(change(&[("src/lib.rs", "mod a;"), public], "src/a.rs"), Same::Interface);
    assert_eq!(change(&[("src/lib.rs", "mod a; pub use a::*;"), public], "src/a.rs"), Same::Nothing);
}

#[test]
fn the_attributes_of_a_module_count_for_what_is_in_it() {
    let files = |condition: &str| {
        [("src/lib.rs", format!("#[cfg({condition})] mod a;")), ("src/a.rs", "impl T for u8 {}".into())]
    };
    let digests =
        |condition| digests(&files(condition).each_ref().map(|(name, text)| (*name, text.as_str())), &LIBRARY);
    assert_eq!(compare(&digests("unix"), &digests("windows")), Same::Nothing);
}

#[test]
fn a_file_that_is_not_a_module_counts_as_it_is() {
    let library = "pub fn f() { include_str!(\"words.txt\"); }";
    assert_eq!(change(&[("src/lib.rs", library), ("src/words.txt", "word 1")], "src/words.txt"), Same::Nothing);
    let library = "pub fn f() { include!(concat!(env!(\"OUT_DIR\"), \"/code.rs\")) }";
    assert_eq!(change(&[("src/lib.rs", library), ("out/code.rs", "// 1\nfn g() {}")], "out/code.rs"), Same::Nothing);
}

#[test]
fn code_that_is_included_mentions_what_others_need() {
    let library = "pub fn f() {} include!(\"code.rs\"); fn helper(a: [u8; 1]) {}";
    let change = |code: &str| change(&[("src/lib.rs", library), ("src/code.rs", code)], "src/lib.rs");
    assert_eq!(change("pub fn g<T>() { helper(0) }"), Same::Nothing);
    assert_eq!(change("[helper]"), Same::Nothing);
    assert_eq!(change("format!(\"{helper}\")"), Same::Nothing);
    assert_eq!(change("pub fn g() { helper(0) }"), Same::Interface);
    assert_eq!(change("mod x { pub fn g<T>() { helper(0) } } mod y {}"), Same::Nothing);
    assert_eq!(change("mod x {} mod y { pub fn g<T>() { helper(0) } }"), Same::Nothing);
    let library = "pub mod m { include!(\"code.rs\"); fn helper(a: [u8; 1]) {} }";
    let files = [("src/lib.rs", library), ("src/code.rs", "pub fn g<T>() { helper(0) }")];
    assert_eq!(self::change(&files, "src/lib.rs"), Same::Nothing);
}

#[test]
fn code_that_is_included_and_that_we_cannot_read_can_mention_anything() {
    let change = |name: &str, contents: &str| {
        let library = format!("pub fn f() {{}} include!(\"{name}\"); fn helper(a: [u8; 1]) {{}}");
        change(&[("src/lib.rs", &library), (&format!("src/{name}"), contents)], "src/lib.rs")
    };
    // From a Rust that is newer than we are.
    assert_eq!(change("code.rs", "pub fn g<T>() { helper(0) ~~ 1 }"), Same::Nothing);
    assert_eq!(change("table.in", &format!("[{}]", "helper(0), ".repeat(200_000))), Same::Nothing);
    assert_eq!(change("table.in", &format!("{}helper(0){}", "[".repeat(20_000), "]".repeat(20_000))), Same::Nothing);
    assert_eq!(change("page.html", "<p>What the program shows</p>"), Same::Interface);
}

#[test]
fn code_that_is_included_uses_the_traits_of_whoever_includes_it() {
    let digests = |import: &str| {
        let library = format!("{import} include!(\"code.rs\");");
        digests(&[("src/lib.rs", &library), ("src/code.rs", "pub fn f<T>(a: T) { a.size() }")], &LIBRARY)
    };
    assert_eq!(compare(&digests(""), &digests("use dep::Size;")), Same::Nothing);
}

#[test]
fn two_modules_can_have_the_same_name() {
    let digests = |import: &str| {
        let library = format!(
            "mod a {{ {import} }} use a as b; mod x; \
             pub mod m {{ use super::b::*; pub fn f<T>(a: T) {{ a.size() }} }}"
        );
        digests(&[("src/lib.rs", &library), ("src/x.rs", "make! { mod b; }"), ("src/x/b.rs", "")], &LIBRARY)
    };
    assert_eq!(compare(&digests(""), &digests("pub(crate) use dep::Size;")), Same::Nothing);
}

#[test]
fn a_module_that_the_program_carries_as_text_counts_as_it_is() {
    let comment = |asks: &str| {
        let library = format!("mod a; mod b; const TEXT: &str = {asks};");
        change(&[("src/lib.rs", &library), ("src/a.rs", "// 1"), ("src/b.rs", "")], "src/a.rs")
    };
    assert_eq!(comment("\"a.rs\""), Same::Code);
    assert_eq!(comment("include_str!(\"b.rs\")"), Same::Code);
    assert_eq!(comment("include_str!(\"a.rs\")"), Same::Nothing);
    assert_eq!(comment("include_str!(\"../src/a.rs\")"), Same::Nothing);
    assert_eq!(comment("include_bytes!(concat!(env!(\"DIR\"), \"/src/a.rs\"))"), Same::Nothing);
    assert_eq!(comment("include_str!(concat!(\"a\", \".rs\"))"), Same::Nothing);
    assert_eq!(comment("include_str!(env!(\"FILE\"))"), Same::Nothing);
    assert_eq!(comment("include_str!($file)"), Same::Nothing);
}

#[test]
fn a_module_that_rustc_did_not_read_can_be_there_next_time() {
    let library = "pub fn f() {}";
    let with = |condition: &str| format!("{library} #[cfg({condition})] mod more;");
    assert_eq!(edit(library, &with("feature = \"more\"")), Same::Nothing);
    assert_eq!(edit(&with("feature = \"more\""), &with("unix")), Same::Nothing);
    let library = with("feature = \"more\"");
    assert_eq!(edit(&library, &format!("{library} #[cfg(feature = \"another\")] mod another;")), Same::Nothing);
}

#[test]
fn the_order_of_the_files_is_not_important() {
    let library = "mod a; mod b; pub fn f() { include_str!(\"c.txt\"); include_str!(\"d.txt\"); }";
    let files = [("lib.rs", library), ("a.rs", "pub fn f() {}"), ("b.rs", ""), ("c.txt", "One."), ("d.txt", "Two.")];
    let turned = [files[0], files[4], files[3], files[2], files[1]];
    assert_eq!(compare(&digests(&files, &LIBRARY), &digests(&turned, &LIBRARY)), Same::Code);
}

#[test]
fn the_first_file_is_the_crate() {
    for text in ["pub fn f() {}", "pub fn f() { line!() }"] {
        let files = [("a.rs", text), ("b.rs", text)];
        let turned = [files[1], files[0]];
        assert_eq!(compare(&digests(&files, &LIBRARY), &digests(&turned, &LIBRARY)), Same::Nothing);
    }
}

#[test]
fn a_summary_travels_as_text() {
    let summary = Summary::of(b"use a::b; pub fn f<T>() { b(\"c\") }");
    let text = serde_json::to_string(&summary).unwrap();
    assert_eq!(serde_json::from_str::<Summary>(&text).unwrap(), summary);
}

#[test]
fn a_star_can_be_the_whole_path() {
    assert_eq!(edit("pub use *;", "pub use *; fn f() {}"), Same::Nothing);
}

#[test]
fn a_file_can_be_as_deep_as_it_wants() {
    let deep = format!("fn f() {{ {}1{} }}", "(".repeat(5000), ")".repeat(5000));
    assert_eq!(edit(&deep, &deep), Same::Code);
}

#[test]
fn a_file_can_start_with_a_line_for_the_system() {
    let text = "#!/usr/bin/env cargo\n//! One.\nfn f() {}";
    assert_eq!(edit(text, &text.replace("One", "Two")), Same::Code);
}

#[test]
fn a_file_that_is_not_text_is_data() {
    let summaries = [&b"const A: &[u8] = include_bytes!(\"a.bin\");"[..], &[0xff, 1], &[0xff, 2]].map(Summary::of);
    let digests = |data| {
        let files =
            [File { name: "lib.rs", summary: &summaries[0] }, File { name: "a.bin", summary: &summaries[data] }];
        edge(&files, &LIBRARY).unwrap()
    };
    assert_eq!(compare(&digests(1), &digests(2)), Same::Nothing);
}

/// The file with the change is not the first one, and what makes it count is not in the first one either.
#[test]
fn what_makes_something_count_can_be_in_another_file() {
    let define = "macro_rules! m { () => { 0 } }";
    let pass = format!("macro_rules! when {{ ($($it:item)*) => {{ $($it)* }} }} when! {{ {define} }}");
    for (library, other) in [
        ("mod b; pub fn f() { 1 }", format!("#[other::changed] {define}")),
        (format!("{pass} mod b; pub fn f() {{ 1 }}").as_str(), "use other::when;".into()),
        ("make! { mod b; }", "pub fn f(a: [u8; 1]) {}".into()),
        ("macro_rules! make { ($a:expr) => { impl A for [(); $a] {} } } mod b;", "fn f() { make!(1) }".into()),
    ] {
        let files = [("src/lib.rs", library), ("src/b.rs", other.as_str())];
        let name = files.iter().find(|(_, text)| text.contains('1')).unwrap().0;
        assert_eq!(change(&files, name), Same::Nothing, "{files:?}");
    }
    let library = [("src/lib.rs", "mod a; mod b;"), ("src/a.rs", "// 1"), ("src/b.rs", "f!(include_str!(\"a.rs\"));")];
    assert_eq!(change(&library, "src/a.rs"), Same::Nothing, "the program carries it as text");
}

#[test]
fn a_trait_can_be_for_a_macro_of_another_file() {
    let digests = |import: &str| {
        let library = format!("#[macro_use] mod b; {import} pub fn f<T>(a: T) {{ m!(a) }}");
        let files = [("src/lib.rs", library.as_str()), ("src/b.rs", "macro_rules! m { ($a:expr) => { $a.size() } }")];
        digests(&files, &LIBRARY)
    };
    assert_eq!(compare(&digests(""), &digests("use dep::Size;")), Same::Nothing);
}

#[test]
fn a_test_can_carry_a_module_as_text() {
    let library = "mod a; #[cfg(test)] mod tests { const TEXT: &str = include_str!(\"a.rs\"); }";
    let code = |comment: &str, is_test: bool| {
        let files = [("src/lib.rs", library), ("src/a.rs", comment)];
        digests(&files, &Compile { is_test, ..LIBRARY }).code
    };
    assert_ne!(code("// 1", true), code("// 2", true));
    assert_eq!(code("// 1", false), code("// 2", false));
}

#[test]
fn a_macro_of_another_file_can_declare_modules() {
    let parts = "macro_rules! parts { () => { mod a; pub mod b; } }";
    let library = |lib: &'static str, a: &'static str| {
        [("src/lib.rs", lib), ("src/parts.rs", parts), ("src/a.rs", a), ("src/b.rs", "pub fn g() { crate::a::f() }")]
    };
    let calls = "#[macro_use] mod parts; parts!();";
    assert_eq!(change(&library(calls, "pub fn f() { 1 }"), "src/a.rs"), Same::Interface);
    assert_eq!(change(&library(calls, "pub fn f() {} // 1"), "src/a.rs"), Same::Code);
    assert_eq!(change(&library(calls, "pub fn f(a: [u8; 1]) {}"), "src/a.rs"), Same::Nothing);
    // It is in another folder, or the macro receives something.
    for calls in ["#[macro_use] mod parts; mod inside { parts!(); }", "#[macro_use] mod parts; parts!(0);"] {
        assert_eq!(change(&library(calls, "pub fn f() { 1 }"), "src/a.rs"), Same::Nothing);
    }
}
