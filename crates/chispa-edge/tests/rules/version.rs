//! Whoever keeps what we say has to know when the rules change.

use std::fs;
use std::path::{Path, PathBuf};

use blake3::Hasher;
use chispa_edge::RULES;

use super::*;

/// What the libraries of the judge do not have. A new rule is only noticed if something here or there is about it.
const MORE: &str = r#"
//! One.
//! Two.
#![cfg_attr(test, feature(test))]

use std::fmt::{self as text, Display, Write as _};
pub use linked::{Tool, tools::*};

/// A page.
///
/// ```
/// run(&Options::default());
/// ```
#[derive(Debug)]
pub struct Tested;

/// A page.
#[derive(Parser, Debug)]
pub struct Options {
    /// A line of the page.
    #[arg(default_value = "path::to::it")]
    pub é: Vec<u8>,
    #[cfg(test)]
    only: u8,
}

#[command]
pub async fn run(options: &Options) -> impl Display + '_ {
    make!(a+b, "{options}", [<get_ $name>]);
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/words.txt"))
}

fn here() -> (u32, &'static str) {
    (line!(), r"é")
}

macro_rules! apply {
    ($name:ident, $a:tt) => {
        $name!($a) + name! $a
    };
}

when! {
    macro_rules! sized {
        ($a:expr) => { $a.size() };
    }
}

/// It writes one.
#[proc_macro]
pub fn tool(_: TokenStream) -> TokenStream {
    quote! { #[doc = #text] impl Tool for #name {} }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn it_runs() {
        assert_eq!(here().0, 1);
    }
}
"#;

#[test]
fn other_rules_have_another_name() {
    let judged = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/judge/samples"));
    let folders = entries(judged).into_iter().filter(|it| it.is_dir());
    let mut hasher = Hasher::new();
    for library in folders.map(|it| files(&it)).chain([vec![("lib.rs".to_owned(), MORE.to_owned())]]) {
        let library: Vec<_> = library.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
        for (_, text) in &library {
            hasher.update(&serde_json::to_vec(&Summary::of(text.as_bytes())).unwrap());
        }
        for (is_test, has_macros) in [(false, false), (true, false), (false, true)] {
            let compile = Compile { is_test, has_macros, ..LIBRARY };
            hasher.update(format!("{:?}", digests(&library, &compile)).as_bytes());
        }
    }
    let name = &hasher.finalize().to_hex()[..16];
    assert_eq!(name, RULES, "a rule or a sample has changed: write the name on the left in `RULES`");
}

/// The files of a library, with the root first.
fn files(library: &Path) -> Vec<(String, String)> {
    let mut folders = vec![library.to_owned()];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for path in entries(&folder) {
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(library).unwrap().to_str().unwrap().to_owned();
                files.push((name, fs::read_to_string(path).unwrap()));
            }
        }
    }
    files.sort_by_key(|(name, _)| (name != "lib.rs", name.clone()));
    files
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<_> = fs::read_dir(folder).unwrap().map(|it| it.unwrap().path()).collect();
    entries.sort();
    entries
}
