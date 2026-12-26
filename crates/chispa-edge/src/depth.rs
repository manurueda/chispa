//! How deep whoever reads a source can have to go.

use std::mem;

use proc_macro2::{Delimiter, Spacing, TokenTree};

/// The words between two brackets that can be one inside another.
///
/// The parser calls itself for what is inside of something, and so does whoever goes through what it makes. For
/// each time there is a word at least: a bracket, or one like `!`, `<`, `+` or `else`. So nothing is deeper than
/// the words since the last thing that ended, and those before each of the brackets that it is in.
#[derive(Default)]
pub(crate) struct Run {
    words: usize,
    /// How many `<` can still be open. Some are not a bracket, but an operator.
    angles: usize,
    /// Between two `|`, a comma ends nothing.
    has_bars: bool,
    is_after_block: bool,
    /// The last word is the first half of `->` or `=>`.
    is_arrow: bool,
}

impl Run {
    /// Adds a word, and says how many there are now.
    pub fn add(&mut self, tree: &TokenTree) -> usize {
        if mem::take(&mut self.is_after_block) && starts(tree) {
            *self = Self::default();
        }
        self.words += 1;
        let words = self.words;
        let is_arrow = mem::take(&mut self.is_arrow);
        match tree {
            TokenTree::Punct(it) => match it.as_char() {
                ';' => *self = Self::default(),
                ',' if self.angles == 0 && !self.has_bars => *self = Self::default(),
                '<' => self.angles += 1,
                '>' if !is_arrow => self.angles = self.angles.saturating_sub(1),
                '-' | '=' => self.is_arrow = it.spacing() == Spacing::Joint,
                '|' => self.has_bars = true,
                _ => {}
            },
            TokenTree::Group(it) => self.is_after_block = it.delimiter() == Delimiter::Brace,
            _ => {}
        }
        words
    }
}

/// Whether what was before `{}` ended with it, given what comes after. If not, this can go on with it.
fn starts(next: &TokenTree) -> bool {
    match next {
        TokenTree::Ident(it) => !["as", "else", "in"].iter().any(|word| it == word),
        TokenTree::Punct(it) => ['#', '\''].contains(&it.as_char()),
        TokenTree::Literal(_) => true,
        TokenTree::Group(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use proc_macro2::TokenStream;

    use super::*;
    use crate::Summary;
    use crate::tokens::DEEPEST;

    /// How deep the deepest word is.
    fn depth(text: &str) -> usize {
        fn of(stream: TokenStream) -> usize {
            let mut run = Run::default();
            let deepest = stream.into_iter().map(|it| {
                let around = run.add(&it);
                if let TokenTree::Group(it) = it { around + of(it.stream()) } else { around }
            });
            deepest.max().unwrap_or(0)
        }
        of(text.parse().unwrap())
    }

    #[test]
    fn a_word_can_be_inside_of_those_before_that_have_not_ended() {
        for (text, expected) in [
            ("", 0),
            ("a", 1),
            ("!!a", 3),
            ("(a)", 2),
            ("((((a))))", 5),
            ("a + (b + (c)) + d", 7),
            ("a; b; c d;", 3),
            ("a, b, c d", 2),
            // What is between `<` and `>` goes on after a comma.
            ("A<b, C<d, e", 9),
            ("A<b>, C<d>, e", 5),
            ("A<fn() -> b, c", 9),
            ("a > b, c < d, e", 5),
            ("|a, b| |c, d| e", 11),
            // `{}` ends an item, a statement or an arm.
            ("fn a() {} fn b() {} fn c() {}", 4),
            ("struct A {} #[b] impl C {} 'd: loop {}", 5),
            ("a => {} 1 => {} \"b\" => {}", 4),
            // And here it does not.
            ("if a {} else if b {} else {}", 9),
            ("A {} as B as C", 6),
            ("for A {} in for B {} in c", 9),
            ("A {} + B {} == C {}", 9),
            ("A {} (b) [c]", 5),
        ] {
            assert_eq!(depth(text), expected, "{text}");
        }
    }

    /// One thing inside of itself many times: what is before all, before each one, in the middle, after each one and
    /// after all.
    const KINDS: [[&str; 5]; 38] = [
        ["const A: u8 = ", "(", "1", ")", ";"],
        ["const A: u8 = ", "[", "1", "]", ";"],
        ["const A: u8 = ", "!", "1", "", ";"],
        ["const A: u8 = ", "(!", "1", ")", ";"],
        ["const A: u8 = ", "1 + ", "1", "", ";"],
        ["const A: ", "&", "u8", "", " = 1;"],
        ["type A = ", "B<", "u8", ">", ";"],
        ["type A = ", "B<u8, ", "u8", ">", ";"],
        ["type A = ", "impl B<", "u8", ">", ";"],
        ["type A = ", "<", "u8", " as B>::C", ";"],
        ["type A = ", "fn(", "u8", ")", ";"],
        ["type A = ", "fn() -> ", "u8", "", ";"],
        ["type A = ", "a::", "b", "", ";"],
        ["use ", "{", "b", "}", ";"],
        ["a! ", "(", "b", ")", ";"],
        ["", "[", "1", "]", ""],
        ["", "mod a {", "", "}", ""],
        ["fn f() ", "{", "1", "}", ""],
        ["fn f() ", "{ if a ", "{}", "}", ""],
        ["fn f() ", "{ unsafe ", "{}", "}", ""],
        ["fn f() { ", "|a| ", "a", "", " }"],
        ["fn f() { ", "|a, b| ", "a", "", " }"],
        ["fn f() { ", "|a| {", "a", "}", " }"],
        ["fn f() { ", "match a { _ => ", "a", "}", " }"],
        ["fn f() { ", "if a {} else ", "{}", "", " }"],
        ["fn f() { ", "return ", "a", "", "; }"],
        ["fn f() { ", "a = ", "a", "", "; }"],
        ["fn f() { ", "..", "a", "", "; }"],
        ["fn f() { ", "a(", "", ")", " }"],
        ["fn f() { ", "A { a: ", "a", "}", " }"],
        ["fn f() { a", ".b()", "", "", "; }"],
        ["fn f() { a", "?", "", "", "; }"],
        ["fn f() { a", "[0]", "", "", "; }"],
        ["fn f() { a", " as u8", "", "", "; }"],
        ["fn f() { if ", "let a = ", "a", "", " {} }"],
        ["fn f() { let ", "(", "a", ")", " = 1; }"],
        ["fn f() { let ", "&", "a", "", " = 1; }"],
        ["fn f() { let ", "a @ ", "a", "", " = 1; }"],
    ];

    #[test]
    fn nothing_is_too_deep_for_those_who_read_it() {
        for [before, open, middle, close, after] in KINDS {
            let inside = |times: usize| [before, &open.repeat(times), middle, &close.repeat(times), after].concat();
            let words = depth(&inside(9)) - depth(&inside(8));
            // As deep as it can be, or nearly.
            _ = Summary::of(inside((DEEPEST - 20) / words).as_bytes());
            let summary = Summary::of(inside(3 * DEEPEST / words).as_bytes());
            assert_eq!(summary.rust.unwrap_err(), "it is too deep", "{open}");
        }
    }
}
