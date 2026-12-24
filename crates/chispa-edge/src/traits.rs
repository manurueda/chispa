//! Whether some code could mean something else if its module imported another trait.

use proc_macro2::{Span, TokenStream};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Block, ExprMethodCall, ExprPath, Macro, Meta};

use crate::tokens::{Kind, Token, Tokens, View};

/// Looks for what a trait can answer: `it.name()` and `Type::name`.
///
/// A macro of another crate can write that too, but whoever wrote it did not know what we import, so it does not
/// depend on it. What counts is what the macro receives. The exception is `write!` and those that call it, such as
/// `writedoc!`: it calls `it.write_fmt()`, and there are two traits for that.
pub(crate) struct Look<'a> {
    pub tokens: &'a Tokens,
    pub found: bool,
}

impl Look<'_> {
    /// A macro receives this.
    fn receives(&mut self, code: Span) {
        let tokens: Vec<&Token> = self.tokens.seen(self.tokens.range(code), View::Outside).collect();
        self.found |= tokens.windows(2).any(|it| match (it[0].text.as_str(), it[1].text.as_str()) {
            (".", _) => it[1].kind == Kind::Word,
            (name, "!") => is_write(name),
            two => two == (":", ":"),
        });
    }
}

fn is_write(name: &str) -> bool {
    name.starts_with("write")
}

impl<'ast> Visit<'ast> for Look<'_> {
    fn visit_expr_method_call(&mut self, _: &'ast ExprMethodCall) {
        self.found = true;
    }

    fn visit_expr_path(&mut self, it: &'ast ExprPath) {
        self.found |= it.qself.is_some() || it.path.segments.len() > 1;
    }

    fn visit_macro(&mut self, it: &'ast Macro) {
        self.found |= it.path.segments.last().is_some_and(|it| is_write(&it.ident.to_string()));
        self.receives(it.tokens.span());
    }

    fn visit_attribute(&mut self, it: &'ast Attribute) {
        let code = match &it.meta {
            Meta::List(it) if !it.path.is_ident("derive") => it.tokens.span(),
            Meta::NameValue(it) => it.value.span(),
            _ => return,
        };
        self.receives(code);
        // Some take code as a text: `#[serde(default = "Type::name")]`.
        let is_code = |it: &Token| it.kind == Kind::Text && ["::", "self."].iter().any(|sign| it.text.contains(sign));
        self.found |= self.tokens.seen(self.tokens.range(code), View::Outside).any(is_code);
    }

    /// Something that `syn` does not understand.
    fn visit_token_stream(&mut self, _: &'ast TokenStream) {
        self.found = true;
    }

    fn visit_block(&mut self, it: &'ast Block) {
        if self.tokens.has(it.span(), View::Outside) {
            visit::visit_block(self, it);
        }
    }
}
