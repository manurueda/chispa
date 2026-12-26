//! The pieces of a `use`.

use blake3::Hasher;
use syn::ItemUse;
use syn::spanned::Spanned;

use super::{Reader, is_public, reach};
use crate::names::Name;
use crate::piece::{Module, Piece, Reach};
use crate::scope::Scope;
use crate::tokens::View;
use crate::uses::{Import, What, imports};

impl Reader<'_> {
    /// One for each name, so that a new one does not touch the others.
    pub(super) fn uses(&self, it: &ItemUse, scope: &Scope, module: &mut Module) {
        let start = self.tokens.range(it.span()).start;
        let front = self.tokens.digest(start..self.tokens.range(it.use_token.span()).start, View::Outside);
        let is_loud = self.effects(&it.attrs).is_loud();
        for import in imports(it) {
            let mut says = Hasher::new();
            says.update(front.to_string().as_bytes()).update(import.text().as_bytes());
            let is_certain = is_loud || import.what == What::All;
            module.pieces.push(Piece {
                kind: scope.kind(&import),
                reach: if is_certain { Reach::Always } else { reach(&it.vis) },
                // Nobody has to mention `as _`, or what comes with a `*`.
                names: import.name().map(Name::word).into_iter().collect(),
                mentions: mentions(&import, is_public(&it.vis), scope),
                ..Piece::new(&says)
            });
            if import.what == What::All {
                module.stars.push(import.path.iter().map(|it| Name::word(it)).collect());
            }
        }
    }
}

/// What somebody that uses it mentions too, without knowing.
fn mentions(import: &Import, is_public: bool, scope: &Scope) -> Vec<Name> {
    let (target, is_star) = (import.target(), import.what == What::All);
    let mut mentions: Vec<_> = import.path.iter().map(|it| Name::word(it)).collect();
    if is_public || import.is_renamed() {
        // It can be a module, and then others can get to what is in it.
        let is_named = !["self", "super"].contains(&target);
        mentions.push(if is_named { Name::public_in(target) } else { Name::everything() });
    }
    if import.is_renamed() {
        mentions.push(Name::all_in(target));
    }
    if is_public && is_star && !scope.is_local(import) {
        mentions.push(Name::others());
    }
    mentions
}
