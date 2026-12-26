//! The definitions of macros that other macros receive.
//!
//! In `when! { macro_rules! m { ... } }` we see a definition of `m`, but the one that counts is what `when` writes. It
//! is the same if `when` cannot write anything else, and its rules can say so:
//!
//! - What it receives as `$it:item` cannot be opened again, and of `$($it:tt)*` it can only write all, in order. With
//!   `$it:tt` or `$it:ident` it could have a part alone, and put another one in its place.
//! - It has no `macro_rules` of its own, and no attribute that could be a macro.
//! - What it calls does the same, and is in this crate. Of the others we know `cfg_if!`, which many have.
//!
//! If not, we do not know what `m` is, nor what the functions that call it write for others.

use proc_macro2::{Group, Ident, TokenStream, TokenTree};

use crate::body::{defines_macros, effects, is_handed};
use crate::mentions::called;
use crate::names::Name;
use crate::tokens::Token;

/// Where there is no macro that writes a different one, or we see it.
pub(crate) const KNOWN: [&str; 7] = ["alloc", CFG_IF, "core", "crate", "self", "std", "super"];

/// The crate and its macro.
pub(crate) const CFG_IF: &str = "cfg_if";

/// The macros that some code defines, each one with its rules. Nothing if we cannot tell what one of them is: its name
/// is not there yet, it is inside another one, or it has an attribute that could change it.
pub(crate) fn definitions(code: TokenStream) -> Option<Vec<(Ident, Group)>> {
    let mut found = Vec::new();
    let trees: Vec<_> = code.into_iter().collect();
    for (at, tree) in trees.iter().enumerate() {
        match tree {
            TokenTree::Group(it) => found.extend(definitions(it.stream())?),
            TokenTree::Ident(it) if it == "macro_rules" => match &trees[at + 1..] {
                [TokenTree::Punct(sign), TokenTree::Ident(name), TokenTree::Group(rules), ..]
                    if sign.as_char() == '!' && !defines_macros(rules.stream()) =>
                {
                    found.push((name.clone(), rules.clone()));
                }
                _ => return None,
            },
            _ => {}
        }
    }
    let is_handed = trees.windows(2).any(|it| match it {
        [TokenTree::Punct(sign), TokenTree::Group(it)] => sign.as_char() == '#' && effects(it.stream()).is_handed,
        _ => false,
    });
    (found.is_empty() || !is_handed).then_some(found)
}

/// The rules of a macro without their patterns. It writes nothing of a pattern by itself: what it receives and writes
/// again is where somebody calls it, and we look there.
pub(crate) fn what_it_writes(rules: TokenStream) -> TokenStream {
    let trees: Vec<_> = rules.into_iter().collect();
    let is_sign = |at: usize, sign: char| matches!(trees.get(at), Some(TokenTree::Punct(it)) if it.as_char() == sign);
    let is_pattern = |at: usize| is_sign(at + 1, '=') && is_sign(at + 2, '>');
    trees.iter().enumerate().filter(|it| !is_pattern(it.0)).map(|it| it.1.clone()).collect()
}

/// What a macro writes, if it is always the same: `macro_rules! m { () => { ... } }`.
pub(crate) fn always_writes(rules: TokenStream) -> Option<Group> {
    let trees: Vec<_> = rules.into_iter().collect();
    match trees.as_slice() {
        [TokenTree::Group(nothing), TokenTree::Punct(_), TokenTree::Punct(_), TokenTree::Group(all), end @ ..]
            if nothing.stream().is_empty() && end.len() < 2 =>
        {
            Some(all.clone())
        }
        _ => None,
    }
}

/// The macros that have a definition between their brackets, one inside another. Nothing if one is of another crate.
pub(crate) fn receivers(code: &[&Token]) -> Option<Vec<Name>> {
    let (mut open, mut found) = (Vec::new(), Vec::new());
    for (at, token) in code.iter().enumerate() {
        match token.text.as_str() {
            "(" | "[" | "{" => open.push(at),
            ")" | "]" | "}" => _ = open.pop(),
            "macro_rules" => {
                found.extend(open.iter().filter(|it| **it > 1 && text(code, *it - 1) == "!").map(|it| it - 2))
            }
            _ => {}
        }
    }
    found.into_iter().map(|it| is_known(code, it).then(|| Name::call(&code[it].text))).collect()
}

/// Whether a macro could write something else than the definition that it receives.
pub(crate) fn takes_apart(rules: TokenStream, words: &[&Token]) -> bool {
    is_handed(rules) || (0..words.len()).any(|it| is_part(words, it)) || called(words).any(|it| !is_known(words, it))
}

/// Whether what is at a place of some rules is a fragment that can be only one word of what they receive.
fn is_part(rules: &[&Token], at: usize) -> bool {
    let text = |distance: isize| at.checked_add_signed(distance).map_or("", |it| text(rules, it));
    let is_whole = (text(-2), text(-1), text(3), text(4)) == ("$", "(", "tt", ")") && ["*", "+"].contains(&text(5));
    (text(0), text(2)) == ("$", ":") && ["ident", "tt"].contains(&text(3)) && !is_whole
}

/// Whether the path that ends at a place of some code is only a name, or comes from where we know.
fn is_known(code: &[&Token], at: usize) -> bool {
    let before = |distance| at.checked_sub(distance).map_or("", |it| text(code, it));
    before(1) != ":" || KNOWN.contains(&before(3))
}

fn text<'a>(code: &'a [&Token], at: usize) -> &'a str {
    code.get(at).map_or("", |it| it.text.as_str())
}
