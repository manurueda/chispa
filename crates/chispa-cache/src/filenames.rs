//! What rustc remembers of where its outputs go.
//!
//! For rustc every object depends on the directory of the outputs and on their names, because on some systems an object
//! says where its debug information is. So where the target directory is called something else it would make all of them
//! again, though none of those that we share says anything of it. But what it remembers of those names is only a number.
//! Here is how it gets there from 1.93 to 1.100.
//!
//! Nobody has promised that it stays like this. If it does not, what rustc remembers has another number than ours in it,
//! and nobody can take one for the other.

use std::hash::{Hash, Hasher};
use std::path::Path;

use rustc_stable_hash::FromStableHash;
use rustc_stable_hash::hashers::{SipHasher128Hash, StableSipHasher128};

use crate::arguments::Compile;

/// A number as rustc writes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Fingerprint(pub [u8; 16]);

impl FromStableHash for Fingerprint {
    type Hash = SipHasher128Hash;

    fn from(SipHasher128Hash([first, second]): SipHasher128Hash) -> Self {
        Self((u128::from(first) | u128::from(second) << 64).to_le_bytes())
    }
}

/// What rustc can write, in its order and with the numbers that it has for it.
const KINDS: [(&str, isize); 3] = [("dep-info", 2), ("link", 3), ("metadata", 5)];

/// The number for the outputs of a compile, if they go to this directory.
pub(crate) fn fingerprint(compile: &Compile, out_dir: &Path) -> Fingerprint {
    let mut hasher = StableSipHasher128::new();
    out_dir.hash(&mut hasher);
    // They start with the name of the crate or of its source, and Cargo always says the first one.
    let stem = compile.stem();
    for name in [&stem, &stem] {
        hasher.write_usize(name.len());
        hasher.write(name.as_bytes());
    }
    // Nobody has asked for a single file, nor for other places for what is temporary and for the debug information.
    (0..3).for_each(|_| hasher.write_u8(0));
    let kinds = KINDS.iter().filter(|(name, _)| compile.emits().any(|it| it == *name));
    hasher.write_usize(kinds.clone().count());
    for (_, number) in kinds {
        hasher.write_isize(*number);
        // Nor for a name of its own.
        hasher.write_u8(0);
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// rustc 1.93.1, 1.96.0 and 1.100.1 left these for the same outputs. What the one that is here does, the tests with
    /// Cargo know.
    #[test]
    fn it_is_the_number_of_rustc() {
        let compile = |emits: &str| Compile {
            crate_name: "leaf".into(),
            settings: vec!["-Cextra-filename=-2bc67de9803cd479".into(), format!("--emit={emits}")],
            ..Compile::default()
        };
        let number = |emits, out_dir: &str| {
            let Fingerprint(bytes) = fingerprint(&compile(emits), Path::new(out_dir));
            bytes.map(|it| format!("{it:02x}")).concat()
        };
        let library = number("dep-info,metadata,link", "target/debug/deps");
        assert_eq!(library, "4251f609a25797a01bf3c801d1ef7ccf");
        assert_eq!(number("link,dep-info", "../of another/debug/deps"), "74147e1bbbf309b0787a04a7094b96f8");
        assert_eq!(number("dep-info,metadata", "target/debug/deps"), "58157e03ff655748d8f027d9d9de0f6f");
    }
}
