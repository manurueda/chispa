//! Names made of content.

use std::fmt;

/// A name made of content: the same content always has the same one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id([u8; 32]);

impl Id {
    /// Enough digits for a person to tell two apart. Programs compare the whole of it.
    pub fn short(&self) -> String {
        self.to_string()[..7].into()
    }
}

impl From<blake3::Hash> for Id {
    fn from(hash: blake3::Hash) -> Self {
        Self(hash.into())
    }
}

impl From<Id> for blake3::Hash {
    fn from(id: Id) -> Self {
        id.0.into()
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_shown_whole_or_short() {
        let id = Id::from(blake3::hash(b"spark"));
        assert_eq!(id.to_string(), blake3::hash(b"spark").to_hex().as_str());
        assert_eq!(id.to_string().len(), 64);
        assert_eq!(id.short(), id.to_string()[..7]);
    }
}
