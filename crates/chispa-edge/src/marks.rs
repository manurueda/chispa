//! Goes through a file and says of each token who does not need it.
//!
//! What stays without a mark counts, so whatever we do not understand counts.

use std::mem;

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Arm, Attribute, Block, Field, FieldValue, File, ForeignItem, ImplItem, ImplItemFn, Item, ItemFn, ItemImpl};
use syn::{Macro, Signature, Stmt, TraitItem, Variant};

use crate::attributes::{self, Attributes};
use crate::body;
use crate::tokens::{Kind, Tokens, View};
use crate::{cfg, nodes};

pub(crate) fn mark(file: &File, attributes: &Attributes, tokens: &mut Tokens) {
    let is_tested = attributes::has_examples(&file.attrs);
    let mut marker = Marker { attributes, tokens, is_handed: false, is_generic: false, is_tested, documented: None };
    let whole = marker.tokens.all();
    marker.leave_out_if_not_compiled(&file.attrs, whole);
    marker.visit_file(file);
}

struct Marker<'a> {
    attributes: &'a Attributes,
    tokens: &'a mut Tokens,
    /// We are inside something that a macro receives.
    is_handed: bool,
    /// We are inside an `impl` with type parameters, and others compile the functions.
    is_generic: bool,
    /// The documentation of where we are has code.
    is_tested: bool,
    /// Where the last documentation ended.
    documented: Option<usize>,
}

impl Marker<'_> {
    /// Marks something that has attributes, and then what is in it.
    fn node(&mut self, node: &impl Spanned, attributes: &[Attribute], inside: impl FnOnce(&mut Self)) {
        let was_handed = self.is_handed;
        let was_tested = mem::replace(&mut self.is_tested, attributes::has_examples(attributes));
        self.documented = None;
        if !was_handed && !attributes.is_empty() {
            let range = self.tokens.range(node.span());
            self.leave_out_if_not_compiled(attributes, range.clone());
            self.is_handed = [true, false].iter().any(|it| self.attributes.effects(attributes, *it).is_handed);
            if self.is_handed {
                self.tokens.hand(range);
            }
        }
        inside(self);
        self.is_tested = was_tested;
        self.is_handed = was_handed;
    }

    fn leave_out_if_not_compiled(&mut self, attributes: &[Attribute], mut range: std::ops::Range<usize>) {
        // The comma that follows a field or a variant goes with it.
        range.end +=
            usize::from(self.tokens.list(range.end..self.tokens.all().end).first().is_some_and(|it| it.text == ","));
        if cfg::is_compiled(attributes, true) == Some(false) {
            self.tokens.leave_out(range.clone(), &[View::Tests]);
        }
        if cfg::is_compiled(attributes, false) == Some(false) {
            self.tokens.leave_out(range, &[View::Normal, View::Outside]);
        }
    }

    fn body(&mut self, attributes: &[Attribute], signature: &Signature, block: &Block) {
        let effects = self.attributes.effects(attributes, false);
        let is_ours = !self.is_handed && !self.is_generic && !effects.shares_body;
        if is_ours && body::is_ours(signature, block, self.attributes) {
            self.tokens.leave_out(self.tokens.range(block.span()), &[View::Outside]);
        }
    }

    /// Changing what a comment says changes nothing for rustc. That there is one does, because of lints such as
    /// `missing_docs`, so what is before the text stays in the first line.
    fn documentation(&mut self, attribute: &Attribute) {
        let range = self.tokens.range(attribute.span());
        self.tokens.leave_out(range.clone(), &[View::Outside]);
        let text = range.clone().rfind(|it| self.tokens.list(*it..it + 1)[0].kind == Kind::Text);
        let rest =
            if self.documented == Some(range.start) { range.clone() } else { text.map_or(0..0, |it| it..range.end) };
        if self.is_tested {
            self.tokens.test(rest);
        } else {
            self.tokens.leave_out(rest, &[View::Tests, View::Normal]);
        }
        self.documented = Some(range.end);
    }

    fn within(&mut self, is_generic: bool, inside: impl FnOnce(&mut Self)) {
        let was_generic = mem::replace(&mut self.is_generic, is_generic);
        inside(self);
        self.is_generic = was_generic;
    }
}

impl<'ast> Visit<'ast> for Marker<'_> {
    fn visit_item(&mut self, it: &'ast Item) {
        self.node(it, nodes::of_item(it), |me| visit::visit_item(me, it));
    }

    fn visit_impl_item(&mut self, it: &'ast ImplItem) {
        self.node(it, nodes::of_impl_item(it), |me| visit::visit_impl_item(me, it));
    }

    fn visit_trait_item(&mut self, it: &'ast TraitItem) {
        self.node(it, nodes::of_trait_item(it), |me| visit::visit_trait_item(me, it));
    }

    fn visit_foreign_item(&mut self, it: &'ast ForeignItem) {
        self.node(it, nodes::of_foreign_item(it), |me| visit::visit_foreign_item(me, it));
    }

    fn visit_stmt(&mut self, it: &'ast Stmt) {
        self.node(it, nodes::of_statement(it), |me| visit::visit_stmt(me, it));
    }

    fn visit_field(&mut self, it: &'ast Field) {
        self.node(it, &it.attrs, |me| visit::visit_field(me, it));
    }

    fn visit_variant(&mut self, it: &'ast Variant) {
        self.node(it, &it.attrs, |me| visit::visit_variant(me, it));
    }

    fn visit_arm(&mut self, it: &'ast Arm) {
        self.node(it, &it.attrs, |me| visit::visit_arm(me, it));
    }

    fn visit_field_value(&mut self, it: &'ast FieldValue) {
        self.node(it, &it.attrs, |me| visit::visit_field_value(me, it));
    }

    fn visit_item_fn(&mut self, it: &'ast ItemFn) {
        self.body(&it.attrs, &it.sig, &it.block);
        visit::visit_item_fn(self, it);
    }

    fn visit_impl_item_fn(&mut self, it: &'ast ImplItemFn) {
        self.body(&it.attrs, &it.sig, &it.block);
        visit::visit_impl_item_fn(self, it);
    }

    fn visit_item_impl(&mut self, it: &'ast ItemImpl) {
        self.within(body::is_generic(&it.generics), |me| visit::visit_item_impl(me, it));
    }

    fn visit_macro(&mut self, it: &'ast Macro) {
        if !self.is_handed {
            self.tokens.hand(self.tokens.range(it.span()));
        }
    }

    fn visit_attribute(&mut self, it: &'ast Attribute) {
        if self.is_handed {
            return;
        }
        if attributes::is_documentation(&it.meta) {
            self.documentation(it);
        } else if attributes::is_ours(&it.meta) {
            self.tokens.leave_out(self.tokens.range(it.span()), &[View::Outside]);
        }
    }

    /// Something that `syn` does not understand.
    fn visit_token_stream(&mut self, it: &'ast proc_macro2::TokenStream) {
        self.tokens.hand(self.tokens.range(it.span()));
    }
}
