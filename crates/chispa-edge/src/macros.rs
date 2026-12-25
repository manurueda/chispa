//! The macros that a file has and calls, and the crates that it names.

use std::collections::HashSet;

use proc_macro2::{Ident, Span, TokenStream};
use serde::{Deserialize, Serialize};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{File, Item, ItemExternCrate, ItemMacro, ItemUse};

use crate::attributes::Attributes;
use crate::body::{defines_macros, is_loud, passes_macro_rules};
use crate::mentions::calls;
use crate::names::Name;
use crate::nodes;
use crate::piece::Module;
use crate::places;
use crate::received::{KNOWN, always_writes, definitions, receivers, takes_apart, what_it_writes};
use crate::tokens::{Kind, Token, Tokens, View};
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
    /// It can define one, if somebody gives it the word `macro_rules`: `$word! name { ... }`.
    pub defines: bool,
    /// What it declares with `mod name;`, if it always writes the same.
    pub modules: Vec<Module>,
}

impl Macro {
    /// What a `use` gives another name.
    fn renamed(name: Name, target: Name) -> Self {
        Self { name, is_loud: false, takes_apart: false, calls: vec![target], defines: false, modules: Vec::new() }
    }

    /// Whether it is one of those that have some names.
    pub fn is_in(&self, names: &HashSet<Name>) -> bool {
        names.contains(&self.name) || names.contains(&Name::everything())
    }

    /// Whether it can call one of those that have some names.
    pub fn leads_to(&self, names: &HashSet<Name>) -> bool {
        !names.is_empty() && self.calls.iter().any(|it| names.contains(it) || *it == Name::everything())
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
    /// Some macro receives the word `macro_rules` alone.
    pub passes_macro_rules: bool,
}

impl<'a> Look<'a> {
    pub fn new(file: &File, tokens: &'a Tokens, view: View) -> Self {
        let (heads, macros, receivers, imported) = Default::default();
        let (is_deep, passes_macro_rules) = (false, false);
        let mut look = Self { tokens, view, heads, macros, receivers, imported, is_deep, passes_macro_rules };
        look.visit_file(file);
        look
    }

    fn seen(&self, span: Span) -> Vec<&'a Token> {
        self.tokens.seen(self.tokens.range(span), self.view).collect()
    }

    fn define(&mut self, name: &Ident, rules: TokenStream) {
        let tokens = Tokens::new(rules.clone()).expect("a macro is not deeper than its file");
        let words: Vec<_> = tokens.seen(tokens.all(), self.view).collect();
        let any = after_what_it_receives(&words).any(|it| it.text != "=").then(Name::everything);
        self.macros.push(Macro {
            name: Name::call(&name.to_string()),
            is_loud: is_loud(what_it_writes(rules.clone())),
            takes_apart: takes_apart(rules.clone(), &words),
            calls: calls(&words).map(Name::call).chain(any).collect(),
            defines: after_what_it_receives(&words).any(|it| it.kind == Kind::Word || it.text == "$"),
            modules: always_writes(rules).map(|it| places::in_macro(it.stream())).unwrap_or_default(),
        });
    }

    /// Some code that a macro receives or writes, with all that it says between two places.
    fn passed(&mut self, code: TokenStream, span: Span) {
        self.passes_macro_rules |= passes_macro_rules(code.clone());
        if !defines_macros(code.clone()) {
            return;
        }
        let (Some(macros), Some(receivers)) = (definitions(code), receivers(&self.seen(span))) else {
            self.is_deep = true;
            return;
        };
        self.receivers.extend(receivers);
        macros.into_iter().for_each(|(name, rules)| self.define(&name, rules.stream()));
    }
}

impl<'ast> Visit<'ast> for Look<'_> {
    fn visit_item(&mut self, it: &'ast Item) {
        if self.tokens.has(it.span(), self.view) {
            // An attribute that can be a macro can change the definitions that are in what it is on.
            let is_handed = Attributes::default().effects(nodes::of_item(it), false).is_handed;
            self.is_deep |= is_handed && has_definitions(&self.seen(it.span()));
            visit::visit_item(self, it);
        }
    }

    fn visit_item_use(&mut self, it: &'ast ItemUse) {
        for import in imports(it) {
            let target = Name::call(import.target());
            self.heads.extend((import.path.len() == 1).then(|| Name::word(import.target())));
            // If it is a macro, to call it by its new name is to call it.
            if let Some(name) = import.name().filter(|_| import.is_renamed()).map(Name::call) {
                self.macros.push(Macro::renamed(name, target));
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
        match always_writes(it.mac.tokens.clone()) {
            Some(all) => self.passed(all.stream(), all.span()),
            // What is in one that it writes can come from whoever calls it.
            None => {
                self.is_deep |= defines_macros(it.mac.tokens.clone());
                self.passes_macro_rules |= passes_macro_rules(it.mac.tokens.clone());
            }
        }
    }

    fn visit_macro(&mut self, it: &'ast syn::Macro) {
        if self.tokens.has(it.span(), self.view) {
            self.passed(it.tokens.clone(), it.span());
        }
    }
}

/// Whether some code of Rust defines a macro, and does not only have the word: a field can have that name.
fn has_definitions(code: &[&Token]) -> bool {
    code.windows(2).any(|it| it[0].text == "macro_rules" && it[1].text == "!")
}

/// What follows the `!` where a macro puts it after something that it receives: `$name!(...)`, `$($path)::*!(...)`.
fn after_what_it_receives<'a>(rules: &'a [&Token]) -> impl Iterator<Item = &'a Token> {
    let received = rules.windows(4).filter(|it| {
        let [before, end, sign] = [0, 1, 2].map(|at| it[at].text.as_str());
        let is_received = before == "$" || [")", ":"].contains(&before) && ["*", "+", "?"].contains(&end);
        is_received && sign == "!"
    });
    received.map(|it| it[3])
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
