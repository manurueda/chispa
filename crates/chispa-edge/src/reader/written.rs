//! What macros write, which we do not see.

use blake3::Hasher;
use proc_macro2::Group;
use syn::Item;
use syn::spanned::Spanned;

use super::Reader;
use crate::body::is_generic;
use crate::names::Name;
use crate::piece::{self, Module, Piece};
use crate::received::definitions;
use crate::tokens::{Kind, View};
use crate::{nodes, places};

impl Reader<'_> {
    /// A call to a macro between the items of a module.
    pub(super) fn written(&self, item: &Item, module: &mut Module) {
        let mut piece = self.whole(item);
        piece.mentions.extend(self.opened(item));
        module.pieces.push(piece);
        if let Item::Macro(it) = item {
            module.modules.extend(places::in_macro(it.mac.tokens.clone()));
            let name = it.mac.path.segments.last().filter(|_| it.mac.tokens.is_empty());
            module.calls.extend(name.map(|it| Name::call(&it.ident.to_string())));
            let macros = definitions(it.mac.tokens.clone()).unwrap_or_default();
            module.pieces.extend(macros.iter().map(|(_, rules)| self.received(rules)));
        }
    }

    /// The definition of a macro that another one receives. All that it says is in the piece of the call, but what it
    /// mentions is looked for wherever somebody calls it.
    fn received(&self, rules: &Group) -> Piece {
        Piece { kind: piece::Kind::Macro, ..self.piece(&[self.tokens.range(rules.span())], &Hasher::new(), |_| {}) }
    }

    /// A macro can write `pub use module::*`, so others can get to every module that it has the name of.
    pub(super) fn opened(&self, item: &Item) -> Vec<Name> {
        let words = self.tokens.seen(self.tokens.range(item.span()), View::Outside).filter(|it| it.kind == Kind::Word);
        words.map(|it| Name::public_in(&it.text)).collect()
    }

    /// rustc numbers the `impl` blocks that macros write after all the others, which are `blocks`, and the numbers
    /// are part of the names that others link to. Those that the standard library writes do not matter by
    /// themselves: they only have `#[inline]` functions, which everybody compiles again. But if the type is generic, a
    /// crate can use the copy that another one has.
    pub(super) fn numbers(&self, items: &[&Item], blocks: Hasher) -> Option<Piece> {
        let (mut above, mut last) = (blocks, None);
        for item in items {
            let effects = self.effects(nodes::of_item(item));
            if effects.is_handed || matches!(item, Item::Macro(it) if it.ident.is_none()) {
                above.update(b"macro");
                last = Some(above.clone());
            } else if effects.derives {
                above.update(self.said_by(nodes::of_item(item)).to_string().as_bytes());
                if nodes::generics(item).is_some_and(is_generic) {
                    last = Some(above.clone());
                }
            }
        }
        last.map(|it| Piece::new(&it))
    }
}
