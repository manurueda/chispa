//! What other crates can see of some code without calling it, and whether they need the body of a function.

use std::mem;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::visit::{self, Visit};
use syn::{
    Attribute, Block, GenericParam, Generics, ItemExternCrate, ItemImpl, Macro, Meta, Signature, TypeImplTrait,
    TypeMacro,
};

use crate::attributes::{Attributes, Effects};

/// Whether something is compiled again for each type that it is used with.
pub(crate) fn is_generic(generics: &Generics) -> bool {
    generics.params.iter().any(|it| !matches!(it, GenericParam::Lifetime(_)))
}

/// Whether nobody else needs the body of a function, if they can only call it.
pub(crate) fn is_ours(signature: &Signature, block: &Block, attributes: &Attributes) -> bool {
    let is_shared = look(attributes, |look| look.visit_signature(signature)).is_opaque
        || is_generic(&signature.generics)
        || signature.constness.is_some()
        || signature.asyncness.is_some();
    !is_shared && !is_seen_from_outside(attributes, |look| look.visit_block(block))
}

/// Whether there is something in some code that goes through the walls of what it is in: an `impl` counts for
/// everybody, also inside a private function.
pub(crate) fn is_seen_from_outside(attributes: &Attributes, visit: impl FnOnce(&mut Look)) -> bool {
    look(attributes, visit).is_loud
}

fn look<'a>(attributes: &'a Attributes, visit: impl FnOnce(&mut Look<'a>)) -> Look<'a> {
    let mut look = Look { attributes, is_loud: false, is_opaque: false };
    visit(&mut look);
    look
}

/// Whether a macro could write something that others find.
pub(crate) fn is_loud(tokens: TokenStream) -> bool {
    has(tokens, "impl", |it| it.is_loud() || it.derives)
}

/// Whether some code has an attribute that can be a macro, which receives a part of it and can write anything.
pub(crate) fn is_handed(tokens: TokenStream) -> bool {
    has(tokens, "", |it| it.is_handed)
}

/// Whether some code that a macro receives, or its rules, can have the definition of a macro. `T![macro_rules]` cannot:
/// it is all that the call says, so there is nothing to define. Nor can the rule for it, `[macro_rules] => { ... }`.
pub(crate) fn defines_macros(tokens: TokenStream) -> bool {
    !is_only_macro_rules(&tokens) && has_more_than_the_word(tokens)
}

fn has_more_than_the_word(tokens: TokenStream) -> bool {
    let trees: Vec<_> = tokens.into_iter().collect();
    let is_sign = |at: usize, sign: char| matches!(trees.get(at), Some(TokenTree::Punct(it)) if it.as_char() == sign);
    trees.iter().enumerate().any(|(at, tree)| match tree {
        TokenTree::Group(it) if is_only_macro_rules(&it.stream()) => {
            let is_all = at > 0 && is_sign(at - 1, '!');
            let is_rule = is_sign(at + 1, '=') && is_sign(at + 2, '>');
            !is_all && !is_rule
        }
        TokenTree::Group(it) => has_more_than_the_word(it.stream()),
        TokenTree::Ident(it) => it == "macro_rules",
        _ => false,
    })
}

/// Whether some code has that word between brackets of its own.
pub(crate) fn passes_macro_rules(tokens: TokenStream) -> bool {
    is_only_macro_rules(&tokens)
        || tokens.into_iter().any(|it| matches!(it, TokenTree::Group(it) if passes_macro_rules(it.stream())))
}

fn is_only_macro_rules(tokens: &TokenStream) -> bool {
    let mut trees = tokens.clone().into_iter();
    matches!((trees.next(), trees.next()), (Some(TokenTree::Ident(it)), None) if it == "macro_rules")
}

/// Whether some code has a word, or an attribute that does something.
fn has(tokens: TokenStream, word: &str, does: fn(Effects) -> bool) -> bool {
    let mut is_sign = false;
    tokens.into_iter().any(|it| {
        let after_sign = mem::replace(&mut is_sign, matches!(&it, TokenTree::Punct(it) if it.as_char() == '#'));
        match it {
            TokenTree::Group(it) => {
                let is_attribute = after_sign && it.delimiter() == Delimiter::Bracket;
                is_attribute && does(effects(it.stream())) || has(it.stream(), word, does)
            }
            TokenTree::Ident(it) => it == word,
            _ => false,
        }
    })
}

/// If we cannot read an attribute, somebody else says what it is.
pub(crate) fn effects(attribute: TokenStream) -> Effects {
    let unknown = Effects { is_handed: true, ..Effects::default() };
    syn::parse2::<Meta>(attribute).map_or(unknown, |it| Attributes::default().effects_of(&it, false))
}

/// Looks for things that go through walls.
pub(crate) struct Look<'a> {
    attributes: &'a Attributes,
    is_loud: bool,
    /// There is an `impl Trait`: what it hides comes from the body.
    is_opaque: bool,
}

impl<'ast> Visit<'ast> for Look<'_> {
    fn visit_type_impl_trait(&mut self, _: &'ast TypeImplTrait) {
        self.is_opaque = true;
    }

    /// It can write an `impl Trait`.
    fn visit_type_macro(&mut self, it: &'ast TypeMacro) {
        self.is_opaque = true;
        visit::visit_type_macro(self, it);
    }

    fn visit_item_impl(&mut self, _: &'ast ItemImpl) {
        self.is_loud = true;
    }

    fn visit_item_extern_crate(&mut self, _: &'ast ItemExternCrate) {
        self.is_loud = true;
    }

    fn visit_attribute(&mut self, it: &'ast Attribute) {
        self.is_loud |= self.attributes.effects_of(&it.meta, false).is_loud();
    }

    fn visit_macro(&mut self, it: &'ast Macro) {
        self.is_loud |= is_loud(it.tokens.clone());
    }

    /// Something that `syn` does not understand.
    fn visit_token_stream(&mut self, _: &'ast TokenStream) {
        self.is_loud = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_private(function: &str) -> bool {
        let function: syn::ItemFn = syn::parse_str(function).unwrap();
        is_ours(&function.sig, &function.block, &Attributes::default())
    }

    #[test]
    fn a_function_that_others_only_call() {
        assert!(is_private("fn f(a: &str) -> Vec<u8> { a.bytes().map(|it| it + 1).collect() }"));
        assert!(is_private("fn f<'a>(a: &'a str) -> &'a str { a }"));
        assert!(is_private("unsafe extern \"C\" fn f(a: *const u8) { let _: Vec<u8> = vec![0; 3]; }"));
    }

    #[test]
    fn a_function_that_others_compile() {
        for signature in [
            "fn f<T>(t: T)",
            "fn f<const N: usize>()",
            "fn f(t: impl Copy)",
            "fn f() -> Vec<impl Copy>",
            "fn f(t: any!())",
            "fn f() -> Vec<make!(u8)>",
            "const fn f()",
            "async fn f()",
        ] {
            assert!(!is_private(&format!("{signature} {{}}")), "{signature}");
        }
    }

    #[test]
    fn what_goes_through_the_walls() {
        for inside in [
            "impl From<S> for u8 { fn from(_: S) -> u8 { 1 } }",
            "#[derive(Serialize)] struct S;",
            "#[macro_export] macro_rules! m { () => {} }",
            "#[no_mangle] fn g() {}",
            "#[unsafe(no_mangle)] fn g() {}",
            "#[link(name = \"z\")] extern \"C\" {}",
            "extern crate alloc;",
            "make! { impl Copy for S {} }",
            "make! { #[unsafe(no_mangle)] fn g() {} }",
            "macro_rules! m { () => { impl Copy for S {} } } m!();",
        ] {
            assert!(!is_private(&format!("fn f() {{ {inside} }}")), "{inside}");
        }
    }

    #[test]
    fn what_stays_inside() {
        for inside in [
            "#[derive(Clone)] struct S;",
            "#[allow(unused)] let a = 1;",
            "#[inline] fn g() {}",
            "static S: u8 = 1; use std::fmt; extern \"C\" { fn g(); }",
            "println!(\"{}\", used);",
            "let a = vec![[0; 3]];",
            "make! { #[cfg_attr(test, make)] fn g() {} }",
        ] {
            assert!(is_private(&format!("fn f() {{ {inside} }}")), "{inside}");
        }
    }
}
