//! Edits that somebody chose, and what each one leaves as it was.

use crate::sample::Same::{Code, Interface, Nothing, Placed};
use crate::sample::{Files, Same};

#[derive(Debug)]
pub struct Edit {
    pub leaves: Same,
    file: &'static str,
    before: &'static str,
    after: &'static str,
}

impl Edit {
    pub fn apply(&self, files: &Files) -> Files {
        let mut files = files.clone();
        let text = files.get_mut(self.file).unwrap();
        assert_eq!(text.matches(self.before).count(), 1, "{self:?}");
        *text = text.replace(self.before, self.after);
        files
    }
}

pub const fn edit(leaves: Same, file: &'static str, before: &'static str, after: &'static str) -> Edit {
    Edit { leaves, file, before, after }
}

pub const GENERIC: &[Edit] = &[
    edit(Code, "lib.rs", "fn helper", "// Twice and then some.\n\nfn helper"),
    edit(Placed, "lib.rs", "compile again for each type.", "need."),
    edit(Placed, "lib.rs", "    a ^ 5\n}", "    a ^ 5 // Odd.\n} /* Té. */"),
    edit(Code, "lib.rs", "fn helper", "#[cfg(test)]\nmod tests {\n    use super::*;\n}\n\nfn helper"),
    edit(Interface, "lib.rs", "a * 2;", "a * 3;"),
    edit(
        Interface,
        "lib.rs",
        "    a ^ 5\n}",
        "    mixed(a)\n}\n\nconst FIVE: u32 = 6;\n\nfn mixed(a: u32) -> u32 {\n    a ^ FIVE\n}",
    ),
    edit(Interface, "lib.rs", "\" many\"", "\" lots\""),
    edit(Interface, "lib.rs", "LIMIT: u32 = 8", "LIMIT: u32 = 80"),
    edit(Interface, "lib.rs", "len > usize::from(self.max)", "len >= usize::from(self.max)"),
    edit(Interface, "lib.rs", "let side = self.0;\n        side * side", "self.0 * 2"),
    edit(Nothing, "lib.rs", "STEP: u32 = 3", "STEP: u32 = 4"),
    edit(Nothing, "lib.rs", "hits: u8", "hits: u64"),
    edit(Nothing, "lib.rs", "padding(a: u8) -> u8", "padding(a: u16) -> u16"),
    edit(Nothing, "lib.rs", "a ^ 5", "dep::twice(a)"),
];

/// The other crate counts on the library for a copy of a function that takes the bytes of a text one by one, and
/// only this line needed it.
pub const LAST_USE: Edit = edit(Interface, "lib.rs", "word.trim_matches('.').to_lowercase()", "word.to_uppercase()");

pub const TYPES: &[Edit] = &[
    edit(Interface, "lib.rs", "u32::from(self.0), Ordering", "u32::from(self.0) * 2, Ordering"),
    edit(Interface, "lib.rs", "woof", "bark"),
    edit(Interface, "lib.rs", "Tag::Some(7)", "Tag::Some(8)"),
    edit(Interface, "lib.rs", "use std::fmt;", "use std::collections::HashMap;\nuse std::fmt;"),
    edit(
        Interface,
        "lib.rs",
        "secret: a + 1 };",
        "secret: a };\n    let hidden = Hidden { secret: hidden.secret + 2 };",
    ),
    edit(Placed, "lib.rs", "struct Token(u8);", "struct Token(u8); #[cfg(test)] impl Token {}"),
    edit(Placed, "lib.rs", "/// Who drops it compiles how to drop what it has.", "/// It is dropped."),
    edit(Code, "lib.rs", "impl Speak for Pair {", "impl Speak for Pair {\n    // There is only one.\n"),
    edit(
        Nothing,
        "lib.rs",
        "impl fmt::Display for Hidden",
        "impl Copy for Hidden {}\n\nimpl Clone for Hidden {\n    fn clone(&self) -> Self {\n        *self\n    }\n}\n\nimpl fmt::Display for Hidden",
    ),
    edit(Nothing, "lib.rs", "impl Drop for Token {\n    fn drop", "impl Token {\n    fn drop"),
    edit(Nothing, "lib.rs", "type Half = u16;", "type Half = u32;"),
    edit(Nothing, "lib.rs", "    None,\n    Some(u8),", "    Some(u8),\n    None,"),
];

pub const MODULES: &[Edit] = &[
    edit(Interface, "tools.rs", "let end = text.trim_end_matches(mark()).len();", "let end = text.len();"),
    edit(Interface, "lib.rs", "'!'", "'?'"),
    edit(
        Interface,
        "tools.rs",
        "        4\n",
        "        dozen() - 3\n    }\n\n    pub fn dozen() -> u8 {\n        12\n",
    ),
    edit(Interface, "macros.rs", "    0\n", "    1\n"),
    edit(Interface, "macros.rs", "        offset()\n", "        offset() + 1\n"),
    edit(Interface, "words/letters.rs", "'o', 'u'", "'o', 'y'"),
    edit(
        Placed,
        "words/letters.rs",
        "contains(it)\n}",
        "contains(it)\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n}",
    ),
    edit(Interface, "words.rs", "letters::count(word) > ", "letters::count(word) >= "),
    edit(Interface, "tools.rs", "mod locked {", "mod more {\n    pub struct Lock;\n}\n\nmod locked {"),
    edit(Nothing, "lib.rs", "Two = 2", "Two = 3"),
    edit(Nothing, "tools.rs", "TWO: usize = 2", "TWO: usize = 3"),
    edit(Nothing, "tools.rs", "pub use locked::Key;", "pub use locked::{Key, nobody};"),
    edit(Nothing, "tools.rs", "pub(crate) const TWO", "pub const TWO"),
    edit(Nothing, "tools.rs", "text.push(mark());", "text.push('.');"),
];

pub const VALUES: &[Edit] = &[
    edit(Interface, "lib.rs", "let one = 1;", "let one = 2;"),
    edit(Interface, "lib.rs", "    100\n", "    200\n"),
    edit(Interface, "lib.rs", "LIMIT: u8 = 9", "LIMIT: u8 = 3"),
    edit(Interface, "lib.rs", "    a / 2\n", "    a / 3\n"),
    edit(Interface, "lib.rs", "let extra = 7;", "let extra = 8;"),
    edit(Nothing, "lib.rs", "HALF: usize = 3", "HALF: usize = 4"),
    edit(Nothing, "lib.rs", "COUNT: usize = 2", "COUNT: usize = 1 + 1"),
    edit(Nothing, "lib.rs", "a * a", "a * a * 1"),
    edit(Nothing, "lib.rs", "LOW: u8 = 2", "LOW: u8 = 3"),
    edit(Nothing, "lib.rs", "FILL: u8 = 1", "FILL: u8 = 2"),
    edit(Nothing, "lib.rs", "RAW: u32 = 5", "RAW: u32 = 6"),
];

pub const OPAQUE: &[Edit] = &[
    edit(Interface, "lib.rs", "    3\n", "    4\n"),
    edit(Interface, "lib.rs", "a + b + extra", "a * b + extra"),
    edit(Interface, "lib.rs", ".to_lowercase()", ".to_lowercase() + \"!\""),
    edit(Interface, "lib.rs", "write_str(\"quiet\")", "write_str(\"silent\")"),
    edit(Interface, "lib.rs", ".or_insert(0) += 1", ".or_insert(0) += 2"),
    edit(Nothing, "lib.rs", "BONUS: u32 = 1", "BONUS: u32 = 2"),
    edit(Nothing, "lib.rs", "BASE: u8 = b'a'", "BASE: u8 = b'A'"),
    edit(Interface, "lib.rs", "it % 2 == 0", "it % 3 == 0"),
    edit(Nothing, "lib.rs", "b + stride()", "b + stride() + a"),
    edit(Nothing, "lib.rs", "it * 2 + 1", "it * 2 + 3"),
];

pub const IMPORTS: &[Edit] = &[
    edit(Interface, "lib.rs", "let b = local(a);", "let b = dep::twice(a);"),
    edit(Interface, "lib.rs", "a.wrapping_mul(7)", "a.wrapping_mul(8)"),
    edit(Interface, "lib.rs", "ONE: usize = 1", "ONE: usize = 2"),
    edit(Interface, "lib.rs", "let two = 2;", "let two = 3;"),
    edit(Interface, "other.rs", "    2\n", "    3\n"),
    edit(Interface, "other.rs", "self.len()", "self.len() + 1"),
    edit(Nothing, "lib.rs", "use dep::ByRef;", "use dep::{ByRef, ByValue};"),
    edit(Nothing, "other.rs", "pub use dep::more;", "pub use dep::{ByValue, more};"),
    edit(Nothing, "other.rs", "count(self) * scale()", "count(self) + scale()"),
];

pub const TRAITS: &[Edit] = &[
    edit(Interface, "kinds.rs", "    3\n", "    4\n"),
    edit(Interface, "lib.rs", "self.0.push('?');", "self.0.push('!');"),
    edit(Interface, "kinds.rs", "mod again {", "mod again {\n    use std::collections::HashMap;"),
    edit(Nothing, "lib.rs", "use crate::kinds::Area;", "use crate::kinds::Cost;"),
    edit(Nothing, "lib.rs", "use crate::kinds::Area as _;", "use crate::kinds::Cost as _;"),
    edit(Nothing, "kinds.rs", "pub(crate) use super::Cost;", "pub(crate) use super::Area;"),
    edit(Nothing, "kinds.rs", "five = 5", "five = 7"),
    edit(Nothing, "lib.rs", "use std::fmt::Write;", "use std::io::Write;"),
    edit(Nothing, "lib.rs", "use crate::kinds::Few as _;", "use crate::kinds::Many as _;"),
    edit(Nothing, "lib.rs", "use dep::*;", "use dep::*;\n\n    struct ByValue;"),
    edit(Interface, "lib.rs", "use dep::*;", "use dep::*;\n\n    fn unused() {}"),
    edit(Nothing, "kinds.rs", "use dep::*;", "use dep::*;\n    use std::fmt as ByValue;"),
    edit(Nothing, "kinds.rs", "mod rest {", "mod rest {\n    pub(crate) struct ByValue;"),
    edit(Interface, "kinds.rs", "mod again {", "mod again {\n    pub(crate) struct ByValue;"),
];

pub const MACROS: &[Edit] = &[
    edit(Interface, "lib.rs", "offset!(a) * 2;", "offset!(a) * 3;"),
    edit(Interface, "lib.rs", "text.trim();", "&text[1..];"),
    edit(Interface, "lib.rs", "        8\n", "        9\n"),
    edit(Interface, "lib.rs", "        spare() + 5", "        let five = 5;\n        spare() * five"),
    edit(Interface, "gates.rs", "$name!($a)", "$name!($a + 1)"),
    edit(Interface, "hidden.rs", "a * two()", "a + two()"),
    edit(Interface, "shown.rs", "(a)) / 4", "(a)) / 8"),
    edit(Interface, "shown.rs", "].len()", "].len() + 1"),
    edit(Nothing, "gates.rs", "$a / two()", "two() * $a"),
    edit(Nothing, "gates.rs", "($item:item) =>", "($item:tt $($b:tt)*) => { $item $($b)* };\n    ($item:item) =>"),
    edit(Nothing, "lib.rs", "$a + base()", "$a * base()"),
    edit(Nothing, "lib.rs", "use dep::ByRef;", "use dep::ByValue;"),
    edit(Nothing, "lib.rs", "use dep::ByValue as _;", "use dep::ByRef as _;"),
    edit(Nothing, "lib.rs", "triple($a)", "triple($a + 1)"),
    edit(Nothing, "lib.rs", "offset!(a) * 2;", "offset!(a) * 2;\n    worth!(Free = 3);"),
    edit(Nothing, "lib.rs", "offset!(a) * 2;", "apply!(offset, a) * 2;"),
];

/// Edits of something private, or of the body of a function, that the other crate notices. Each one says why.
pub const LOOK_PRIVATE: &[(&str, &str, Edit)] = &[
    (
        "the body is inlined",
        "generic",
        danger("lib.rs", "rounded(a) + 1\n}\n\npub fn each", "rounded(a) + 2\n}\n\npub fn each"),
    ),
    (
        "the body is inlined",
        "values",
        danger("lib.rs", "CALLS.load(Relaxed) + offset()", "CALLS.load(Relaxed) * offset()"),
    ),
    ("a function becomes inlined", "values", danger("lib.rs", "pub fn call()", "#[inline]\npub fn call()")),
    ("a generic body has a private constant", "generic", danger("lib.rs", "STEP: u32 = 3", "STEP: u32 = 4")),
    ("a generic body calls it", "generic", danger("lib.rs", "padding(a: u8) -> u8", "padding(a: u16) -> u16")),
    ("it is generic, and a generic body calls it", "generic", danger("lib.rs", "{items:?}{}", "{items:?} {}")),
    ("the usual body of a method of a trait", "generic", danger("lib.rs", "{} sides, {}", "{} sides and {}")),
    ("a private field has another size", "generic", danger("lib.rs", "hits: u8", "hits: u64")),
    ("a private alias has another size", "types", danger("lib.rs", "type Half = u16;", "type Half = u32;")),
    ("a private field is not dropped any more", "types", danger("lib.rs", "impl Drop for Token {", "impl Token {")),
    (
        "the variants of a private enum change places",
        "types",
        danger("lib.rs", "    None,\n    Some(u8),", "    Some(u8),\n    None,"),
    ),
    ("a constant is made of a private one", "values", danger("lib.rs", "HALF: usize = 3", "HALF: usize = 4")),
    ("a constant calls a private function", "values", danger("lib.rs", "a * a", "a * a * a")),
    ("a constant of a type is made of a private one", "values", danger("lib.rs", "FILL: u8 = 1", "FILL: u8 = 2")),
    ("the number of a variant is a private constant", "values", danger("lib.rs", "LOW: u8 = 2", "LOW: u8 = 3")),
    (
        "an opaque type keeps something else",
        "opaque",
        danger("lib.rs", "|it| it * step)", "|it| it * step + u32::from(limit > 99))"),
    ),
    ("the body of a closure in an opaque type", "opaque", danger("lib.rs", "it * 2 + 1", "it * 2 + 3")),
    (
        "an opaque type is of a private one",
        "opaque",
        danger("lib.rs", "struct Quiet;", "struct Quiet;\n\nimpl Drop for Quiet {\n    fn drop(&mut self) {}\n}"),
    ),
    ("the body of what is async", "opaque", danger("lib.rs", "b + stride()", "b + stride() + a")),
    (
        "what is async has a private function that is opaque",
        "opaque",
        danger("lib.rs", "doubled + BONUS", "doubled + a + BONUS"),
    ),
];

const fn danger(file: &'static str, before: &'static str, after: &'static str) -> Edit {
    edit(Nothing, file, before, after)
}

pub const FILES: &[Edit] = &[
    edit(Interface, "quiet.rs", "let one = 1;", "let one = 2;"),
    edit(Interface, "quiet.rs", "text.trim();", "&text[1..];"),
    edit(Interface, "quiet.rs", "'!'", "'?'"),
    edit(
        Nothing,
        "quiet.rs",
        "let _ = kind!([fn]);",
        "kind!(impl From<crate::Free> for u32 { fn from(_: crate::Free) -> u32 { 7 } });",
    ),
    edit(Code, "loud.rs", "fn spare", "// More.\n\nfn spare"),
    edit(Nothing, "loud.rs", "Stamp = 4", "Stamp = 5"),
    edit(Nothing, "loud.rs", "    3\n", "    4\n"),
    edit(Nothing, "write.rs", "quiet::extra()", "quiet::extra() * 2"),
    edit(Nothing, "quiet.rs", "STEP: u32 = 2", "STEP: u32 = 3"),
    edit(Nothing, "quiet.rs", "let one = 1;", "let one = 1;\n    worth!(Hidden = 2);\n    struct Hidden;"),
];
