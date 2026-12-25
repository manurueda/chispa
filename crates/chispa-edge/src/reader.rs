//! Cuts a file into pieces.

mod block;
mod hiding;
mod import;
mod written;

use std::ops::Range;

use blake3::Hasher;
use chispa_store::Digest;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{Attribute, File, Item, ItemMod, TraitItem, Visibility};

use crate::attributes::{Attributes, Effects};
use crate::body::is_seen_from_outside;
use crate::mentions::mentions;
use crate::names::Name;
use crate::piece::{Kind, Module, Piece, Reach};
use crate::scope::Scope;
use crate::tokens::{Token, Tokens, View};
use crate::uses::has_star;
use crate::{cfg, nodes, places, traits};

pub(crate) struct Reader<'a> {
    pub attributes: &'a Attributes,
    pub tokens: &'a Tokens,
}

impl Reader<'_> {
    /// A file is a module. It gets its name from whoever declares it.
    pub fn file(&self, file: &File) -> Module {
        let mut module = places::module("", true, &file.attrs, self.said_by(&file.attrs));
        self.fill(&mut module, &file.items);
        module
    }

    fn declared(&self, it: &ItemMod, around: &Module) -> Module {
        let header = seal(&[self.tokens.digest(self.header(it), View::Outside), self.said_by(&it.attrs)]);
        let mut module = places::declared(it, header);
        for (own, around) in module.is_compiled.iter_mut().zip(around.is_compiled) {
            *own = cfg::and(*own, around);
        }
        if let Some((_, items)) = &it.content {
            self.fill(&mut module, items);
        }
        module
    }

    fn fill(&self, module: &mut Module, items: &[Item]) {
        let declared =
            items.iter().filter_map(|it| if let Item::Mod(it) = it { Some(self.declared(it, module)) } else { None });
        module.modules = declared.collect();
        if module.is_compiled[1] == Some(false) {
            return;
        }
        let is_compiled = |it: &&Item| cfg::is_compiled(nodes::of_item(it), false) != Some(false);
        let items: Vec<_> = items.iter().filter(is_compiled).collect();
        let scope = Scope::new(&items, self.attributes);
        let mut blocks = Hasher::new();
        for item in &items {
            match item {
                Item::Impl(it) => {
                    module.pieces.extend(self.block(it, &blocks, &scope));
                    // rustc numbers them, and the numbers are part of the names that others link to.
                    blocks.update(self.said_by(&it.attrs).to_string().as_bytes());
                }
                Item::Use(it) => self.uses(it, &scope, module),
                Item::Macro(it) if it.ident.is_none() => self.written(item, module),
                _ => self.item(item, &scope, module),
            }
        }
        module.pieces.extend(self.numbers(&items, blocks));
        module.pieces.extend(self.hides_items(&items));
        module.pieces.push(self.hides_traits(&items));
        // A private name can hide what another module gets from here with this `*`.
        let shows =
            |it: &&Item| matches!(it, Item::Use(it) if !matches!(it.vis, Visibility::Inherited) && has_star(it));
        if items.iter().any(shows) {
            let private = module.pieces.iter_mut().filter(|it| it.reach == Reach::FromInside);
            private.for_each(|it| it.reach = Reach::ByName);
        }
    }

    /// An item that is a piece by itself.
    fn item(&self, item: &Item, scope: &Scope, module: &mut Module) {
        let effects = self.effects(nodes::of_item(item));
        let is_loud = match item {
            Item::Macro(_) | Item::Mod(_) => effects.is_loud(),
            _ => is_seen_from_outside(self.attributes, |look| look.visit_item(item)),
        };
        let mut piece = match item {
            Item::Mod(it) if !effects.is_handed => self.piece(&[self.header(it)], &Hasher::new(), |_| {}),
            _ => self.whole(item),
        };
        if let Some((name, visibility)) = nodes::name(item).filter(|(name, _)| *name != "_") {
            piece.reach = if is_loud { Reach::Always } else { reach(visibility) };
            piece.names.push(Name::word(&name.to_string()));
        }
        match item {
            Item::Mod(_) => {
                piece.kind = Kind::AModule;
                piece.reach = if scope.has_macros { Reach::Always } else { piece.reach };
                piece.mentions.extend(effects.is_handed.then(Name::everything));
            }
            Item::Macro(_) => {
                piece.reach = if is_loud { Reach::Always } else { Reach::ByName };
                piece.kind = Kind::Macro;
                piece.mentions.extend(self.opened(item));
            }
            Item::Trait(it) => piece.names.extend(it.items.iter().map(member)),
            _ => {}
        }
        module.pieces.push(piece);
    }

    fn whole(&self, item: &Item) -> Piece {
        self.piece(&[self.tokens.range(item.span())], &Hasher::new(), |look| look.visit_item(item))
    }

    /// Some tokens, which come after `above`. `visit` looks at their syntax tree.
    pub fn piece(&self, ranges: &[Range<usize>], above: &Hasher, visit: impl FnOnce(&mut traits::Look)) -> Piece {
        let mut says = above.clone();
        ranges.iter().for_each(|it| self.tokens.write(it.clone(), View::Outside, &mut says));
        let mut look = traits::Look { tokens: self.tokens, found: false };
        visit(&mut look);
        let seen: Vec<&Token> = ranges.iter().flat_map(|it| self.tokens.seen(it.clone(), View::Outside)).collect();
        let kind = if look.found { Kind::UsesTraits } else { Kind::Code };
        Piece { kind, mentions: mentions(&seen), ..Piece::new(&says) }
    }

    /// What is in front of the items of a module.
    fn header(&self, it: &ItemMod) -> Range<usize> {
        let whole = self.tokens.range(it.span());
        let end = it.content.as_ref().map_or(whole.end, |(brace, _)| self.tokens.range(brace.span.open()).start);
        whole.start..end
    }

    fn effects(&self, attributes: &[Attribute]) -> Effects {
        self.attributes.effects(attributes, false)
    }

    /// What attributes say to others, wherever they are.
    fn said_by(&self, attributes: &[Attribute]) -> Digest {
        let theirs = attributes.iter().filter(|it| self.tokens.has(it.span(), View::Outside));
        let digests = theirs.map(|it| self.tokens.digest(self.tokens.range(it.span()), View::Outside));
        seal(&digests.collect::<Vec<_>>())
    }
}

/// One digest made of several.
pub(crate) fn seal(parts: &[Digest]) -> Digest {
    let mut hasher = Hasher::new();
    parts.iter().for_each(|it| _ = hasher.update(it.to_string().as_bytes()));
    hasher.into()
}

pub(crate) fn is_public(visibility: &Visibility) -> bool {
    matches!(visibility, Visibility::Public(_))
}

fn reach(visibility: &Visibility) -> Reach {
    match visibility {
        Visibility::Public(_) => Reach::WithModule,
        Visibility::Restricted(_) => Reach::ByName,
        Visibility::Inherited => Reach::FromInside,
    }
}

/// The name of something in a trait. Who writes it uses the trait, and does not say so.
fn member(item: &TraitItem) -> Name {
    let name = match item {
        TraitItem::Const(it) => &it.ident,
        TraitItem::Fn(it) => &it.sig.ident,
        TraitItem::Type(it) => &it.ident,
        _ => return Name::unknown(),
    };
    Name::word(&name.to_string())
}
