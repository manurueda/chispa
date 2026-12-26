//! The lines of a `.gitignore`.
//!
//! Git's own reading of them is the only definition, corners included, so the tests compare
//! this one with Git on many random patterns and paths.

use std::mem;
use std::ops::RangeInclusive;

/// One line of an ignore file.
#[derive(Debug)]
pub(crate) struct Pattern {
    is_exception: bool,
    only_directories: bool,
    /// Without a slash, it is about a name at any depth, and otherwise about a path.
    is_path: bool,
    /// What comes before the first special character.
    start: Vec<u8>,
    rest: Vec<Token>,
}

#[derive(Debug)]
enum Token {
    Byte(u8),
    /// One that came after a backslash. Git compares it as it is, even where the case does not matter.
    Exact(u8),
    /// `?`
    Any,
    Class {
        negated: bool,
        members: Vec<Member>,
    },
    /// `*`: anything but a slash.
    Star,
    /// `**`: anything.
    Tree,
    /// Before the two tokens of a `**/`: they may be left out, both or none.
    Optional,
}

#[derive(Debug)]
enum Member {
    Range(RangeInclusive<u8>),
    Named(fn(&u8) -> bool),
    Upper,
}

impl Pattern {
    /// Reads a line, unless it says nothing or can never match.
    pub fn read(line: &[u8]) -> Option<Self> {
        let (is_exception, line) = line.strip_prefix(b"!").map_or((false, line), |it| (true, it));
        let (only_directories, line) = line.strip_suffix(b"/").map_or((false, line), |it| (true, it));
        let is_path = line.contains(&b'/');
        let line = line.strip_prefix(b"/").unwrap_or(line);
        let special = line.iter().position(|it| b"*?[\\".contains(it)).unwrap_or(line.len());
        let (start, rest) = line.split_at(special);
        let rest = tokens(rest, start.is_empty() || start.ends_with(b"/"))?;
        (!line.is_empty()).then(|| Self { is_exception, only_directories, is_path, start: start.into(), rest })
    }

    /// Whether it starts with `!`: what it matches is not ignored after all.
    pub fn is_exception(&self) -> bool {
        self.is_exception
    }

    /// Whether it is about this path, relative to the directory of its file.
    pub fn matches(&self, path: &[u8], is_directory: bool, any_case: bool) -> bool {
        if self.only_directories && !is_directory {
            return false;
        }
        let name = path.iter().rposition(|it| *it == b'/').map_or(path, |slash| &path[slash + 1..]);
        let text = if self.is_path { path } else { name };
        let Some((start, rest)) = text.split_at_checked(self.start.len()) else { return false };
        let same = if any_case { start.eq_ignore_ascii_case(&self.start) } else { start == self.start };
        same && matches(&self.rest, rest, any_case)
    }
}

/// Splits a pattern, unless it can never match. Two stars are special only if they are a whole
/// name, so it matters whether the text starts one.
fn tokens(mut text: &[u8], mut starts_name: bool) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    while let Some((&first, mut rest)) = text.split_first() {
        match first {
            b'*' => {
                let single = !rest.starts_with(b"*");
                while let Some(after) = rest.strip_prefix(b"*") {
                    rest = after;
                }
                let ends_name = rest.is_empty() || rest.starts_with(b"/") || rest.starts_with(b"\\/");
                if single || !starts_name || !ends_name {
                    tokens.push(Token::Star);
                } else {
                    tokens.extend(rest.starts_with(b"/").then_some(Token::Optional));
                    tokens.push(Token::Tree);
                }
            }
            b'?' => tokens.push(Token::Any),
            b'[' => tokens.push(class(&mut rest)?),
            b'\\' => tokens.push(Token::Exact(take(&mut rest)?)),
            _ => tokens.push(Token::Byte(first)),
        }
        // Git looks at the byte before, and does not mind a backslash.
        starts_name = text[..text.len() - rest.len()].ends_with(b"/");
        text = rest;
    }
    Some(tokens)
}

fn take(text: &mut &[u8]) -> Option<u8> {
    let (first, rest) = text.split_first()?;
    *text = rest;
    Some(*first)
}

/// Reads a class, after its bracket.
fn class(text: &mut &[u8]) -> Option<Token> {
    let negated = matches!(text.first(), Some(b'!' | b'^'));
    if negated {
        take(text);
    }
    let mut members = Vec::new();
    let mut previous = None;
    // The first member can be a closing bracket.
    while members.is_empty() || !text.starts_with(b"]") {
        let mut byte = take(text)?;
        match (byte, previous) {
            (b'-', Some(from)) if !text.is_empty() && !text.starts_with(b"]") => {
                byte = take(text)?;
                if byte == b'\\' {
                    byte = take(text)?;
                }
                members.push(Member::Range(from..=byte));
                previous = None;
                continue;
            }
            (b'[', _) if text.starts_with(b":") => {
                let end = 1 + text[1..].iter().position(|it| *it == b']')?;
                if let Some(name) = text[1..end].strip_suffix(b":") {
                    members.push(named(name)?);
                    *text = &text[end + 1..];
                    previous = None;
                    continue;
                }
            }
            (b'\\', _) => byte = take(text)?,
            _ => {}
        }
        members.push(Member::Range(byte..=byte));
        previous = Some(byte);
    }
    take(text);
    Some(Token::Class { negated, members })
}

fn named(name: &[u8]) -> Option<Member> {
    Some(Member::Named(match name {
        b"alnum" => u8::is_ascii_alphanumeric,
        b"alpha" => u8::is_ascii_alphabetic,
        b"blank" => |it| matches!(it, b' ' | b'\t'),
        b"cntrl" => u8::is_ascii_control,
        b"digit" => u8::is_ascii_digit,
        b"graph" => u8::is_ascii_graphic,
        b"lower" => u8::is_ascii_lowercase,
        b"print" => |it| (b' '..=b'~').contains(it),
        b"punct" => u8::is_ascii_punctuation,
        b"space" => |it| matches!(it, b' ' | b'\t' | b'\n' | b'\r'),
        b"xdigit" => u8::is_ascii_hexdigit,
        b"upper" => return Some(Member::Upper),
        _ => return None,
    }))
}

/// Follows every way to read the pattern at the same time, so that none takes forever.
fn matches(tokens: &[Token], text: &[u8], any_case: bool) -> bool {
    let mut places = vec![false; tokens.len() + 1];
    let mut next = places.clone();
    reach(tokens, &mut places, 0);
    for byte in text {
        let byte = if any_case { byte.to_ascii_lowercase() } else { *byte };
        next.fill(false);
        for (at, token) in tokens.iter().enumerate().filter(|(at, _)| places[*at]) {
            match token {
                Token::Star if byte == b'/' => {}
                Token::Star | Token::Tree => reach(tokens, &mut next, at),
                token if token.accepts(byte, any_case) => reach(tokens, &mut next, at + 1),
                _ => {}
            }
        }
        mem::swap(&mut places, &mut next);
    }
    places[tokens.len()]
}

/// Marks a place in the pattern, and those after it that need no text. If one is marked, so are the ones after it.
fn reach(tokens: &[Token], places: &mut [bool], mut at: usize) {
    while !mem::replace(&mut places[at], true) {
        match tokens.get(at) {
            Some(Token::Star | Token::Tree) => at += 1,
            Some(Token::Optional) => {
                // The stars, which need no text, and the slash, which does.
                places[at + 1..at + 3].fill(true);
                at += 3;
            }
            _ => return,
        }
    }
}

impl Token {
    fn accepts(&self, byte: u8, any_case: bool) -> bool {
        match self {
            Self::Byte(it) if any_case => it.eq_ignore_ascii_case(&byte),
            Self::Byte(it) | Self::Exact(it) => *it == byte,
            Self::Any => byte != b'/',
            Self::Class { negated, members } => {
                byte != b'/' && members.iter().any(|it| it.accepts(byte, any_case)) != *negated
            }
            Self::Star | Self::Tree | Self::Optional => false,
        }
    }
}

impl Member {
    fn accepts(&self, byte: u8, any_case: bool) -> bool {
        match self {
            Self::Range(it) if it.contains(&byte) => true,
            // Git tries again with a capital, but only for a range of more than one.
            Self::Range(it) => any_case && it.start() != it.end() && it.contains(&byte.to_ascii_uppercase()),
            Self::Named(is_one) => is_one(&byte),
            Self::Upper => byte.is_ascii_uppercase() || any_case && byte.is_ascii_lowercase(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, path: &str) -> bool {
        let (path, is_directory) = path.strip_suffix('/').map_or((path, false), |it| (it, true));
        Pattern::read(pattern.as_bytes()).is_some_and(|it| it.matches(path.as_bytes(), is_directory, false))
    }

    #[test]
    fn a_name_matches_at_any_depth_and_a_path_only_from_its_directory() {
        assert!(matches("target", "target") && matches("target", "a/b/target"));
        assert!(matches("/target", "target") && !matches("/target", "a/target"));
        assert!(matches("a/b", "a/b") && !matches("a/b", "x/a/b"));
        assert!(!matches("target", "targets") && !matches("target", "my-target"));
    }

    #[test]
    fn with_a_slash_at_the_end_it_is_only_about_directories() {
        assert!(matches("target/", "a/target/") && !matches("target/", "a/target"));
        assert!(matches("a/b/", "a/b/") && !matches("a/b/", "a/b"));
    }

    #[test]
    fn stars_stop_at_a_slash_unless_there_are_two() {
        assert!(matches("*.log", "a/b.log") && matches("a/*.log", "a/b.log") && !matches("a/*.log", "a/b/c.log"));
        assert!(matches("**/x", "x") && matches("**/x", "a/b/x") && !matches("**/x", "ax"));
        assert!(matches("a/**", "a/b/c") && !matches("a/**", "a"));
        assert!(matches("a/**/b", "a/b") && matches("a/**/b", "a/x/y/b") && !matches("a/**/b", "a/xb"));
        assert!(matches("a**/b", "ax/b") && !matches("a**/b", "ax/y/b") && !matches("a**/b", "a/x/b"));
        assert!(matches("*\\/**/b", "a/b") && matches("*\\/**/b", "a/x/y/b"));
        assert!(matches("a?c", "abc") && !matches("x/a?c", "x/a/c"));
    }

    #[test]
    fn classes_are_read_as_git_does() {
        assert!(
            matches("[a-c]x", "bx") && !matches("[a-c]x", "dx") && matches("[!a-c]x", "dx") && matches("[^a]", "b")
        );
        assert!(matches("[]-]", "]") && matches("[]-]", "-") && matches("[\\]]", "]"));
        assert!(matches("[[:digit:]]", "7") && !matches("[[:digit:]]", "x") && !matches("[[:nothing:]]", "x"));
        assert!(!matches("x/[!a]b", "x//b") && !matches("[ab", "a") && !matches("[ab", "[ab"));
    }

    #[test]
    fn a_backslash_takes_the_next_character_as_it_is() {
        assert!(matches("\\#x", "#x") && matches("\\!x", "!x") && matches("a\\*", "a*") && !matches("a\\*", "ab"));
        assert!(!matches("a\\", "a") && !matches("a\\", "a\\"));
    }

    #[test]
    fn the_case_can_be_ignored() {
        let pattern = Pattern::read(b"/Target/*.O").unwrap();
        assert!(pattern.matches(b"target/x.o", false, true) && !pattern.matches(b"target/x.o", false, false));
    }

    #[test]
    fn a_hostile_pattern_does_not_take_forever() {
        let text = "a".repeat(200);
        assert!(!matches(&format!("x/{}b", "*a".repeat(60)), &format!("x/{text}")));
        assert!(matches(&format!("{}b", "**/".repeat(20_000)), &format!("{}b", "a/".repeat(100))));
    }
}
