//! What rustc remembers of where its outputs go.
//!
//! For rustc every object depends on the directory of the outputs and on their names, because on some systems an object
//! says where its debug information is. So where the target directory is called something else it would make all of
//! them again, though none of those that we share says anything of it. But what it remembers of those names is only a
//! number. Here is how it gets there since 1.93, and since 1.101.
//!
//! Nobody has promised that it stays like this. If it does not, what rustc remembers has another number than ours in
//! it, and nobody can take one for the other.

use std::hash::Hasher;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};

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

/// The number that this version of Rust has for the outputs of a compile, if they go to this directory: 96 is 1.96.
pub(crate) fn fingerprint(compile: &Compile, out_dir: &Path, version: u32) -> Fingerprint {
    let mut hasher = StableSipHasher128::new();
    write_path(&mut hasher, out_dir, version);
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

/// Does what rustc does with a path. Until 1.100 that is what its standard library does, and since 1.101 it has a way
/// of its own. What we are compiled with is of no use for this, because it can be of another version.
fn write_path(hasher: &mut impl Hasher, path: &Path, version: u32) {
    let parts = path.components().enumerate();
    if version >= 101 {
        hasher.write_u8(START);
        for (at, part) in parts {
            hasher.write_usize(at);
            hasher.write_u8(kind(part));
            if let Component::Normal(name) = part {
                hasher.write_usize(name.len());
                hasher.write(name.as_bytes());
            }
        }
        hasher.write_u8(END);
        return;
    }
    let mut lengths = 0_usize;
    for (_, part) in parts.filter(|it| it.1 != Component::RootDir) {
        let name = part.as_os_str().as_bytes();
        hasher.write(name);
        lengths = lengths.wrapping_add(name.len()).rotate_right(2);
    }
    hasher.write_usize(lengths);
}

/// The numbers that rustc has for where a path starts and ends.
const START: u8 = 0;
const END: u8 = 11;

/// The number that it has for what a part of a path is. Those in between are for Windows.
fn kind(part: Component) -> u8 {
    match part {
        Component::Prefix(_) => unreachable!("only Windows has them"),
        Component::RootDir => 7,
        Component::CurDir => 8,
        Component::ParentDir => 9,
        Component::Normal(_) => 10,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// rustc 1.93.1, 1.96.0 and 1.100.1 left the first three for the same outputs. The rest is what a small program
    /// says that was written apart, after the sources. What the rustc that is here does, the tests with Cargo know.
    #[test]
    fn it_is_the_number_of_rustc() {
        let compile = |emits: &str| Compile {
            crate_name: "leaf".into(),
            settings: vec!["-Cextra-filename=-2bc67de9803cd479".into(), format!("--emit={emits}")],
            ..Compile::default()
        };
        let number_of = |version, emits, out_dir: &str| {
            let Fingerprint(bytes) = fingerprint(&compile(emits), Path::new(out_dir), version);
            bytes.map(|it| format!("{it:02x}")).concat()
        };
        let all = [
            ("dep-info,metadata,link", "target/debug/deps"),
            ("link,dep-info", "../of another/debug/deps"),
            ("dep-info,metadata", "target/debug/deps"),
            ("dep-info,metadata,link", "/w/target/debug/deps"),
        ];
        for (version, numbers) in [
            (
                100,
                [
                    "4251f609a25797a01bf3c801d1ef7ccf",
                    "74147e1bbbf309b0787a04a7094b96f8",
                    "58157e03ff655748d8f027d9d9de0f6f",
                    "44bef590a22eeb6acfef1c987096fc72",
                ],
            ),
            (
                101,
                [
                    "86290872ce1cb4d52b0f20296315d25f",
                    "c615803d8f191eef59fcee1beb8f4ff9",
                    "58f673feb9f26614259a335f08386971",
                    "f0e00114a761a0497e034bdaf9c414b5",
                ],
            ),
        ] {
            assert_eq!(all.map(|(emits, out_dir)| number_of(version, emits, out_dir)), numbers, "1.{version}");
        }
    }
}
