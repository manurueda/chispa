//! What `use` brings, one name at a time.

use proc_macro2::Ident;
use syn::{ItemUse, UseTree};

/// One of the things that a `use` names: `a::b as c`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Import {
    /// `::a::b` starts at the list of crates.
    pub is_rooted: bool,
    /// `a` and `b`.
    pub path: Vec<String>,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum What {
    /// The end of the path, by the name that it has here.
    Named(String),
    /// `as _`: the methods of a trait, and not its name.
    Unnamed,
    /// `*`: what is inside the end of the path.
    All,
}

impl Import {
    /// The first word of its path.
    pub fn start(&self) -> &str {
        self.path.first().map_or("", String::as_str)
    }

    /// The end of its path.
    pub fn target(&self) -> &str {
        self.path.last().map_or("", String::as_str)
    }

    /// What it is called here.
    pub fn name(&self) -> Option<&str> {
        if let What::Named(name) = &self.what { Some(name) } else { None }
    }

    pub fn is_renamed(&self) -> bool {
        self.name().is_some_and(|it| it != self.target())
    }

    /// The same text for every way to write it.
    pub fn text(&self) -> String {
        let root = if self.is_rooted { "::" } else { "" };
        let name = match &self.what {
            What::Named(name) => name,
            What::Unnamed => "_",
            What::All => "*",
        };
        format!("{root}{} as {name}", self.path.join("::"))
    }
}

/// Whether there is a `*` in it.
pub(crate) fn has_star(item: &ItemUse) -> bool {
    imports(item).iter().any(|it| it.what == What::All)
}

pub(crate) fn imports(item: &ItemUse) -> Vec<Import> {
    let mut found = Vec::new();
    add(&item.tree, &[], item.leading_colon.is_some(), &mut found);
    found
}

fn add(tree: &UseTree, path: &[String], is_rooted: bool, found: &mut Vec<Import>) {
    // `use a::{self}` brings `a`.
    let to = |name: &Ident| {
        if name == "self" && !path.is_empty() { path.to_vec() } else { [path, &[name.to_string()]].concat() }
    };
    let (path, what) = match tree {
        UseTree::Path(it) => return add(&it.tree, &to(&it.ident), is_rooted, found),
        UseTree::Group(it) => return it.items.iter().for_each(|it| add(it, path, is_rooted, found)),
        UseTree::Glob(_) => (path.to_vec(), What::All),
        UseTree::Name(it) => (to(&it.ident), What::Named(to(&it.ident).pop().unwrap_or_default())),
        UseTree::Rename(it) if it.rename == "_" => (to(&it.ident), What::Unnamed),
        UseTree::Rename(it) => (to(&it.ident), What::Named(it.rename.to_string())),
    };
    found.push(Import { is_rooted, path, what });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(item: &str) -> Vec<String> {
        imports(&syn::parse_str(item).unwrap()).iter().map(Import::text).collect()
    }

    #[test]
    fn each_name_is_told_apart() {
        let item = "use a::{self, b::{C, D as E}, f::*, T as _};";
        assert_eq!(texts(item), ["a as a", "a::b::C as C", "a::b::D as E", "a::f as *", "a::T as _"]);
        assert_eq!(texts("use a;"), ["a as a"]);
        assert_eq!(texts("use self::a::{self as b};"), ["self::a as b"]);
        assert_eq!(texts("pub(crate) use ::a::r#type;"), ["::a::r#type as r#type"]);
    }

    #[test]
    fn a_new_name_is_not_the_end_of_the_path() {
        let import = |item| imports(&syn::parse_str(item).unwrap()).remove(0);
        assert!(import("use a::b as c;").is_renamed());
        assert!(!import("use a::{self};").is_renamed() && !import("use a::*;").is_renamed());
        assert_eq!(import("use a::b as c;").target(), "b");
    }
}
