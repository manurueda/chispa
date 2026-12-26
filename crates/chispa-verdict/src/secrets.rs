//! Takes out of a text what must not leave this machine: paths with somebody's name, and the values of variables.
//!
//! It goes over whole texts just before they are shown to be sent, so nobody has to remember which part could hold a
//! secret. It knows the values of the variables that it is given and no others: a token that is written in the source
//! is not found. That is why whoever sends something [sees all of it](crate::report::of) before.

use std::cmp::Reverse;
use std::path::Path;

/// Shorter values are numbers and words such as `true`. Taking them out would break the text and protect nothing.
const SHORTEST: usize = 8;

/// What to take out of a text.
#[derive(Clone)]
pub struct Secrets {
    /// The longest first, because one may be inside another: a token in an address, or a path in either.
    all: Vec<Secret>,
}

#[derive(Clone)]
struct Secret {
    text: String,
    /// What to put in its place.
    name: String,
    /// A path does not end in the middle of a name: `/work/project-two` is not in `/work/project`.
    is_path: bool,
}

impl Secrets {
    /// The paths and the variables of whoever is running this.
    pub fn new(worktree: &Path, home: &Path, variables: impl IntoIterator<Item = (String, String)>) -> Self {
        let path = |path: &Path, name: &str| (path.to_string_lossy().into_owned(), name.to_owned());
        let paths = [path(worktree, "<worktree>"), path(home, "<home>")].into_iter().filter(|it| it.0.len() > 1);
        let mut all: Vec<_> = paths.map(|(text, name)| Secret { text, name, is_path: true }).collect();
        for (name, value) in variables {
            for line in value.lines().filter(|it| it.len() >= SHORTEST) {
                // Many variables hold one of those paths, and it says more to say which.
                if all.iter().all(|it| it.text != line) {
                    all.push(Secret { text: line.to_owned(), name: format!("<${name}>"), is_path: false });
                }
            }
        }
        all.sort_by_key(|it| Reverse(it.text.len()));
        Self { all }
    }

    /// The same text without them.
    pub(crate) fn hide(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for Secret { text: secret, name, is_path } in &self.all {
            text = replace(&text, secret, |after| (!is_path || !after.starts_with(is_in_names)).then_some((name, 0)));
        }
        for homes in ["/Users/", "/home/"] {
            text = replace(&text, homes, |after| {
                let owner = after.find(|it| !is_in_names(it) && it != '.').unwrap_or(after.len());
                (owner > 0).then_some(("<home>", owner))
            });
        }
        text
    }
}

fn is_in_names(it: char) -> bool {
    it.is_alphanumeric() || it == '-' || it == '_'
}

/// Replaces `what` where `with` says so from what comes after it: with which text, and how much more goes with it.
fn replace<S: AsRef<str>>(text: &str, what: &str, with: impl Fn(&str) -> Option<(S, usize)>) -> String {
    let (mut done, mut rest) = (String::new(), text);
    while let Some(start) = rest.find(what) {
        let end = start + what.len();
        if let Some((name, more)) = with(&rest[end..]) {
            done += &rest[..start];
            done += name.as_ref();
            rest = &rest[end + more..];
        } else {
            done += &rest[..end];
            rest = &rest[end..];
        }
    }
    done + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hide(text: &str) -> String {
        let variables = [
            ("TOKEN", "ghp_0123456789"),
            ("URL", "https://ghp_0123456789@example.com"),
            ("KEY", "-----BEGIN KEY-----\nc2VjcmV0c2VjcmV0\n-----END KEY-----"),
            ("PWD", "/Users/ada/work/project"),
            ("DB", "sqlite:///Users/ada/work/project/db?key=c2VjcmV0"),
            ("CI", "true"),
            ("EMPTY", ""),
        ];
        let variables = variables.map(|(name, value)| (name.into(), value.into()));
        Secrets::new(Path::new("/Users/ada/work/project"), Path::new("/Users/ada"), variables).hide(text)
    }

    #[test]
    fn values_become_the_names_of_their_variables() {
        assert_eq!(hide("got `ghp_0123456789`"), "got `<$TOKEN>`");
        assert_eq!(hide("https://ghp_0123456789@example.com/a"), "<$URL>/a", "the longest first");
        assert_eq!(hide("ghp_0123456789abc"), "<$TOKEN>abc", "also in the middle of something");
        assert_eq!(hide("line c2VjcmV0c2VjcmV0"), "line <$KEY>", "each line of a value is a value");
        assert_eq!(hide("this is true"), "this is true");
        assert_eq!(hide("no sqlite:///Users/ada/work/project/db?key=c2VjcmV0"), "no <$DB>", "also with a path inside");
    }

    #[test]
    fn paths_lose_the_name_of_their_owner() {
        assert_eq!(hide("/Users/ada/work/project/src/lib.rs:3"), "<worktree>/src/lib.rs:3");
        assert_eq!(hide("in /Users/ada/.cargo/registry"), "in <home>/.cargo/registry");
        assert_eq!(hide("/Users/grace/x and /home/linus/y, /home/ken"), "<home>/x and <home>/y, <home>");
        assert_eq!(hide("`/Users/grace`"), "`<home>`");
        assert_eq!(hide("/Users/ and /usr/lib stay"), "/Users/ and /usr/lib stay");
        assert_eq!(hide("/Users/adam/x"), "<home>/x", "somebody whose name begins like ours");
        assert_eq!(hide("/Users/ada/work/project-two"), "<home>/work/project-two");
    }

    #[test]
    fn a_home_that_is_the_root_does_not_eat_every_slash() {
        let secrets = Secrets::new(Path::new("/"), Path::new("/"), []);
        assert_eq!(secrets.hide("1 / 2 in /src/lib.rs"), "1 / 2 in /src/lib.rs");
    }
}
