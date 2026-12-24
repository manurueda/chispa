//! The same tests with a Cargo of before 1.100, which keeps the libraries of a profile together, with those that nobody
//! uses any more. The later ones give each library a folder of its own.
//!
//! `CHISPA_OLDER_RUST` chooses another version. The oldest one that we know is 1.78, and there some tests ask for too
//! much. Programs are linked again as they say from 1.94 on, what rustc remembers is brought from 1.88 on, and until 1.80
//! the standard library looks for some functions by their name, so what a script does with them is not for others. And
//! that version writes long types in its messages and not in a file, and its Cargo starts the compiler by itself, to ask
//! for its version.
//!
//! ```text
//! CHISPA_OLDER_RUST=1.78.0 cargo test -p chispa-cache --test older -- \
//!     --skip relink --skip resume --skip start --skip says_in_all --skip file_that_is_not_there \
//!     --skip crate_cc --skip names_a_header
//! ```

#[path = "cargo/main.rs"]
mod cargo;

use cargo::desk;
