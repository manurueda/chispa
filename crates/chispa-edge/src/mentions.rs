//! What some code names, as far as its words can tell.

use syn::LitStr;

use crate::names::Name;
use crate::tokens::{Kind, Token};

/// Nothing can have these names.
const KEYWORDS: [&str; 38] = [
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn",
    "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self",
    "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while",
];

/// Every name that is written in some code, in order and without repeating.
pub(crate) fn mentions(tokens: &[&Token]) -> Vec<Name> {
    let mut names = Vec::new();
    for (place, token) in tokens.iter().enumerate() {
        let before = |distance: usize| place.checked_sub(distance).map_or("", |it| tokens[it].text.as_str());
        match token.kind {
            Kind::Word if !KEYWORDS.contains(&token.text.as_str()) => names.push(Name::word(&token.text)),
            Kind::Sign if token.text == "!" && !before(1).is_empty() => names.push(Name::call(before(1))),
            // A macro can look for a name inside of a text: `"{name}"`, `default = "path::to::it"`.
            Kind::Text if token.is_handed && (before(2), before(1)) != ("doc", "=") => {
                let Ok(text) = syn::parse_str::<LitStr>(&token.text) else { continue };
                let text = text.value();
                names.extend(words(&text).map(Name::word));
                // An accent can be written apart from its letter, and then it is not part of the word.
                names.extend((!text.is_ascii()).then(|| Name::word(&text)));
                // `#[serde(with = "path")]` calls functions of that module or type without writing their names.
                if (before(2), before(1)) == ("with", "=") {
                    names.extend(words(&text).last().map(Name::all_in));
                }
            }
            // `[<get_ $name>]` makes a new name with pieces of others.
            Kind::Sign if token.is_handed && (before(1), token.text.as_str()) == ("[", "<") => {
                names.push(Name::everything())
            }
            // `use module::*` inside of a function or of a macro can bring what that module imports.
            Kind::Sign if (before(2), before(1), token.text.as_str()) == (":", ":", "*") => names.push(Name::imports()),
            _ => {}
        }
    }
    names.sort_unstable();
    names.dedup();
    names
}

/// The words that can be the name of a crate: those before `::`.
pub(crate) fn heads(tokens: &[&Token]) -> Vec<Name> {
    let heads = tokens.windows(3).filter(|it| it[0].kind == Kind::Word && it[1].text == ":" && it[2].text == ":");
    let mut names: Vec<_> = heads.map(|it| Name::word(&it[0].text)).collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// The macros that some code calls.
pub(crate) fn calls<'a>(tokens: &'a [&Token]) -> impl Iterator<Item = &'a str> {
    called(tokens).map(|it| tokens[it].text.as_str())
}

/// Where the names of the macros that some code calls are. In another macro, what they receive can come from outside:
/// `name! $it`.
pub(crate) fn called(tokens: &[&Token]) -> impl Iterator<Item = usize> {
    let is_open = |text: &str| ["(", "[", "{", "$"].contains(&text);
    let is_call = move |it: &[&Token]| it[0].kind == Kind::Word && it[1].text == "!" && is_open(&it[2].text);
    tokens.windows(3).enumerate().filter(move |(_, it)| is_call(it)).map(|(at, _)| at)
}

/// What the files end with that some code puts in the program: `include_str!("words.txt")`.
pub(crate) fn embedded(tokens: &[&Token]) -> Vec<String> {
    let is_include = |text: &str| ["include", "include_bytes", "include_str"].contains(&text);
    let calls =
        (0..tokens.len().saturating_sub(2)).filter(|it| is_include(&tokens[*it].text) && tokens[*it + 1].text == "!");
    calls.map(|it| last_text(&tokens[it + 2..])).collect()
}

/// The end of the path that the parentheses at the start of some code have in them, or nothing if a text does
/// not say it.
fn last_text(tokens: &[&Token]) -> String {
    let mut depth = 0;
    let inside = tokens.iter().take_while(|it| {
        depth += i32::from(["(", "[", "{"].contains(&it.text.as_str()))
            - i32::from([")", "]", "}"].contains(&it.text.as_str()));
        depth > 0
    });
    let inside: Vec<_> = inside.filter(|it| ![")", "]", "}", ","].contains(&it.text.as_str())).collect();
    let is_variable = inside.len() > 3 && inside[inside.len() - 4].text.ends_with("env");
    let text = inside.last().filter(|_| !is_variable).and_then(|it| syn::parse_str::<LitStr>(&it.text).ok());
    text.map(|it| it.value()).and_then(|it| it.rsplit('/').next().map(str::to_owned)).unwrap_or_default()
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|it: char| !it.is_alphanumeric() && it != '_').filter(|it| !it.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::{Tokens, View};

    /// What a question answers about some code, if a macro receives it.
    fn ask<T>(code: &str, question: impl FnOnce(&[&Token]) -> T) -> T {
        let mut tokens = Tokens::new(code.parse().unwrap()).unwrap();
        tokens.hand(tokens.all());
        question(&tokens.seen(tokens.all(), View::Normal).collect::<Vec<_>>())
    }

    #[test]
    fn a_crate_is_before_two_colons() {
        let heads = |code| ask(code, heads);
        assert!(heads("a::b(); let c = <d as e::F>::g;").contains(&Name::word("a")));
        assert!(heads("<d as e::F>::g").contains(&Name::word("e")));
        assert!(heads("let a: b = c;").is_empty());
    }

    #[test]
    fn a_call_to_a_macro_has_something_open_after_it() {
        let calls = |code: &str| ask(code, |tokens| calls(tokens).collect::<Vec<_>>().join(" "));
        assert_eq!(calls("a!(b!{}); std::c![]; if d != (e) { !f() } g! $h"), "a b c g");
    }

    #[test]
    fn the_end_of_a_path_says_which_file_it_is() {
        let embedded = |code| ask(code, embedded);
        assert_eq!(embedded("include_str!(\"../a/b.txt\") + include!(\"c.rs\")"), ["b.txt", "c.rs"]);
        assert_eq!(embedded("include_str![\"b.txt\"]; include! { \"c.rs\" } \"d.rs\""), ["b.txt", "c.rs"]);
        assert_eq!(embedded("include_bytes!(concat!(env!(\"DIR\"), \"/a/b.bin\",))"), ["b.bin"]);
        assert_eq!(embedded("include_bytes!(concat![{\"/a/b.bin\"}])"), ["b.bin"]);
        // Nothing is the end of every name.
        assert_eq!(embedded("include!(env!(\"FILE\")); include!($file); include!(concat!(\"a\", $b))"), ["", "", ""]);
        assert!(embedded("text!(\"a.txt\")").is_empty());
    }

    #[test]
    fn a_name_is_there_only_once() {
        assert_eq!(ask("a b a::b", mentions).len(), 2);
        assert_eq!(ask("a::b c::d a::e", heads).len(), 2);
        assert_eq!(ask("\"a: {}, {}\"", mentions).len(), 1);
    }

    #[test]
    fn a_text_is_only_code_for_a_macro() {
        let mut tokens = Tokens::new("f(\"a::b {c}\")".parse().unwrap()).unwrap();
        let mentioned = |tokens: &Tokens, name| {
            mentions(&tokens.seen(tokens.all(), View::Normal).collect::<Vec<_>>()).contains(&Name::word(name))
        };
        assert!(mentioned(&tokens, "f") && !mentioned(&tokens, "b"));
        tokens.hand(tokens.all());
        assert!(["a", "b", "c"].iter().all(|it| mentioned(&tokens, it)));
    }
}
