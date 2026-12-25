//! A digest of many texts, in order, that no other list of texts can give.

use chispa_store::Digest;

/// Raise it when a key covers something new, or when what we store means something else. Nothing is
/// converted: what was stored under other keys is not found any more, and in time it is deleted.
const SCHEMA: &str = "11";

/// A key that is being put together.
#[derive(Clone)]
pub(crate) struct Key(blake3::Hasher);

impl Key {
    /// Keys for different purposes are never the same.
    pub fn new(purpose: &str) -> Self {
        let mut key = Self(blake3::Hasher::new());
        key.add(purpose, SCHEMA);
        key
    }

    pub fn add(&mut self, name: &str, value: &str) {
        for text in [name, value] {
            self.0.update(&(text.len() as u64).to_le_bytes());
            self.0.update(text.as_bytes());
        }
    }

    pub fn digest(self) -> Digest {
        self.0.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(fields: &[(&str, &str)]) -> Digest {
        let mut key = Key::new("test");
        fields.iter().for_each(|(name, value)| key.add(name, value));
        key.digest()
    }

    #[test]
    fn it_depends_on_every_text_and_on_where_each_one_ends() {
        let key = digest(&[("flag", "a"), ("flag", "b")]);
        assert_eq!(digest(&[("flag", "a"), ("flag", "b")]), key);
        for other in [
            &[("flag", "b"), ("flag", "a")][..],
            &[("flag", "ab")],
            &[("flag", "aflagb")],
            &[("fla", "ga"), ("flag", "b")],
            &[("flag", "a"), ("flag", "b"), ("", "")],
        ] {
            assert_ne!(digest(other), key, "{other:?}");
        }
        assert_ne!(Key::new("test").digest(), Key::new("another").digest());
    }
}
