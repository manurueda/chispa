//! Names, made short.

use serde::{Deserialize, Serialize};

/// Something that can be mentioned. The first bytes of a digest are enough: if two names were the same number,
/// something would count that need not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Name(u32);

impl Name {
    /// Whatever there is. To mention it is to mention everything.
    pub fn everything() -> Self {
        Self::of("*")
    }

    /// An identifier.
    pub fn word(text: &str) -> Self {
        Self::of(plain(text))
    }

    /// A call to a macro.
    pub fn call(name: &str) -> Self {
        Self::of(&format!("{}!", plain(name)))
    }

    /// Whatever is public in the modules that have a name.
    pub fn public_in(module: &str) -> Self {
        Self::of(&format!("{}::pub", plain(module)))
    }

    /// Whatever is in the modules and types that have a name, private or not.
    pub fn all_in(place: &str) -> Self {
        Self::of(&format!("{}::*", plain(place)))
    }

    /// Something whose name we do not see. Anybody can be using it.
    pub fn unknown() -> Self {
        Self::of("?")
    }

    /// Every import that could be a trait, in any module.
    pub fn imports() -> Self {
        Self::of("use")
    }

    /// What a `pub use other::*` shows of another crate.
    pub fn others() -> Self {
        Self::of("use *")
    }

    pub fn bytes(self) -> [u8; 4] {
        self.0.to_le_bytes()
    }

    fn of(text: &str) -> Self {
        let [a, b, c, d, ..] = *blake3::hash(text.as_bytes()).as_bytes();
        Self(u32::from_le_bytes([a, b, c, d]))
    }
}

/// `r#type` and `type` are the same name. And there are several ways to write `é` that rustc takes for the same
/// letter, so all the names with letters like that are one for us.
fn plain(text: &str) -> &str {
    if text.is_ascii() { text.strip_prefix("r#").unwrap_or(text) } else { "é" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ways_to_write_a_name_are_one() {
        assert_eq!(Name::word("r#type"), Name::word("type"));
        assert_eq!(Name::word("caf\u{e9}"), Name::word("cafe\u{301}"));
        assert_ne!(Name::word("a"), Name::word("b"));
    }

    #[test]
    fn a_module_is_not_what_is_in_it() {
        let special = [Name::everything(), Name::unknown(), Name::imports(), Name::others()];
        let names =
            [&[Name::word("a"), Name::call("a"), Name::public_in("a"), Name::all_in("a")], &special[..]].concat();
        assert!((1..names.len()).all(|it| !names[..it].contains(&names[it])));
    }
}
