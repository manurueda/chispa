//! The names that hide what comes with a `*`, which has less force than what a module has by itself.

use blake3::Hasher;
use syn::Item;

use super::{Reader, is_public};
use crate::names::Name;
use crate::nodes;
use crate::piece::{Kind, Piece, Reach};
use crate::uses::{has_star, imports};

impl Reader<'_> {
    /// All of them, if there is a `pub use module::*`. When it brings things of another crate, we do not know which
    /// ones.
    pub(super) fn hides_items(&self, items: &[&Item]) -> Option<Piece> {
        let shows_star = |it: &&Item| matches!(it, Item::Use(it) if is_public(&it.vis) && has_star(it));
        let piece = |says| Piece { needs: vec![Name::others()], ..Piece::new(&says) };
        items.iter().any(shows_star).then(|| piece(self.names(items.iter())))
    }

    /// The names that can hide a trait. Those of functions and values cannot.
    pub(super) fn hides_traits(&self, items: &[&Item]) -> Piece {
        let can_hide = |it: &&&Item| !matches!(it, Item::Const(_) | Item::Fn(_) | Item::Macro(_) | Item::Static(_));
        let says = self.names(items.iter().filter(can_hide));
        Piece { kind: Kind::Names, reach: Reach::FromInside, ..Piece::new(&says) }
    }

    /// The names that some items give, in any order, each one with its conditions.
    fn names<'a>(&self, items: impl Iterator<Item = &'a &'a Item>) -> Hasher {
        let names = items.flat_map(|item| {
            let names = match item {
                Item::Use(it) => imports(it).iter().filter_map(|it| it.name().map(Name::word)).collect(),
                _ => Vec::from_iter(nodes::name(item).map(|(name, _)| Name::word(&name.to_string()))),
            };
            let condition = self.said_by(nodes::of_item(item));
            names.into_iter().map(move |it| format!("{:?} {condition}", it.bytes()))
        });
        let mut names: Vec<_> = names.collect();
        names.sort_unstable();
        let mut hasher = Hasher::new();
        names.iter().for_each(|it| _ = hasher.update(it.as_bytes()));
        hasher
    }
}
