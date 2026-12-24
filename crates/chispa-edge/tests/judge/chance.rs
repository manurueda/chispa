//! Edits at random, of one word, one statement or one item.

use std::ops::Range;

use chispa_referee::Rng;
use proc_macro2::{TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{ImplItem, Item, Stmt, TraitItem};

use crate::sample::Files;

/// Some are more than once so that they come out more.
const KINDS: &[Kind] = &[
    Kind::Number,
    Kind::Sign,
    Kind::Name,
    Kind::Statement,
    Kind::Statement,
    Kind::Item,
    Kind::Item,
    Kind::Item,
    Kind::Item,
    Kind::End,
    Kind::End,
];

const SIGNS: &[&str] = &["+", "-", "*", "/", "%", "^", "<", ">", "&", "?"];

/// What can be put in front of an item. `NAME` is a name that may be in use.
const ITEMS: &[&str] = &[
    "#[cfg(test)]",
    "#[cfg(unix)]",
    "#[cfg(windows)]",
    "#[cold]",
    "#[deprecated]",
    "#[derive(Clone, Debug)]",
    "#[inline]",
    "#[must_use]",
    "#[repr(C)]",
    "#[track_caller]",
    "// Text.",
    "/// Text.",
    "const",
    "pub",
    "pub(crate)",
    "use dep::*;",
    "pub use dep::*;",
    "use dep::ByValue;",
    "use dep::ByRef as _;",
    "pub(crate) struct ByValue;",
    "use crate::NAME as ByValue;",
    "use dep::twice as NAME;",
    "use dep::NAME;",
    "extern crate dep as NAME;",
    "use crate::NAME;",
    "use crate::NAME as _;",
    "use crate::NAME::*;",
    "use crate::NAME::NAME;",
    "use crate::NAME::NAME as _;",
    "use crate::NAME::NAME as NAME;",
    "use NAME as NAME;",
    "use NAME::*;",
    "pub use crate::NAME::NAME;",
    "pub use self::NAME::*;",
    "use super::*;",
    "type NAME = u32;",
    "enum NAME { NAME, Other }",
    "const NAME: usize = 4;",
    "static NAME: u8 = 4;",
    "struct NAME(u8);",
    "#[derive(Clone, Default)] struct NAME<T>(T);",
    "fn NAME() -> u32 { 5 }",
    "fn NAME<T>(_: T) -> u32 { 5 }",
    "#[cfg(test)] mod tests { use super::*; }",
    "mod NAME { pub fn NAME() -> u32 { 5 } }",
    "mod Mine { use super::*; pub fn NAME<T: Clone>(t: T) -> u32 { t.clone(); 5 } }",
    "macro_rules! NAME { () => { 5 } }",
    "macro_rules! NAME { ($a:expr) => { $a.NAME() } }",
    "macro_rules! NAME { ($($a:tt)*) => { $($a)* } }",
    "macro_rules! NAME { ($($a:tt)*) => { NAME!($($a)*) } }",
    "macro_rules! NAME { ($a:ident) => { $a!() } }",
    "macro_rules! NAME { ($a:tt) => { NAME! $a } }",
    "macro_rules! pass { ($($a:tt)*) => { $($a)* } } pass! { macro_rules! NAME { ($a:expr) => { $a.NAME() } } }",
    "macro_rules! pass { ($a:item) => { $a } } pass! { macro_rules! NAME { () => { impl NAME for NAME {} } } }",
    "when! { macro_rules! NAME { ($a:expr) => { $a + NAME() } } }",
    "when! { macro_rules! NAME { ($a:expr) => { { impl From<Free> for u32 { fn from(_: Free) -> u32 { 5 } } $a } } } }",
    "both! { macro_rules! NAME { ($($a:tt)*) => { NAME!($($a)*) } } }",
    "NAME! { fn NAME() -> u32 { 5 } }",
    "thread_local! { static NAME: u8 = 5; }",
    "impl NAME { fn NAME(&self) -> u32 { 5 } }",
    "impl Drop for NAME { fn drop(&mut self) { println!(\"dropped\"); } }",
    "impl From<NAME> for u32 { fn from(_: NAME) -> u32 { 5 } }",
    "impl AsRef<str> for NAME { fn as_ref(&self) -> &str { \"mine\" } }",
    "impl PartialEq<NAME> for NAME { fn eq(&self, _: &NAME) -> bool { true } }",
    "impl std::ops::Deref for NAME { type Target = str; fn deref(&self) -> &str { \"mine\" } }",
    "const _: () = { impl From<NAME> for u64 { fn from(_: NAME) -> u64 { 5 } } };",
    "struct Mine; impl Mine { fn NAME(&self) -> u32 { 5 } }",
    "struct Mine; impl From<Mine> for u32 { fn from(_: Mine) -> u32 { 5 } }",
    "trait Mine { fn NAME(&self) -> u32 { 5 } } impl<T: ?Sized> Mine for T {}",
    "trait Mine: Sized { fn NAME(self) -> u32 { 5 } } impl<T> Mine for T {}",
    "trait Mine { const NAME: u32 = 5; } impl<T: ?Sized> Mine for T {}",
    "trait Mine { fn NAME() -> u32 { 5 } } impl<T: ?Sized> Mine for T {}",
    "impl NAME { pub(crate) fn NAME(self) -> u32 { 5 } }",
    "impl NAME { const NAME: u32 = 5; }",
    "#[unsafe(no_mangle)] pub extern \"C\" fn NAME() {}",
    "#[unsafe(no_mangle)] extern \"C\" fn mine() { dep::twice(5); }",
];

/// And in front of a statement.
const STATEMENTS: &[&str] = &[
    "// Text.",
    "#[cfg(test)]",
    "dep::twice(2);",
    "let NAME = 1;",
    "let NAME = NAME;",
    "println!(\"here\");",
    "use dep::ByValue;",
    "use crate::NAME::*;",
    "use crate::NAME::NAME;",
    "NAME!(NAME);",
    "let NAME = NAME!(NAME);",
    "let NAME = NAME.NAME();",
    "fn NAME() -> u32 { 5 }",
    "macro_rules! NAME { () => { 5 } }",
    "both! { macro_rules! NAME { ($a:expr) => { $a + 5 } } }",
    "worth!(Free = 5);",
    "apply!(worth: Free = 5);",
    "struct Mine(u8); impl From<Mine> for u32 { fn from(_: Mine) -> u32 { 5 } }",
];

/// And at the end of a line, where it moves nothing.
const ENDS: &[&str] = &[
    " // Text.",
    " /* Té. */",
    " /// Text.",
    " #[cfg(test)] mod tests { use super::*; }",
    " #[cfg(test)] println!(\"here\");",
    " #[doc = \"Text.\"]",
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Number,
    Sign,
    Name,
    Statement,
    Item,
    /// Where a line ends.
    End,
}

struct Part<'a> {
    file: &'a str,
    range: Range<usize>,
}

/// The same library with one thing removed, moved, copied, exchanged or added.
pub fn edit(files: &Files, rng: &mut Rng) -> Files {
    let kind = *rng.pick(KINDS).unwrap();
    let parts: Vec<Part> = files.iter().flat_map(|(file, text)| parts(file, text, kind)).collect();
    let (one, other) = (rng.pick(&parts).unwrap(), rng.pick(&parts).unwrap());
    let text = |part: &Part| files[part.file][part.range.clone()].to_owned();
    let new = match kind {
        Kind::Number => return replace(files, vec![(one, rng.below(12).to_string())]),
        Kind::Sign => return replace(files, vec![(one, (*rng.pick(SIGNS).unwrap()).to_owned())]),
        Kind::Name => return replace(files, vec![(one, text(other))]),
        Kind::End => return replace(files, vec![(one, (*rng.pick(ENDS).unwrap()).to_owned())]),
        Kind::Statement => rng.pick(STATEMENTS).unwrap(),
        Kind::Item => rng.pick(ITEMS).unwrap(),
    };
    let changes = match rng.below(6) {
        0 => vec![(one, String::new())],
        1 => vec![(one, format!("{}\n{}", text(other), text(one)))],
        2 => vec![(one, text(other)), (other, text(one))],
        _ => vec![(one, format!("{}\n{}", named(new, files, rng), text(one)))],
    };
    replace(files, changes)
}

/// The same text with a word in each place that has a name.
fn named(text: &str, files: &Files, rng: &mut Rng) -> String {
    let names: Vec<String> = files
        .iter()
        .flat_map(|(file, text)| parts(file, text, Kind::Name).into_iter().map(|it| text[it.range].to_owned()))
        .collect();
    let mut parts = text.split("NAME");
    let start = parts.next().unwrap().to_owned();
    parts.fold(start, |text, part| format!("{text}{}{part}", rng.pick(&names).unwrap()))
}

fn replace(files: &Files, mut changes: Vec<(&Part<'_>, String)>) -> Files {
    let mut files = files.clone();
    // From the end, so that the places before it are still right.
    changes.sort_by_key(|(part, _)| std::cmp::Reverse(part.range.start));
    let mut last = ("", usize::MAX);
    for (part, text) in changes {
        // One of them can be inside of the other.
        if part.file != last.0 || part.range.end <= last.1 {
            files.get_mut(part.file).unwrap().replace_range(part.range.clone(), &text);
        }
        last = (part.file, part.range.start);
    }
    files
}

fn parts<'a>(file: &'a str, text: &str, kind: Kind) -> Vec<Part<'a>> {
    let mut look = Look { kind, found: Vec::new() };
    look.words(text.parse().unwrap());
    look.visit_file(&syn::parse_file(text).unwrap());
    if kind == Kind::End {
        look.found.extend(text.match_indices('\n').map(|(it, _)| it..it));
    }
    look.found.into_iter().map(|range| Part { file, range }).collect()
}

struct Look {
    kind: Kind,
    found: Vec<Range<usize>>,
}

impl Look {
    fn words(&mut self, stream: TokenStream) {
        for tree in stream {
            match &tree {
                TokenTree::Group(it) => self.words(it.stream()),
                TokenTree::Ident(it) if syn::parse_str::<syn::Ident>(&it.to_string()).is_ok() => {
                    self.add(Kind::Name, it)
                }
                TokenTree::Literal(it) if it.to_string().starts_with(|it: char| it.is_ascii_digit()) => {
                    self.add(Kind::Number, it)
                }
                TokenTree::Punct(it) if SIGNS.contains(&it.as_char().to_string().as_str()) => self.add(Kind::Sign, it),
                _ => {}
            }
        }
    }

    fn add(&mut self, kind: Kind, node: &impl Spanned) {
        if self.kind == kind {
            self.found.push(node.span().byte_range());
        }
    }
}

impl<'ast> Visit<'ast> for Look {
    fn visit_item(&mut self, it: &'ast Item) {
        self.add(Kind::Item, it);
        visit::visit_item(self, it);
    }

    fn visit_impl_item(&mut self, it: &'ast ImplItem) {
        self.add(Kind::Item, it);
        visit::visit_impl_item(self, it);
    }

    fn visit_trait_item(&mut self, it: &'ast TraitItem) {
        self.add(Kind::Item, it);
        visit::visit_trait_item(self, it);
    }

    fn visit_stmt(&mut self, it: &'ast Stmt) {
        self.add(Kind::Statement, it);
        visit::visit_stmt(self, it);
    }
}
