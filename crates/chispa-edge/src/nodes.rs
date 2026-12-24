//! Where each kind of thing keeps what all of them have. `syn` has a different structure for each one.

use proc_macro2::Ident;
use syn::{Attribute, Expr, ForeignItem, Generics, ImplItem, Item, Stmt, TraitItem, Visibility};

macro_rules! attributes {
    ($node:expr, $kind:ident: $($name:ident)*) => {
        match $node {
            $($kind::$name(it) => &it.attrs,)*
            _ => &[],
        }
    };
}

/// The attributes of an item.
pub(crate) fn of_item(item: &Item) -> &[Attribute] {
    attributes!(item, Item: Const Enum ExternCrate Fn ForeignMod Impl Macro Mod Static Struct Trait TraitAlias Type
        Union Use)
}

pub(crate) fn of_impl_item(item: &ImplItem) -> &[Attribute] {
    attributes!(item, ImplItem: Const Fn Macro Type)
}

pub(crate) fn of_trait_item(item: &TraitItem) -> &[Attribute] {
    attributes!(item, TraitItem: Const Fn Macro Type)
}

pub(crate) fn of_foreign_item(item: &ForeignItem) -> &[Attribute] {
    attributes!(item, ForeignItem: Fn Macro Static Type)
}

/// The attributes of a statement. If it is an item, they are the item's.
pub(crate) fn of_statement(statement: &Stmt) -> &[Attribute] {
    match statement {
        Stmt::Local(it) => &it.attrs,
        Stmt::Macro(it) => &it.attrs,
        Stmt::Expr(it, _) => of_expression(it),
        Stmt::Item(_) => &[],
    }
}

fn of_expression(expression: &Expr) -> &[Attribute] {
    attributes!(expression, Expr: Array Assign Async Await Binary Block Break Call Cast Closure Const Continue Field
        ForLoop Group If Index Infer Let Lit Loop Macro Match MethodCall Paren Path Range RawAddr Reference Repeat
        Return Struct Try TryBlock Tuple Unary Unsafe While Yield)
}

/// The parameters of something that can have a derive.
pub(crate) fn generics(item: &Item) -> Option<&Generics> {
    match item {
        Item::Enum(it) => Some(&it.generics),
        Item::Struct(it) => Some(&it.generics),
        Item::Union(it) => Some(&it.generics),
        _ => None,
    }
}

/// The name of an item and who can see it, if it has a name of its own.
pub(crate) fn name(item: &Item) -> Option<(&Ident, &Visibility)> {
    Some(match item {
        Item::Const(it) => (&it.ident, &it.vis),
        Item::Enum(it) => (&it.ident, &it.vis),
        Item::Fn(it) => (&it.sig.ident, &it.vis),
        Item::Macro(it) => (it.ident.as_ref()?, &Visibility::Inherited),
        Item::Mod(it) => (&it.ident, &it.vis),
        Item::Static(it) => (&it.ident, &it.vis),
        Item::Struct(it) => (&it.ident, &it.vis),
        Item::Trait(it) => (&it.ident, &it.vis),
        Item::Type(it) => (&it.ident, &it.vis),
        Item::Union(it) => (&it.ident, &it.vis),
        _ => return None,
    })
}
