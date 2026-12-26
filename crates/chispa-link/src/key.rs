//! A name for many texts, in order, that no other list of texts can have.

/// A name that is being put together.
#[derive(Default)]
pub(crate) struct Key(blake3::Hasher);

impl Key {
    pub fn add(&mut self, name: &str, value: &str) {
        for text in [name, value] {
            self.0.update(&(text.len() as u64).to_le_bytes());
            self.0.update(text.as_bytes());
        }
    }

    /// The name, in 64 letters.
    pub fn hex(&self) -> String {
        self.0.finalize().to_hex().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_depends_on_every_text_and_on_where_each_one_ends() {
        let name = |fields: &[(&str, &str)]| {
            let mut key = Key::default();
            fields.iter().for_each(|(name, value)| key.add(name, value));
            key.hex()
        };
        let one = name(&[("flag", "a"), ("flag", "b")]);
        assert_eq!(name(&[("flag", "a"), ("flag", "b")]), one);
        for other in [&[("flag", "b"), ("flag", "a")][..], &[("flag", "ab")], &[("flag", "aflagb")], &[]] {
            assert_ne!(name(other), one, "{other:?}");
        }
    }
}
