//! What a module has, for whoever looks at one of its items.

use std::collections::HashSet;

use syn::{Generics, Item, ItemImpl, Path, Type};

use crate::attributes::Attributes;
use crate::names::Name;
use crate::nodes;
use crate::piece::Kind;
use crate::std_names;
use crate::uses::{Import, What, imports};

pub(crate) struct Scope {
    /// Everything that is written here, but imports.
    defined: HashSet<String>,
    /// The types and traits among them, if nothing else here has their name.
    types: HashSet<String>,
    /// It can define a macro, and a macro is seen only by what comes after it, so the order counts.
    pub has_macros: bool,
}

impl Scope {
    pub fn new(items: &[&Item], attributes: &Attributes) -> Self {
        let uses = items.iter().filter_map(|it| if let Item::Use(it) = it { Some(imports(it)) } else { None });
        let imported: HashSet<_> = uses.flatten().filter_map(|it| it.name().map(str::to_owned)).collect();
        let is_type = |it: &&&Item| matches!(it, Item::Struct(_) | Item::Enum(_) | Item::Union(_) | Item::Trait(_));
        let (types, others): (Vec<_>, Vec<_>) = items.iter().partition(is_type);
        let names = |items: Vec<&&Item>| -> HashSet<String> {
            items.into_iter().filter_map(|it| nodes::name(it)).map(|(name, _)| name.to_string()).collect()
        };
        let (mut types, others) = (names(types), names(others));
        let defined = types.union(&others).cloned().collect();
        types.retain(|it| !others.contains(it) && !imported.contains(it));
        let is_macro = |it: &&Item| {
            matches!(it, Item::Macro(_) | Item::Verbatim(_)) || attributes.effects(nodes::of_item(it), false).is_loud()
        };
        Self { defined, types, has_macros: items.iter().any(is_macro) }
    }

    /// What somebody has to mention to use an `impl`: its type and its trait, if they are of this module.
    pub fn needs(&self, block: &ItemImpl) -> Vec<Name> {
        let own_type = if let Type::Path(it) = &*block.self_ty { Some(&it.path) } else { None };
        let own_trait = block.trait_.as_ref().map(|(it, _)| it);
        let names = own_type.into_iter().chain(own_trait).filter_map(|it| single(it, &block.generics));
        names.filter(|it| self.types.contains(it)).map(|it| Name::word(&it)).collect()
    }

    /// What an import can be.
    pub fn kind(&self, import: &Import) -> Kind {
        if import.what == What::All {
            Kind::Code
        } else if self.is_local(import) {
            Kind::Ours(import.path.iter().map(|it| Name::word(it)).collect())
        } else if std_names::is_known(import) {
            Kind::OfStd(Name::word(import.start()))
        } else {
            Kind::ATrait
        }
    }

    /// Whether an import is of something in this crate.
    pub fn is_local(&self, import: &Import) -> bool {
        let start = import.start();
        !import.is_rooted && (["crate", "self", "super"].contains(&start) || self.defined.contains(start))
    }
}

/// A path of one word that is not a type parameter.
fn single(path: &Path, generics: &Generics) -> Option<String> {
    let is_parameter = |name: &syn::Ident| generics.type_params().any(|it| it.ident == *name);
    let segment = path.segments.first().filter(|_| path.segments.len() == 1 && path.leading_colon.is_none())?;
    (!is_parameter(&segment.ident)).then(|| segment.ident.to_string())
}
