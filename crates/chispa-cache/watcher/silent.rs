//! What goes into something written in C and the compiler does not write down. It only names the headers.
//!
//! Both sides use this. A script can take away what it compiles before anybody else sees it, so our library looks at
//! each source when its compiler starts. The headers, whose names nobody knows before, are for the other side
//! (`src/script/programs/c.rs`).

use core::ffi::CStr;

const FILES: &CStr = c"compiles C that brings in files in a way that nobody writes down";
const TIME: &CStr = c"compiles C that asks for the time";

/// What a script does if it compiles a text that has more in it than itself and its headers. Nothing if there is no
/// more.
pub(crate) fn silent(text: &[u8]) -> Option<&'static CStr> {
    let is_at = |at: usize, word: &[u8]| text[at..].starts_with(word);
    // The assembler does not mind capitals.
    let is_like =
        |at: usize, word: &[u8]| text.get(at..at + word.len()).is_some_and(|it| it.eq_ignore_ascii_case(word));
    // In assembly this one comes before a name. In C it is the end of many names of files.
    let is_named = |at: usize| text.get(at + b".include".len()).is_some_and(|it| b" \t\"\\".contains(it));
    text.iter().enumerate().find_map(|(at, it)| match it {
        b'i' | b'I' if is_like(at, b"incbin") => Some(FILES),
        b'.' if is_like(at, b".include") && is_named(at) => Some(FILES),
        b'#' if text[at + 1..].trim_ascii_start().starts_with(b"embed") => Some(FILES),
        b'_' if is_at(at, b"__has_embed") || (is_at(at, HAS_INCLUDE) && asks_elsewhere(text, at)) => Some(FILES),
        b'_' if [&b"__DATE__"[..], b"__TIMESTAMP__", b"__TIME__"].iter().any(|it| is_at(at, it)) => Some(TIME),
        _ => None,
    })
}

/// How a source asks whether there is a header.
const HAS_INCLUDE: &[u8] = b"__has_include";

/// Whether that is a question about a header that can be outside of the folders where the compiler looks. What is in
/// those counts, but nobody writes down what a source only asks for.
fn asks_elsewhere(text: &[u8], at: usize) -> bool {
    // For compilers that cannot answer, many write an answer themselves.
    let is_defined_here = text[..at].trim_ascii_end().ends_with(b"define");
    let after = &text[at + HAS_INCLUDE.len()..];
    let after = after.strip_prefix(b"_next").unwrap_or(after).trim_ascii_start();
    let Some(asked) = after.strip_prefix(b"(").filter(|_| !is_defined_here) else { return false };
    let is_plain = match asked.trim_ascii_start() {
        [b'"' | b'<', name @ ..] => {
            let name = name.split(|it| b"\">\n".contains(it)).next().unwrap_or_default();
            !name.starts_with(b"/") && !name.windows(2).any(|it| it == b"..")
        }
        _ => false,
    };
    !is_plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_compiler_does_not_write_down_is_found() {
        for (text, what) in [
            ("__asm__(\".incbin \\\"a\\\"\");", FILES),
            ("  .include \"a\"\n", FILES),
            ("  .INCBIN \"a\"\n", FILES),
            ("  .Include \"a\"\n", FILES),
            ("__asm__(\".include \\\"a\\\"\");", FILES),
            ("int a[] = {\n#  embed <a>\n};", FILES),
            ("#embed \"a\"", FILES),
            ("#if __has_embed(<a>)", FILES),
            ("#if __has_include(\"/usr/local/include/a.h\")", FILES),
            ("#elif __has_include_next ( <../a.h> )", FILES),
            // Nobody knows which file that is.
            ("#define HAS(it) __has_include(it)", FILES),
            ("puts(__DATE__);", TIME),
            ("puts(__TIME__);", TIME),
            ("puts(__TIMESTAMP__", TIME),
        ] {
            assert_eq!(silent(text.as_bytes()), Some(what), "{text}");
        }
        for text in [
            "",
            "#",
            "_",
            ".include",
            "/* embedded in x.included */",
            "#include \"embed.h\"\n#define embed 1\n",
            "#if defined(__has_include) && __has_include(<sys/a.h>) || __has_include( \"a.h\" )",
            "#ifndef __has_include\n#define __has_include(it) 0\n#endif",
        ] {
            assert_eq!(silent(text.as_bytes()), None, "{text}");
        }
    }
}
