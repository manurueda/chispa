//! What one file says, made small.

use std::{mem, thread};

use blake3::Hasher;
use chispa_store::Digest;
use proc_macro2::{LexError, TokenStream, TokenTree};
use serde::{Deserialize, Serialize};
use syn::{Expr, File, Item, Meta};

use crate::Reason;
use crate::attributes::{Attributes, conditional};
use crate::macros::{Look, Macro, calls_inside};
use crate::marks;
use crate::mentions::{calls, embedded, heads};
use crate::names::Name;
use crate::piece::{Kind, Module, Piece};
use crate::reader::{Reader, seal};
use crate::tokens::{Tokens, View};

/// The parser calls itself for every parenthesis, and code written by programs can have thousands of them, one
/// inside another. The system only gives the memory that is used.
const STACK: usize = 256 << 20;

/// How many modules can be one inside another. Others go through them with less stack, and what is written of more than
/// this many cannot be read again.
const MODULES: usize = 40;

/// The most words that we read in one file. Each one takes about 400 bytes while we do. Hardly any code has so many,
/// but a file can also be a page or a list that the program carries.
const WORDS: usize = 1_000_000;

const TOO_LONG: &str = "it is too long";
const TOO_DEEP: &str = "it is too deep";
const BROKE: &str = "the parser broke";

/// Letters that show what follows in another order, so that what a person reads is not what there is. rustc does
/// not accept them in a comment.
const TURNS: [char; 9] =
    ['\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}'];

/// With one of these words, code can find out in which line it is. For `line!` and `column!`, all the text counts
/// anyway.
const TELL_LINES: [&str; 5] = ["Backtrace", "caller", "dbg", "def_site", "set_hook"];

/// Some editors write it at the start of a file. It is not part of the text.
const MARK: char = '\u{feff}';

/// All that the digests of a crate need to know of one of its files. It depends only on what the file holds,
/// so it can be kept for as long as the file does not change and this crate is the same version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// The file as it is.
    pub(crate) written: Digest,
    /// What it says if it is Rust, or why it is not.
    pub(crate) rust: Result<Rust, Reason>,
}

/// What a file of Rust says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Rust {
    pub tests: Compiled,
    pub normal: Compiled,
    /// Others can depend on more than what we follow: which line something is in, or macros that we do not see.
    pub hides_nothing: bool,
    /// Some macro receives the word `macro_rules` alone, and another one could define something with it.
    pub passes_macro_rules: bool,
    /// Or parts of the language that are not finished.
    pub has_features: bool,
    /// Somebody can hear in which line something is, also if only the compiler runs it. An example in the documentation
    /// is a test with the line in its name, and some code asks where it is.
    pub tells_lines: bool,
    /// Words that could be the name of another crate.
    pub heads: Vec<Name>,
    /// The macros that it calls inside of something else, such as a function.
    pub calls: Vec<Name>,
    pub macros: Vec<Macro>,
    /// Those that receive the definition of another one.
    pub receivers: Vec<Name>,
    /// What can be a macro of another crate, and the crates that bring all that they have.
    pub imported: Vec<Name>,
    pub module: Module,
}

/// What rustc compiles of a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Compiled {
    /// The same code, wherever it is.
    pub code: Digest,
    /// The same code in the same places.
    pub placed: Digest,
    /// All the text of the crate counts, because it has `line!`, `column!` or a comment that rustc does not accept.
    pub needs_all: bool,
    /// It puts in the program files whose name ends like this.
    pub embeds: Vec<String>,
}

impl Summary {
    /// Reads a file. If it is not Rust, all of it counts.
    pub fn of(contents: &[u8]) -> Self {
        Self { written: Digest::of(contents), rust: read(contents) }
    }

    /// Whether this can be code that we could not read, if the file has this name. If not, it is something else.
    pub(crate) fn may_be_code(&self, name: &str) -> bool {
        self.rust.as_ref().is_err_and(|why| name.ends_with(".rs") || [TOO_LONG, TOO_DEEP].contains(&why.as_str()))
    }
}

/// Reads a text with all the memory that it needs, unless it is too long.
fn read(contents: &[u8]) -> Result<Rust, Reason> {
    let text = str::from_utf8(contents).map_err(|_| "it is not text")?;
    if words(text) > WORDS {
        return Err(TOO_LONG.into());
    }
    thread::scope(|scope| {
        let reader = thread::Builder::new().stack_size(STACK).spawn_scoped(scope, || parse(text));
        let reader = reader.map_err(|it| format!("there is no thread to read it: {it}"))?;
        reader.join().unwrap_or_else(|_| Err(BROKE.into()))
    })
}

/// How many words a text has at most, for whoever reads Rust: every sign is one, and those of a comment count too.
fn words(text: &str) -> usize {
    let is_letter = |it: u8| it.is_ascii_alphanumeric() || it == b'_' || !it.is_ascii();
    let mut is_inside = false;
    let starts = text.bytes().filter(|it| {
        let was_inside = mem::replace(&mut is_inside, is_letter(*it));
        !it.is_ascii_whitespace() && !(is_inside && was_inside)
    });
    starts.count()
}

fn parse(text: &str) -> Result<Rust, Reason> {
    let is_turned = text.contains(TURNS);
    let text = without_marks(text);
    let mut rust = match file(text) {
        Ok((file, tokens)) => summary(&file, tokens, text),
        Err(why) => expression(text).ok_or(why)?,
    };
    [&mut rust.tests, &mut rust.normal].into_iter().for_each(|it| it.needs_all |= is_turned);
    Ok(rust)
}

/// The items of a file without marks, and its tokens. Whoever goes through them has enough memory for it.
fn file(text: &str) -> Result<(File, Tokens), Reason> {
    let place = |it: syn::Error| format!("line {}: {it}", it.span().start().line);
    let stream: TokenStream = text.parse().map_err(|it: LexError| place(it.into()))?;
    let tokens = Tokens::new(stream.clone()).ok_or(TOO_DEEP)?;
    let file: File = syn::parse2(stream).map_err(place)?;
    if modules(&file.items) > MODULES { Err(TOO_DEEP.into()) } else { Ok((file, tokens)) }
}

/// What is in front of the text for others, and not for rustc, is not a part of it.
fn without_marks(text: &str) -> &str {
    without_shebang(text.strip_prefix(MARK).unwrap_or(text))
}

/// `#!/usr/bin/env cargo` is for the system. `#!/**/[no_std]` is not, and nobody writes that.
fn without_shebang(text: &str) -> &str {
    let program = text.strip_prefix("#!").and_then(|it| it.trim_start_matches(' ').strip_prefix('/'));
    if program.is_some_and(|it| !it.starts_with(['/', '*'])) {
        &text[text.find('\n').unwrap_or(text.len())..]
    } else {
        text
    }
}

/// How many are one inside another at most.
fn modules(items: &[Item]) -> usize {
    let inside = items.iter().filter_map(|it| if let Item::Mod(it) = it { it.content.as_ref() } else { None });
    inside.map(|(_, items)| 1 + modules(items)).max().unwrap_or(0)
}

fn summary(file: &File, mut tokens: Tokens, text: &str) -> Rust {
    let attributes = Attributes::of(file);
    marks::mark(file, &attributes, &mut tokens);
    let seen = |view| tokens.seen(tokens.all(), view).collect::<Vec<_>>();
    let asks_places = |view| {
        let places = ["column", "line"].map(Name::call);
        // To give them another name is to call them.
        let renamed = Look::new(file, &tokens, view).macros.into_iter().flat_map(|it| it.calls);
        renamed.chain(calls(&seen(view)).map(Name::call)).any(|it| places.contains(&it))
    };
    let compiled = |view| {
        let code = tokens.digest(tokens.all(), view);
        let placed = seal(&[code, tokens.places(view, text)]);
        Compiled { code, placed, needs_all: asks_places(view), embeds: embedded(&seen(view)) }
    };
    let look = Look::new(file, &tokens, View::Normal);
    Rust {
        tests: compiled(View::Tests),
        normal: compiled(View::Normal),
        hides_nothing: look.is_deep || asks_places(View::Outside),
        passes_macro_rules: look.passes_macro_rules,
        has_features: file.attrs.iter().any(|it| is_unstable(&it.meta)),
        tells_lines: tokens.has_examples() || seen(View::Normal).iter().any(|it| TELL_LINES.contains(&&*it.text)),
        heads: heads(&seen(View::Normal)).into_iter().chain(look.heads).collect(),
        calls: calls_inside(&file.items, &tokens),
        macros: look.macros,
        receivers: look.receivers,
        imported: look.imported,
        module: Reader { attributes: &attributes, tokens: &tokens }.file(file),
    }
}

/// What `include!` takes can be an expression. A file with no items is all of it one piece.
fn expression(text: &str) -> Option<Rust> {
    let stream: TokenStream = text.parse().ok()?;
    let mut tokens = Tokens::new(stream.clone())?;
    syn::parse2::<Expr>(stream).ok()?;
    tokens.hand(tokens.all());
    let reader = Reader { attributes: &Attributes::default(), tokens: &tokens };
    let piece = Piece { kind: Kind::UsesTraits, ..reader.piece(&[tokens.all()], &Hasher::new(), |_| {}) };
    let nothing = File { shebang: None, frontmatter: None, attrs: Vec::new(), items: Vec::new() };
    let mut rust = summary(&nothing, tokens, text);
    rust.module.pieces.push(piece);
    Some(rust)
}

/// `#![feature(...)]`, unless it is only for documentation.
fn is_unstable(attribute: &Meta) -> bool {
    match (conditional(attribute), attribute) {
        (Some((_, inside)), _) => inside.iter().any(is_unstable),
        (None, Meta::List(it)) if it.path.is_ident("feature") => it.tokens.clone().into_iter().any(|it| match it {
            TokenTree::Ident(it) => !it.to_string().starts_with("doc"),
            _ => false,
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;
    use crate::{Compile, edge};

    #[test]
    fn damaged_code_is_read_or_there_is_a_reason() {
        let samples = [&include_bytes!("macros.rs")[..], include_bytes!("tree.rs"), include_bytes!("lib.rs")];
        assert!(samples.iter().all(|it| Summary::of(it).rust.is_ok()));
        read_damaged(&samples, |text| {
            let summary = Summary::of(text);
            assert_ne!(summary.rust.as_ref().err().map(String::as_str), Some(BROKE));
            _ = edge(&[crate::File { name: "src/lib.rs", summary: &summary }], &Compile::default());
            let written = serde_json::to_vec(&summary).unwrap();
            assert_eq!(serde_json::from_slice::<Summary>(&written).unwrap(), summary);
        });
    }

    #[test]
    fn a_file_is_read_only_if_it_is_not_too_much() {
        let why = |text: &str| Summary::of(text.as_bytes()).rust.unwrap_err();
        assert_eq!(why(&format!("[{}]", "1,".repeat(WORDS / 2))), TOO_LONG);
        let inside = |times: usize| ["mod a { ".repeat(times), "}".repeat(times)].concat();
        assert_eq!(why(&inside(MODULES + 1)), TOO_DEEP);
        let most = Summary::of(inside(MODULES).as_bytes());
        // Others read it from where we kept it.
        assert_eq!(serde_json::from_slice::<Summary>(&serde_json::to_vec(&most).unwrap()).unwrap(), most);
        assert!(most.rust.is_ok());
    }

    #[test]
    fn only_a_line_for_the_system_is_left_out() {
        for (text, expected) in [
            ("#!/usr/bin/env cargo\nfn f() {}", "\nfn f() {}"),
            ("#! /bin/run", ""),
            ("#![no_std]\n", "#![no_std]\n"),
            ("#!\n[no_std]", "#!\n[no_std]"),
            ("#!/**/[no_std]", "#!/**/[no_std]"),
            ("#!// a\n[no_std]", "#!// a\n[no_std]"),
        ] {
            assert_eq!(without_shebang(text), expected);
        }
    }
}
