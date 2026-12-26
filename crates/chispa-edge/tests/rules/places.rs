//! What stays where it was.

use super::*;

/// Whether everything that rustc compiles of a library of one file is still in the same place.
fn stays(before: &str, after: &str) -> bool {
    let digests = |text| digests(&[("src/lib.rs", text)], &LIBRARY);
    let (before, after) = (digests(before), digests(after));
    compare(&before, &after);
    before.placed == after.placed
}

#[test]
fn what_is_after_the_code_moves_nothing() {
    let code = "pub fn f() -> u8 {\n    1\n}";
    let test = "\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn f() {}\n}";
    for end in ["\n", " // A comment.", "\n// A comment.\n\n// Another.", test, &format!("{test}\n{test}")] {
        assert!(stays(code, &format!("{code}{end}")), "{end}");
    }
    assert!(!stays(code, &format!("{code}\nfn g() {{}}")));
    assert!(!stays(code, &code.replace('1', "2")));
}

#[test]
fn a_comment_at_the_end_of_a_line_moves_nothing() {
    assert!(stays("pub fn f() {\n    g();\n    h()\n}", "pub fn f() { // One.\n    g(); /* Two. */\n    h() // é\n}"));
}

#[test]
fn documentation_with_as_many_lines_moves_nothing() {
    for documentation in ["/// 1\n/// 2", "//! 1\n//! 2", "/** 1\n 2 */", "/*! 1\n 2 */", "#[doc = \"1\"]\n/// 2"] {
        let text = format!("{documentation}\nstruct S {{\n    /// 1\n    a: u8,\n}}");
        let longer = text.replace('1', "Something longer, with an é.").replace('2', "");
        assert!(stays(&text, &longer), "{documentation}");
    }
}

#[test]
fn documentation_with_code_is_a_test_and_counts() {
    for documentation in [
        "/// Like this:\n/// ```\n/// g(1);\n/// ```",
        "/// Like this:\n///\n///     g(1);",
        "/// Like this:\n///\n///\tg(1);",
        "/**\n * Like this:\n *\n * ~~~\n * g(1);\n * ~~~\n */",
        "#[doc = \"Like this:\\n\\n```\\ng(1);\\n```\"]",
    ] {
        for text in [format!("{documentation}\nfn f() {{}}"), format!("struct S {{\n{documentation}\na: u8 }}")] {
            assert_eq!(edit(&text, &text.replace('1', "2")), Same::Code, "{text}");
            assert!(!stays(&text, &text.replace('1', "2")), "{text}");
            assert!(!stays(&text, &text.replace("Like", "Not")), "it may be what makes it a test: {text}");
        }
    }
    let text = "//! ```\n//! f(1);\n//! ```\n\n/// One.\nfn f() {}\n\n/// ```\n/// f(1);\n/// ```\nfn g() {}\n";
    assert!(!stays(text, &text.replacen('1', "2", 1)));
    assert!(stays(text, &text.replace("One.", "Two.")), "the others are only text");
}

#[test]
fn nobody_tests_the_documentation_of_a_test() {
    let text = "#[cfg(test)]\nmod tests {\n    /// ```\n    /// f(1);\n    /// ```\n    fn f() {}\n}";
    assert!(stays(text, &text.replace('1', "2")));
    let tests = Compile { is_test: true, ..LIBRARY };
    let placed = |text: &str| digests(&[("src/lib.rs", text)], &tests).placed;
    assert_eq!(placed(text), placed(&text.replace('1', "2")), "whoever tests the documentation compiles it again");
}

#[test]
fn a_new_line_moves_what_is_after_it() {
    for (before, after) in [
        ("fn f() {}", "// A comment.\nfn f() {}"),
        ("fn f() {}", " fn f() {}"),
        ("fn f() {}", "fn f() {\n}"),
        ("fn f() { g(1, 2) }", "fn f() { g(1, /* A comment. */ 2) }"),
        ("/// One.\nfn f() {}", "/// One.\n///\n/// Two.\nfn f() {}"),
        ("#[cfg(test)]\nmod tests {}\nfn f() {}", "#[cfg(test)]\nmod tests {\n}\nfn f() {}"),
    ] {
        assert_eq!(edit(before, after), Same::Code, "{after}");
        assert!(!stays(before, after), "{after}");
    }
}

#[test]
fn people_count_letters_and_debuggers_count_bytes() {
    let text = |comment: &str| format!("fn f() {{\n    /* é {comment} */ g()\n}}");
    assert!(stays(&text("ab"), &text("cd")));
    assert!(!stays(&text("ab"), &text("é")), "it has the same bytes and not the same letters");
    assert!(!stays(&text("ab"), &text("éb")), "it has the same letters and not the same bytes");
}

#[test]
fn a_test_has_places_when_it_is_compiled() {
    let tests = Compile { is_test: true, ..LIBRARY };
    let placed = |text: &str| digests(&[("src/lib.rs", text)], &tests).placed;
    let text = "#[cfg(test)]\nmod tests {\n    fn f() {}\n}";
    assert_eq!(placed(text), placed(&format!("{text} // A comment.")));
    assert_ne!(placed(text), placed(&text.replace("    fn", "    // A comment.\n    fn")));
}

/// Only the compiler runs macros. It says that one has failed, and not in which line.
#[test]
fn nobody_hears_where_something_is_in_a_crate_with_macros() {
    let macros = Compile { has_macros: true, ..LIBRARY };
    let placed = |text: &str| digests(&[("src/lib.rs", text), ("src/page.md", "A page.")], &macros).placed;
    let text = "/// It writes one.\n#[proc_macro]\npub fn one(_: TokenStream) -> TokenStream {\n    write(1)\n}\n";
    let test = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn it_writes() {}\n}\n\n";
    let edited = |from: &str, to: &str| placed(&text.replacen(from, to, 1));
    assert_eq!(placed(text), edited("    write", "    // A comment.\n    write"));
    assert_eq!(placed(text), edited("///", &format!("{test}///")));
    assert_eq!(placed(text), edited("It writes one.", "Two lines.\n/// This is the other one."));
    assert_ne!(placed(text), edited("/// It writes one.\n", ""), "the compiler may ask for documentation");
    assert_ne!(placed(text), edited("(1)", "(2)"));
    for tells in ["line!()", "dbg!(1)", "Location::caller()", "Span::def_site()"] {
        let [here, below] = ["", "\n"].map(|line| edited("    write(1)", &format!("{line}    write({tells})")));
        assert_ne!(here, below, "{tells}");
    }
    let other = |text: &str| digests(&[("src/lib.rs", "mod b;"), ("src/b.rs", text)], &macros).placed;
    assert_ne!(other("fn g() { dbg!(1) }"), other("\nfn g() { dbg!(1) }"), "it can be in any file");
    let [here, below] = [text.to_owned(), format!("\n{text}")]
        .map(|text| digests(&[("src/lib.rs", &text)], &Compile { is_test: true, ..macros }).placed);
    assert_ne!(here, below, "a test says the line in which it fails");
}

/// The name of the test of an example has the number of its line.
#[test]
fn whoever_tests_the_examples_of_a_macro_hears_where_they_are() {
    let macros = Compile { has_macros: true, ..LIBRARY };
    let placed = |text: &str| digests(&[("src/lib.rs", text), ("src/page.md", "A page.")], &macros).placed;
    let example = "/// ```\n/// one!();\n/// ```\n";
    for text in [
        "#![doc = include_str!(\"page.md\")]",
        "#[cfg_attr(docsrs, doc = \"\\tone!();\")]\nfn one() {}",
        &format!("{example}#[proc_macro]\npub fn one(_: TokenStream) -> TokenStream {{}}"),
        &format!("#[derive(Builder)]\nstruct Options {{\n{example}    it: u8,\n}}"),
        &format!("when! {{\n{example}fn one() {{}}\n}}"),
    ] {
        assert_eq!(placed(text), placed(&format!("{text}\n// A comment.")), "{text}");
        assert_ne!(placed(text), placed(&format!("// A comment.\n{text}")), "{text}");
    }
    let text = "fn one(text: &str) -> TokenStream {\n    let doc = text;\n    quote! { #[doc = #doc] fn one() {} }\n}";
    assert_eq!(placed(text), placed(&format!("// A comment.\n{text}")), "it writes what others test");
}

#[test]
fn what_counts_as_it_is_written_has_no_places() {
    let text = "fn f() { line!() }";
    assert!(!stays(text, &format!("{text} // A comment.")));
    let with = |page: &str| {
        digests(&[("src/lib.rs", "#![doc = include_str!(\"page.md\")]"), ("src/page.md", page)], &LIBRARY).placed
    };
    assert_ne!(with("One."), with("Two."));
}
