//! A file as a list of tokens that know where they are.

use std::iter;
use std::ops::Range;

use blake3::Hasher;
use chispa_store::Digest;
use proc_macro2::{Delimiter, LineColumn, Spacing, Span, TokenStream, TokenTree};
use syn::LitStr;

use crate::attributes;
use crate::depth::Run;

/// How deep a source can be, as `depth` counts it. The parser needs up to 4 KB of stack for each word.
pub(crate) const DEEPEST: usize = 10_000;

/// A question about a file. Each one needs less of it than the one before.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum View {
    /// What rustc compiles with `--cfg test`.
    Tests,
    /// What it compiles without it.
    Normal,
    /// What other crates can need.
    Outside,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Word,
    Text,
    Sign,
}

pub(crate) struct Token {
    pub text: String,
    pub kind: Kind,
    start: LineColumn,
    /// How many bytes of the text are before it.
    offset: usize,
    /// It is half of an operator: the first `&` of `&&`.
    is_joint: bool,
    /// Whether it is in a new line, and the spaces before it.
    gap: (bool, usize),
    /// A macro receives it.
    pub is_handed: bool,
    /// It is documentation with code. For rustc it is not there, and who tests the documentation compiles it.
    is_tested: bool,
    /// The views that do not need it, by their number.
    is_out: [bool; 3],
}

impl Token {
    pub fn is_in(&self, view: View) -> bool {
        !self.is_out[view as usize] && !self.is_tested
    }

    /// The token, so that nobody can write two of them that look like another.
    ///
    /// A macro can tell `a+b` from `a + b`, as `stringify!` does. And some read how it is written, because it is the
    /// text of a page, or Python, where the spaces at the start of a line mean something.
    fn write(&self, hasher: &mut Hasher) {
        hasher.update(self.text.as_bytes());
        // No text has these bytes.
        hasher.update(&[0xf8 | u8::from(self.is_joint)]);
        if self.is_handed {
            hasher.update(&[u8::from(self.gap.0)]).update(&self.gap.1.to_le_bytes());
        }
    }
}

pub(crate) struct Tokens(Vec<Token>);

impl Tokens {
    /// Nothing if it is so deep that whoever reads it could need more stack than there is.
    pub fn new(stream: TokenStream) -> Option<Self> {
        let mut list = List { tokens: Vec::new(), end: LineColumn { line: 1, column: 0 } };
        list.add(stream, 0)?;
        Some(Self(list.tokens))
    }

    pub fn all(&self) -> Range<usize> {
        0..self.0.len()
    }

    /// Those that a piece of the syntax tree was made from.
    pub fn range(&self, span: Span) -> Range<usize> {
        let before = |end: LineColumn| self.0.partition_point(|it| it.start < end);
        before(span.start())..before(span.end())
    }

    pub fn list(&self, range: Range<usize>) -> &[Token] {
        &self.0[range]
    }

    /// The tokens of a range that a view needs.
    pub fn seen(&self, range: Range<usize>, view: View) -> impl Iterator<Item = &Token> {
        self.0[range].iter().filter(move |it| it.is_in(view))
    }

    /// Whether a view needs something of a piece of the syntax tree.
    pub fn has(&self, span: Span, view: View) -> bool {
        self.seen(self.range(span), view).next().is_some()
    }

    /// A macro receives these, and it does not see what is before them.
    pub fn hand(&mut self, range: Range<usize>) {
        let tokens = &mut self.0[range];
        tokens.iter_mut().for_each(|it| it.is_handed = true);
        tokens.iter_mut().take(1).for_each(|it| it.gap = (false, 0));
    }

    /// Whether the documentation can have code, which somebody tests, wherever it is.
    pub fn has_examples(&self) -> bool {
        let is_documentation =
            |it: &[Token]| ["[", ","].contains(&&*it[0].text) && (&*it[1].text, &*it[2].text) == ("doc", "=");
        let is_example = |it: &Token| match it.kind {
            Kind::Text => syn::parse_str::<LitStr>(&it.text).map_or(true, |it| attributes::is_example(&it.value())),
            // What comes from another file can have some. What `quote!` writes (`#[doc = #text]`) is for another crate.
            _ => it.text != "#",
        };
        self.0.windows(4).any(|it| is_documentation(it) && is_example(&it[3]))
    }

    pub fn leave_out(&mut self, range: Range<usize>, views: &[View]) {
        for token in &mut self.0[range] {
            views.iter().for_each(|it| token.is_out[*it as usize] = true);
        }
    }

    /// These are documentation with code.
    pub fn test(&mut self, range: Range<usize>) {
        self.0[range].iter_mut().for_each(|it| it.is_tested = true);
    }

    pub fn write(&self, range: Range<usize>, view: View, hasher: &mut Hasher) {
        self.seen(range, view).for_each(|it| it.write(hasher));
    }

    pub fn digest(&self, range: Range<usize>, view: View) -> Digest {
        let mut hasher = Hasher::new();
        self.write(range, view, &mut hasher);
        hasher.into()
    }

    /// Where each token that a view needs starts in the text that they all come from, and the documentation with code.
    /// The tests in it can go by whether the library is the same.
    pub fn places(&self, view: View, text: &str) -> Digest {
        let lines: Vec<_> = iter::once(0).chain(text.match_indices('\n').map(|(it, _)| it + 1)).collect();
        let mut hasher = Hasher::new();
        // Nobody tests the documentation of what is compiled for a test.
        let is_needed =
            |it: &&Token| it.is_in(view) || (it.is_tested && view == View::Normal && !it.is_out[view as usize]);
        for token in self.0.iter().filter(is_needed) {
            if token.is_tested {
                token.write(&mut hasher);
            }
            let LineColumn { line, column } = token.start;
            // A panic says the column in letters, and a debugger gets it in bytes.
            let bytes = token.offset - lines[line - 1];
            [line, column, bytes].iter().for_each(|it| _ = hasher.update(&it.to_le_bytes()));
        }
        hasher.into()
    }
}

struct List {
    tokens: Vec<Token>,
    /// Where the last token ended.
    end: LineColumn,
}

impl List {
    fn add(&mut self, stream: TokenStream, around: usize) -> Option<()> {
        let mut run = Run::default();
        let mut trees = stream.into_iter().peekable();
        while let Some(tree) = trees.next() {
            let depth = around + run.add(&tree);
            if depth > DEEPEST {
                return None;
            }
            match tree {
                TokenTree::Group(it) => {
                    let (open, close) = match it.delimiter() {
                        Delimiter::Parenthesis => ("(", ")"),
                        Delimiter::Brace => ("{", "}"),
                        Delimiter::Bracket => ("[", "]"),
                        Delimiter::None => ("", ""),
                    };
                    self.push(open.into(), Kind::Sign, false, it.span_open());
                    self.add(it.stream(), depth)?;
                    self.push(close.into(), Kind::Sign, false, it.span_close());
                }
                TokenTree::Ident(it) => self.push(it.to_string(), Kind::Word, false, it.span()),
                TokenTree::Literal(it) => {
                    let text = it.to_string();
                    let kind = if text.ends_with(['"', '#']) { Kind::Text } else { Kind::Sign };
                    self.push(text, kind, false, it.span());
                }
                TokenTree::Punct(it) => {
                    // A lifetime is one token for everybody but the library that reads them.
                    let name = trees.next_if(|next| it.as_char() == '\'' && matches!(next, TokenTree::Ident(_)));
                    let text = name.as_ref().map_or(it.as_char().into(), |name| format!("'{name}"));
                    let end = name.as_ref().map_or(it.span(), TokenTree::span);
                    let is_joint = name.is_none() && it.spacing() == Spacing::Joint;
                    self.push(text, Kind::Sign, is_joint, it.span().join(end).unwrap_or(end));
                }
            }
        }
        Some(())
    }

    fn push(&mut self, text: String, kind: Kind, is_joint: bool, span: Span) {
        let start = span.start();
        let is_new_line = start.line > self.end.line;
        let gap = (is_new_line, start.column.saturating_sub(if is_new_line { 0 } else { self.end.column }));
        self.end = span.end();
        let offset = span.byte_range().start;
        self.tokens.push(Token {
            text,
            kind,
            start,
            offset,
            is_joint,
            gap,
            is_handed: false,
            is_tested: false,
            is_out: [false; 3],
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(text: &str) -> Tokens {
        Tokens::new(text.parse().unwrap()).unwrap()
    }

    fn digest(text: &str, is_handed: bool) -> Digest {
        let mut tokens = tokens(text);
        if is_handed {
            tokens.hand(tokens.all());
        }
        tokens.digest(tokens.all(), View::Normal)
    }

    #[test]
    fn spaces_and_comments_do_not_count() {
        assert_eq!(digest("f(a, b)", false), digest("f ( a,\n  b /* two */ ) // end", false));
        assert_ne!(digest("f(a, b)", false), digest("f(a, c)", false));
        assert_ne!(digest("ab", false), digest("a b", false));
        assert_ne!(digest("a && b", false), digest("a & & b", false));
        assert_ne!(digest("'a", false), digest("a", false));
        assert_ne!(digest("'a", false), digest("'b", false));
    }

    #[test]
    fn a_macro_sees_the_spaces() {
        assert_ne!(digest("a + b", true), digest("a+b", true));
        assert_ne!(digest("a + b", true), digest("a  + b", true));
        assert_ne!(digest("a\n  b\n  c", true), digest("a\n  b\nc", true));
        assert_ne!(digest("a\n  b", true), digest("a  b", true));
        assert_eq!(digest("a\n  b\n  c", true), digest("a // d\n  // e\n  b\n\n  c", true));
        assert_eq!(digest("/** a\n b */ c", true), digest("/** a\n b */ c", true));
    }

    #[test]
    fn a_range_is_what_a_span_covers() {
        let text = "fn f() {} /// é\nstruct S { a: u8 }";
        let file: syn::File = syn::parse_str(text).unwrap();
        let tokens = tokens(text);
        let words = |item: &syn::Item| {
            let range = tokens.range(syn::spanned::Spanned::span(item));
            tokens.list(range).iter().map(|it| it.text.as_str()).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(words(&file.items[0]), "fn f ( ) { }");
        assert_eq!(words(&file.items[1]), "# [ doc = \" é\" ] struct S { a : u8 }");
    }

    #[test]
    fn each_view_leaves_out_its_own() {
        let mut tokens = tokens("a b c");
        tokens.leave_out(1..2, &[View::Normal, View::Outside]);
        let seen = |view| tokens.seen(tokens.all(), view).map(|it| it.text.as_str()).collect::<String>();
        assert_eq!([seen(View::Tests), seen(View::Normal), seen(View::Outside)], ["abc", "ac", "ac"]);
    }
}
