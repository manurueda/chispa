//! What each attribute means for the crates that depend on this one.

use syn::punctuated::Punctuated;
use syn::visit::Visit;
use syn::{Attribute, Expr, ExprLit, File, ItemUse, Lit, Meta, Path, Token};

use crate::cfg;
use crate::uses::imports;

/// Only the compile of this crate reads them, or tools that are not rustc.
const OURS: [&str; 5] = ["allow", "deny", "expect", "forbid", "warn"];
const TOOLS: [&str; 4] = ["clippy", "miri", "rust_analyzer", "rustfmt"];

/// Others can see them, and they ask for nothing more.
const PLAIN: [&str; 10] = [
    "cfg",
    "cold",
    "default",
    "deprecated",
    "doc",
    "must_use",
    "non_exhaustive",
    "repr",
    "target_feature",
    "track_caller",
];

/// The linker or the compiler looks for what has them, whatever its name is.
const WANTED: [&str; 8] = [
    "export_name",
    "macro_export",
    "macro_use",
    "no_mangle",
    "path",
    "proc_macro",
    "proc_macro_attribute",
    "proc_macro_derive",
];

/// The derives of the standard library. None of them reads documentation or positions.
const DERIVES: [&str; 9] = ["Clone", "Copy", "Debug", "Default", "Eq", "Hash", "Ord", "PartialEq", "PartialOrd"];

/// What the attributes of something mean for those that compile against it.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct Effects {
    /// They compile its body too.
    pub shares_body: bool,
    pub is_wanted: bool,
    /// Something that we do not know, probably a macro, receives all of it and can write anything.
    pub is_handed: bool,
    /// The standard library writes `impl` blocks for it.
    pub derives: bool,
}

impl Effects {
    /// Whether others can find it whatever its name is.
    pub fn is_loud(self) -> bool {
        self.is_wanted || self.is_handed
    }
}

/// Reads the attributes of one file.
#[derive(Default)]
pub(crate) struct Attributes {
    /// Names that the file imports from other crates. One of them can be a derive called `Debug`.
    pub imported: Vec<String>,
}

impl<'ast> Visit<'ast> for Attributes {
    fn visit_item_use(&mut self, it: &'ast ItemUse) {
        let others = imports(it).into_iter().filter(|it| !["core", "std"].contains(&it.start()));
        self.imported.extend(others.filter_map(|it| it.name().map(str::to_owned)));
    }
}

impl Attributes {
    pub fn of(file: &File) -> Self {
        let mut attributes = Self::default();
        attributes.visit_file(file);
        attributes
    }

    pub fn effects(&self, attributes: &[Attribute], is_test: bool) -> Effects {
        let mut effects = Effects::default();
        attributes.iter().for_each(|it| self.add(&it.meta, is_test, &mut effects));
        effects
    }

    pub fn effects_of(&self, attribute: &Meta, is_test: bool) -> Effects {
        let mut effects = Effects::default();
        self.add(attribute, is_test, &mut effects);
        effects
    }

    fn add(&self, meta: &Meta, is_test: bool, effects: &mut Effects) {
        let is = |names: &[&str]| meta.path().get_ident().is_some_and(|it| names.iter().any(|name| it == name));
        if let Some((condition, inside)) = conditional(meta) {
            if cfg::holds(&condition, is_test) != Some(false) {
                inside.iter().for_each(|it| self.add(it, is_test, effects));
            }
        } else if is(&["derive"]) {
            let derives = list::<Path>(meta).unwrap_or_default();
            effects.derives = true;
            effects.is_handed |= derives.is_empty() || !derives.iter().all(|it| self.is_from_std(it));
        } else if is(&["inline"]) {
            effects.shares_body |= !list::<Path>(meta).is_some_and(|it| it.iter().any(|it| it.is_ident("never")));
        } else if is(&["unsafe"]) {
            list(meta).unwrap_or_default().iter().for_each(|it| self.add(it, is_test, effects));
        } else if is(&WANTED) {
            effects.is_wanted = true;
        } else if !is(&PLAIN) && !is_ours(meta) && !is_message(meta) {
            effects.is_handed = true;
        }
    }

    fn is_from_std(&self, derive: &Path) -> bool {
        let is_known = |name: &str| DERIVES.contains(&name) && !self.imported.iter().any(|it| it == name);
        derive.get_ident().is_some_and(|it| is_known(&it.to_string()))
    }
}

/// Whether other crates cannot know that an attribute is there.
pub(crate) fn is_ours(meta: &Meta) -> bool {
    match conditional(meta) {
        Some((_, inside)) => inside.iter().all(is_ours),
        None => meta.path().segments.first().is_some_and(|it| {
            let name = it.ident.to_string();
            TOOLS.contains(&name.as_str()) || OURS.contains(&name.as_str())
        }),
    }
}

/// What a comment for readers says: `/// this`, or `#[doc = "this"]`.
fn documentation(meta: &Meta) -> Option<String> {
    let Meta::NameValue(it) = meta else { return None };
    match &it.value {
        Expr::Lit(ExprLit { lit: Lit::Str(text), .. }) if it.path.is_ident("doc") => Some(text.value()),
        _ => None,
    }
}

pub(crate) fn is_documentation(meta: &Meta) -> bool {
    documentation(meta).is_some()
}

/// Whether there may be code in the documentation of something.
pub(crate) fn has_examples(attributes: &[Attribute]) -> bool {
    attributes.iter().filter_map(|it| documentation(&it.meta)).any(|it| is_example(&it))
}

/// The same for a part of it. Code is between two lines with one of these signs, or has more space before it than the
/// rest.
pub(crate) fn is_example(text: &str) -> bool {
    ["```", "~~~", "    ", "\t"].iter().any(|it| text.contains(it))
}

/// The condition and the attributes of `#[cfg_attr(...)]`.
pub(crate) fn conditional(meta: &Meta) -> Option<(Meta, Vec<Meta>)> {
    let mut parts = meta.path().is_ident("cfg_attr").then(|| list(meta))??.into_iter();
    Some((parts.next()?, parts.collect()))
}

/// `#[diagnostic::on_unimplemented]` and its family.
fn is_message(meta: &Meta) -> bool {
    meta.path().segments.first().is_some_and(|it| it.ident == "diagnostic")
}

/// What an attribute has between its parentheses.
fn list<T: syn::parse::Parse>(meta: &Meta) -> Option<Vec<T>> {
    let parts = meta.require_list().ok()?.parse_args_with(Punctuated::<T, Token![,]>::parse_terminated).ok()?;
    Some(parts.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effects_with(imported: &[&str], attributes: &str) -> Effects {
        let item: syn::ItemStruct = syn::parse_str(&format!("{attributes} struct S;")).unwrap();
        let imported = imported.iter().map(ToString::to_string).collect();
        Attributes { imported }.effects(&item.attrs, false)
    }

    fn effects(attributes: &str) -> Effects {
        effects_with(&[], attributes)
    }

    const NOTHING: Effects = Effects { shares_body: false, is_wanted: false, is_handed: false, derives: false };
    const HANDED: Effects = Effects { is_handed: true, ..NOTHING };
    const WANTED: Effects = Effects { is_wanted: true, ..NOTHING };
    const SHARED: Effects = Effects { shares_body: true, ..NOTHING };

    #[test]
    fn what_we_know_and_what_we_do_not() {
        assert_eq!(
            effects("/// Text\n #[must_use] #[repr(C)] #[clippy::x] #[diagnostic::on_unimplemented()]"),
            NOTHING
        );
        assert_eq!(effects("#[inline(never)] #[cold]"), NOTHING);
        assert_eq!(effects("#[inline]"), SHARED);
        assert_eq!(effects("#[inline(always)]"), SHARED);
        assert_eq!(effects("#[no_mangle]"), WANTED);
        assert_eq!(effects("#[unsafe(no_mangle)]"), WANTED);
        assert_eq!(effects("#[proc_macro_derive(Tool, attributes(tool))]"), WANTED);
        assert_eq!(effects("#[instrument]"), HANDED);
        assert_eq!(effects("#[tokio::main]"), HANDED);
        assert_eq!(effects("#[unsafe(new)]"), HANDED);
    }

    #[test]
    fn a_condition_can_hide_an_attribute() {
        assert_eq!(effects("#[cfg_attr(unix, inline)]"), SHARED);
        assert_eq!(effects("#[cfg_attr(unix, cold, cfg_attr(fast, inline))]"), SHARED);
        assert_eq!(effects("#[cfg_attr(test, inline)]"), NOTHING);
        assert_eq!(effects("#[cfg_attr(true, inline)]"), HANDED);
        assert_eq!(effects("#[cfg_attr(unix, instrument)]"), HANDED);
    }

    #[test]
    fn only_the_derives_of_the_standard_library_are_known() {
        let known = Effects { derives: true, ..NOTHING };
        let unknown = Effects { derives: true, ..HANDED };
        assert_eq!(effects("#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]"), known);
        assert_eq!(effects("#[derive(Debug, Serialize)]"), unknown);
        assert_eq!(effects("#[derive(serde::Debug)]"), unknown);
        assert_eq!(effects_with(&["Debug"], "#[derive(Debug)]"), unknown);
    }

    #[test]
    fn nobody_else_reads_lints() {
        let is_ours = |text: &str| is_ours(&syn::parse_str(text).unwrap());
        for name in ["allow", "deny", "expect", "forbid", "warn"] {
            assert!(is_ours(&format!("{name}(unused)")), "{name}");
            assert!(is_ours(&format!("cfg_attr(unix, {name}(unused))")), "{name}");
        }
        assert!(["clippy::x", "miri::x", "rust_analyzer::x", "rustfmt::x"].into_iter().all(is_ours));
        assert!(!is_ours("must_use") && !is_ours("cfg_attr(unix, must_use)"));
        assert!(!is_ours("cfg_attr(unix, allow(unused), must_use)"));
    }
}
