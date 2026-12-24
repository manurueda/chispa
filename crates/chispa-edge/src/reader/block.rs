//! The pieces of an `impl`.

use std::iter;
use std::ops::Range;

use blake3::Hasher;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{ImplItem, ItemImpl, Type, Visibility};

use super::{Reader, is_public, reach};
use crate::body::is_seen_from_outside;
use crate::names::Name;
use crate::piece::Piece;
use crate::scope::Scope;
use crate::{cfg, nodes};

impl Reader<'_> {
    /// Each private thing is a piece. The rest is another one, which others need if they can have the type.
    ///
    /// `above` says how many there are above it in its module.
    pub(super) fn block(&self, it: &ItemImpl, above: &Hasher, scope: &Scope) -> Vec<Piece> {
        let is_whole = it.trait_.is_some() || self.effects(&it.attrs).is_handed;
        let is_compiled = |it: &&ImplItem| cfg::is_compiled(nodes::of_impl_item(it), false) != Some(false);
        let members: Vec<_> = it.items.iter().filter(is_compiled).collect();
        let private = members.iter().filter(|_| !is_whole).filter_map(|it| Some((it, self.private(it)?)));
        let private: Vec<_> = private.collect();
        let is_loud = is_seen_from_outside(self.attributes, |look| visit::visit_item_impl(look, it));
        let needs = if is_loud { Vec::new() } else { scope.needs(it) };

        let of_type = if let Type::Path(it) = &*it.self_ty { it.path.segments.last() } else { None };
        let in_type = of_type.map(|it| Name::all_in(&it.ident.to_string()));

        let whole = self.tokens.range(it.span());
        let front = whole.start..it.items.first().map_or(whole.end, |it| self.tokens.range(it.span()).start);
        let has_more = is_whole || members.len() > private.len();
        let piece = |ranges: &[Range<usize>]| self.piece(ranges, above, |look| look.visit_item_impl(it));
        let rest = has_more.then(|| piece(&without(whole, private.iter().map(|(it, _)| self.tokens.range(it.span())))));
        let private = private.iter().map(|(item, (name, visibility))| {
            let names = iter::once(*name).chain(in_type).collect();
            Piece { reach: reach(visibility), names, ..piece(&[front.clone(), self.tokens.range(item.span())]) }
        });
        rest.into_iter().chain(private).map(|it| Piece { needs: needs.clone(), ..it }).collect()
    }

    /// The name of something that others cannot get by themselves.
    fn private<'a>(&self, item: &'a ImplItem) -> Option<(Name, &'a Visibility)> {
        let (name, visibility) = match item {
            ImplItem::Const(it) => (&it.ident, &it.vis),
            ImplItem::Fn(it) => (&it.sig.ident, &it.vis),
            _ => return None,
        };
        let is_loud = is_seen_from_outside(self.attributes, |look| look.visit_impl_item(item));
        (!is_loud && !is_public(visibility)).then(|| (Name::word(&name.to_string()), visibility))
    }
}

/// What is left of a range without others, which are in order.
fn without(whole: Range<usize>, others: impl Iterator<Item = Range<usize>>) -> Vec<Range<usize>> {
    let (mut start, mut left) = (whole.start, Vec::new());
    for other in others {
        left.push(start..other.start);
        start = other.end;
    }
    left.push(start..whole.end);
    left
}
