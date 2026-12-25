//! Where the items of each module are.

use chispa_store::Digest;
use proc_macro2::{TokenStream, TokenTree};
use syn::{Attribute, Expr, ExprLit, ItemMod, Lit, Meta, Visibility};

use crate::attributes::conditional;
use crate::cfg;
use crate::piece::{Module, Place};

/// A module with nothing in it yet.
pub(crate) fn module(name: &str, is_public: bool, attributes: &[Attribute], header: Digest) -> Module {
    Module {
        name: name.strip_prefix("r#").unwrap_or(name).to_owned(),
        is_public,
        header,
        is_compiled: [true, false].map(|is_test| cfg::is_compiled(attributes, is_test)),
        place: Place::Here(None),
        stars: Vec::new(),
        modules: Vec::new(),
        calls: Vec::new(),
        pieces: Vec::new(),
    }
}

pub(crate) fn declared(it: &ItemMod, header: Digest) -> Module {
    let is_public = matches!(it.vis, Visibility::Public(_));
    let paths: Vec<_> = it.attrs.iter().flat_map(|it| paths(&it.meta)).collect();
    // One without a condition decides.
    let is_usual = !it.attrs.iter().any(|it| it.path().is_ident("path"));
    let place = match it.content {
        Some(_) => Place::Here(paths.into_iter().next()),
        None => Place::File { paths, is_usual },
    };
    Module { place, ..module(&it.ident.to_string(), is_public, &it.attrs, header) }
}

/// The modules that a macro declares, if it is with `mod name;`. The macro decides whether rustc compiles them.
pub(crate) fn in_macro(tokens: TokenStream) -> Vec<Module> {
    let trees: Vec<_> = tokens.into_iter().collect();
    let inside =
        trees.iter().filter_map(|it| if let TokenTree::Group(it) = it { Some(in_macro(it.stream())) } else { None });
    let mut modules: Vec<_> = inside.flatten().collect();
    for three in trees.windows(3) {
        if let [TokenTree::Ident(word), TokenTree::Ident(name), TokenTree::Punct(_)] = three
            && word == "mod"
        {
            let place = Place::File { paths: Vec::new(), is_usual: true };
            let module = module(&name.to_string(), true, &[], Digest::of(b"macro"));
            modules.push(Module { place, is_compiled: [None; 2], ..module });
        }
    }
    modules
}

/// What `#[path = "..."]` says, also inside of a `#[cfg_attr(...)]`.
fn paths(meta: &Meta) -> Vec<String> {
    if let Some((_, inside)) = conditional(meta) {
        return inside.iter().flat_map(paths).collect();
    }
    match meta {
        Meta::NameValue(it) if it.path.is_ident("path") => match &it.value {
            Expr::Lit(ExprLit { lit: Lit::Str(text), .. }) => vec![text.value()],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}
