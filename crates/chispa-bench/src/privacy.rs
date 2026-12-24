//! Keeps who measured, and where, out of what gets published.
//!
//! We only write down what the protocol lists, and none of that is private. But people write commands
//! and variables in scenarios, and those have paths. So every line passes through here.

use serde_json::Value;

use crate::machine::Ask;

const HIDDEN: &str = "[private]";

/// What must never be written.
#[derive(Debug, Clone, Default)]
pub struct Private {
    home: Option<String>,
    names: Vec<String>,
}

impl Private {
    /// Asks this machine for the names of its owner and of itself.
    pub fn read(home: Option<String>, ask: Ask) -> Self {
        let host = ask(&["hostname"]);
        let first_part = host.as_deref().and_then(|host| host.split('.').next()).map(str::to_owned);
        let computer = ["ComputerName", "LocalHostName"].map(|name| ask(&["scutil", "--get", name]));
        let person = [ask(&["id", "-un"]), ask(&["id", "-F"])];
        let names = person.into_iter().chain(computer).chain([host, first_part]);
        let mut names: Vec<String> = names.flatten().filter(|name| !name.is_empty()).collect();
        // The longest goes first, because a short one may be part of it.
        names.sort_by_key(|name| std::cmp::Reverse(name.len()));
        Self { home: home.filter(|home| home.len() > 1), names }
    }

    /// Hides them wherever they are in a value. Of a path inside the home directory only the last part stays.
    pub fn hide(&self, value: &mut Value) {
        match value {
            Value::String(text) => *text = self.hide_in(text),
            Value::Array(values) => values.iter_mut().for_each(|value| self.hide(value)),
            Value::Object(fields) => fields.values_mut().for_each(|value| self.hide(value)),
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }

    fn hide_in(&self, text: &str) -> String {
        let text = self.home.iter().fold(text.to_owned(), |text, home| without_home(&text, home));
        self.names.iter().fold(text, |text, name| without_name(&text, name))
    }
}

fn without_home(text: &str, home: &str) -> String {
    let (mut shown, mut rest) = (String::new(), text);
    while let Some(at) = rest.find(home) {
        let path = &rest[at + home.len()..];
        shown += &rest[..at];
        if path.starts_with(|next: char| next.is_alphanumeric() || "-_.".contains(next)) {
            // The home of somebody whose name starts the same.
            shown += home;
            rest = path;
            continue;
        }
        shown += "~";
        rest = path;
        if path.starts_with('/') {
            // A path may have spaces, so one of them does not end it. Hiding too much is the better mistake.
            let ends = [path.find(" -"), path.find(['"', '\'', ':', ',', ';', '='])];
            let (path, after) = path.split_at(ends.into_iter().flatten().min().unwrap_or(path.len()));
            if let Some(last) = path.rsplit('/').find(|part| !part.is_empty()) {
                shown += "/…/";
                shown += last;
            }
            rest = after;
        }
    }
    shown + rest
}

fn without_name(text: &str, name: &str) -> String {
    let mut shown = String::new();
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        let is_name = rest.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name));
        let inside_a_word = shown.ends_with(char::is_alphanumeric)
            || rest.get(name.len()..).is_some_and(|after| after.starts_with(char::is_alphanumeric));
        if is_name && !inside_a_word {
            shown += HIDDEN;
            rest = &rest[name.len()..];
        } else {
            shown.push(next);
            rest = &rest[next.len_utf8()..];
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn private() -> Private {
        Private::read(Some("/Users/ana".into()), &|command| match command {
            ["id", "-un"] => Some("ana".into()),
            ["id", "-F"] => Some("Ana Ruiz".into()),
            ["hostname"] => Some("anas-mac.local".into()),
            ["scutil", "--get", "ComputerName"] => Some("Ana’s Mac".into()),
            _ => None,
        })
    }

    #[test]
    fn a_path_at_home_keeps_only_its_last_part() {
        let hidden = private().hide_in("-C linker=/Users/ana/secret-project/bin/wild -C link-arg=-v:/Users/ana/x");
        assert_eq!(hidden, "-C linker=~/…/wild -C link-arg=-v:~/…/x");
        assert_eq!(private().hide_in("cd /Users/ana && ls"), "cd ~ && ls");
        assert_eq!(private().hide_in("cp /Users/ana/my client/a b"), "cp ~/…/a b", "a space does not end a path");
        assert_eq!(private().hide_in("/Users/anabel/x"), "/Users/anabel/x", "somebody else");
    }

    #[test]
    fn names_are_hidden_but_not_words_that_contain_them() {
        assert_eq!(
            private().hide_in("ana@anas-mac runs a banana on /Volumes/Ana Ruiz"),
            "[private]@[private] runs a banana on /Volumes/[private]"
        );
        assert_eq!(private().hide_in("anas-mac.local, Ana’s Mac"), "[private], [private]");
    }

    #[test]
    fn it_looks_at_every_value_of_a_line() {
        let mut line = json!({"env": {"A": "/Users/ana/b"}, "list": ["ana", 3, null], "n": 1});
        private().hide(&mut line);
        assert_eq!(line, json!({"env": {"A": "~/…/b"}, "list": ["[private]", 3, null], "n": 1}));
    }

    #[test]
    fn with_nothing_to_hide_nothing_changes() {
        let nobody = Private::read(None, &|_| Some(String::new()));
        assert_eq!(nobody.hide_in("cargo build --target-dir /x"), "cargo build --target-dir /x");
    }
}
