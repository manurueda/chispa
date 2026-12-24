//! The macros that a file has and calls, and the crates that it names.

use proc_macro2::{TokenStream, TokenTree};
use serde::{Deserialize, Serialize};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{File, Item, ItemMacro, ItemUse};

use crate::body::is_loud;
use crate::mentions::calls;
use crate::names::Name;
use crate::tokens::{Token, Tokens, View};
use crate::uses::imports;

/// A macro of this crate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Macro {
    pub name: Name,
    /// It can write something that others find.
    pub is_loud: bool,
    pub calls: Vec<Name>,
}

/// Goes through what a view has of a file.
pub(crate) struct Look<'a> {
    tokens: &'a Tokens,
    view: View,
    /// `use a;` can be a crate.
    pub heads: Vec<Name>,
    pub macros: Vec<Macro>,
    /// A macro writes or receives the definition of another one.
    pub is_deep: bool,
}

impl<'a> Look<'a> {
    pub fn new(file: &File, tokens: &'a Tokens, view: View) -> Self {
        let mut look = Self { tokens, view, heads: Vec::new(), macros: Vec::new(), is_deep: false };
        look.visit_file(file);
        look
    }
}

impl<'ast> Visit<'ast> for Look<'_> {
    fn visit_item(&mut self, it: &'ast Item) {
        if self.tokens.has(it.span(), self.view) {
            visit::visit_item(self, it);
        }
    }

    fn visit_item_use(&mut self, it: &'ast ItemUse) {
        for import in imports(it) {
            let target = Name::call(import.target());
            self.heads.extend((import.path.len() == 1).then(|| Name::word(import.target())));
            // If it is a macro, to call it by its new name is to call it.
            if let Some(name) = import.name().filter(|_| import.is_renamed()) {
                self.macros.push(Macro { name: Name::call(name), is_loud: false, calls: vec![target] });
            }
        }
    }

    fn visit_item_macro(&mut self, it: &'ast ItemMacro) {
        if let Some(name) = &it.ident {
            let tokens = Tokens::new(it.mac.tokens.clone()).expect("a macro is not deeper than its file");
            let calls = calls(&tokens.seen(tokens.all(), self.view).collect::<Vec<_>>()).map(Name::call).collect();
            let is_loud = is_loud(it.mac.tokens.clone());
            self.macros.push(Macro { name: Name::call(&name.to_string()), is_loud, calls });
        }
        self.visit_macro(&it.mac);
    }

    fn visit_macro(&mut self, it: &'ast syn::Macro) {
        self.is_deep |= self.tokens.has(it.span(), self.view) && defines_macros(it.tokens.clone());
    }
}

fn defines_macros(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|it| match it {
        TokenTree::Group(it) => defines_macros(it.stream()),
        TokenTree::Ident(it) => it == "macro_rules",
        _ => false,
    })
}

/// The macros that are called anywhere but between the items of a module.
pub(crate) fn calls_inside(items: &[Item], tokens: &Tokens) -> Vec<Name> {
    let inside = |item: &Item| match item {
        Item::Macro(_) => Vec::new(),
        Item::Mod(it) => it.content.iter().flat_map(|(_, items)| calls_inside(items, tokens)).collect(),
        _ => {
            let seen: Vec<&Token> = tokens.seen(tokens.range(item.span()), View::Normal).collect();
            calls(&seen).map(Name::call).collect()
        }
    };
    items.iter().flat_map(inside).collect()
}
