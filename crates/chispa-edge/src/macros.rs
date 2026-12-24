//! The macros that a file has and calls, and the crates that it names.

use std::collections::HashSet;

use proc_macro2::{Ident, Span, TokenStream};
use serde::{Deserialize, Serialize};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{File, Item, ItemExternCrate, ItemMacro, ItemUse};

use crate::attributes::Attributes;
use crate::body::{defines_macros, is_loud};
use crate::mentions::calls;
use crate::names::Name;
use crate::nodes;
use crate::received::{KNOWN, definitions, receivers, takes_apart};
use crate::tokens::{Token, Tokens, View};
use crate::uses::{What, imports};

/// A macro of this crate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Macro {
    pub name: Name,
    /// It can write something that others find.
    pub is_loud: bool,
    /// It could write something else than the definition that it receives.
    pub takes_apart: bool,
    /// If one of them has a name that it receives, it can be any.
    pub calls: Vec<Name>,
}

impl Macro {
    /// Whether it is one of those that have some names.
    pub fn is_in(&self, names: &HashSet<Name>) -> bool {
        names.contains(&self.name) || names.contains(&Name::everything())
    }
}

/// Goes through what a view has of a file.
pub(crate) struct Look<'a> {
    tokens: &'a Tokens,
    view: View,
    /// `use a;` can be a crate.
    pub heads: Vec<Name>,
    pub macros: Vec<Macro>,
    /// Those that receive the definition of another one.
    pub receivers: Vec<Name>,
    /// What can be a macro of another crate, and the crates that bring all that they have.
    pub imported: Vec<Name>,
    /// There is a macro and we do not see its definition.
    pub is_deep: bool,
}

impl<'a> Look<'a> {
    pub fn new(file: &File, tokens: &'a Tokens, view: View) -> Self {
        let (heads, macros, receivers, imported) = Default::default();
        let mut look = Self { tokens, view, heads, macros, receivers, imported, is_deep: false };
        look.visit_file(file);
        look
    }

    fn seen(&self, span: Span) -> Vec<&'a Token> {
        self.tokens.seen(self.tokens.range(span), self.view).collect()
    }

    fn define(&mut self, name: &Ident, rules: TokenStream) {
        let tokens = Tokens::new(rules.clone()).expect("a macro is not deeper than its file");
        let words: Vec<_> = tokens.seen(tokens.all(), self.view).collect();
        let any = calls_what_it_receives(&words).then(Name::everything);
        self.macros.push(Macro {
            name: Name::call(&name.to_string()),
            is_loud: is_loud(rules.clone()),
            takes_apart: takes_apart(rules, &words),
            calls: calls(&words).map(Name::call).chain(any).collect(),
        });
    }
}

impl<'ast> Visit<'ast> for Look<'_> {
    fn visit_item(&mut self, it: &'ast Item) {
        if self.tokens.has(it.span(), self.view) {
            // An attribute that can be a macro can change the definitions that are in what it is on.
            let is_handed = Attributes::default().effects(nodes::of_item(it), false).is_handed;
            self.is_deep |= is_handed && self.seen(it.span()).iter().any(|it| it.text == "macro_rules");
            visit::visit_item(self, it);
        }
    }

    fn visit_item_use(&mut self, it: &'ast ItemUse) {
        for import in imports(it) {
            let target = Name::call(import.target());
            self.heads.extend((import.path.len() == 1).then(|| Name::word(import.target())));
            // If it is a macro, to call it by its new name is to call it.
            if let Some(name) = import.name().filter(|_| import.is_renamed()).map(Name::call) {
                self.macros.push(Macro { name, is_loud: false, takes_apart: false, calls: vec![target] });
            }
            if !KNOWN.contains(&import.start()) {
                self.imported.push(if import.what == What::All { Name::all_in(import.start()) } else { target });
            }
        }
    }

    fn visit_item_extern_crate(&mut self, it: &'ast ItemExternCrate) {
        let name = it.ident.to_string();
        let brings_macros =
            !KNOWN.contains(&name.as_str()) && self.seen(it.span()).iter().any(|it| it.text == "macro_use");
        self.imported.extend(brings_macros.then(|| Name::all_in(&name)));
    }

    fn visit_item_macro(&mut self, it: &'ast ItemMacro) {
        let Some(name) = &it.ident else { return self.visit_macro(&it.mac) };
        self.define(name, it.mac.tokens.clone());
        // What is in one that it writes can come from whoever calls it.
        self.is_deep |= defines_macros(it.mac.tokens.clone());
    }

    fn visit_macro(&mut self, it: &'ast syn::Macro) {
        if !self.tokens.has(it.span(), self.view) || !defines_macros(it.tokens.clone()) {
            return;
        }
        let receivers = receivers(&self.seen(it.span()));
        let (Some(macros), Some(receivers)) = (definitions(it.tokens.clone()), receivers) else {
            self.is_deep = true;
            return;
        };
        self.receivers.extend(receivers);
        macros.into_iter().for_each(|(name, rules)| self.define(&name, rules.stream()));
    }
}

/// Whether a macro calls one whose name it receives: `$name!(...)`, `$($path)::*!(...)`.
fn calls_what_it_receives(rules: &[&Token]) -> bool {
    rules.windows(4).any(|it| {
        let [before, end, sign, after] = [0, 1, 2, 3].map(|at| it[at].text.as_str());
        let is_received = before == "$" || [")", ":"].contains(&before) && ["*", "+", "?"].contains(&end);
        is_received && sign == "!" && after != "="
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
