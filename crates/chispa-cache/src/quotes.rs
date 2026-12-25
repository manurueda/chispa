//! The lines of the sources that rustc shows in its messages.
//!
//! While all its code is in the same place, what rustc says of a crate is the same. But it shows whole lines, with
//! their comments. Whoever repeats a message for another version has to know that the lines are the same too.

use std::collections::BTreeMap;

use chispa_store::Digest;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::inputs;
use crate::message::Message;
use crate::roots::Roots;

/// The files that some messages show, each with the last line of it that they show, and what it says up to there.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Quotes(BTreeMap<String, (usize, Digest)>);

impl Quotes {
    /// Nothing if one of the messages cannot be understood, because then nobody knows what it shows.
    pub fn of(messages: &[Message], roots: &Roots) -> Option<Self> {
        let mut last = BTreeMap::new();
        for message in messages {
            let Message::Text(line) = message else { continue };
            for (file, line) in places(&serde_json::from_str(line).ok()?) {
                // We made rustc write some of them in another way.
                let whole = roots.behind(file).map(|(directory, rest)| format!("{directory}/{rest}"));
                let known = last.entry(roots.name(whole.as_deref().unwrap_or(file))).or_insert(line);
                *known = line.max(*known);
            }
        }
        let quote = |(file, line): (String, usize)| {
            let text = start(&file, line, roots);
            (file, (line, text))
        };
        Some(Self(last.into_iter().map(quote).collect()))
    }

    /// Whether the files say the same there now.
    pub fn hold(&self, roots: &Roots) -> bool {
        self.0.iter().all(|(file, (line, text))| start(file, *line, roots) == *text)
    }
}

/// The places that a message is about, however deep they are in it: a file and the last line.
fn places(said: &Value) -> Vec<(&str, usize)> {
    let place = || Some((said.get("file_name")?.as_str()?, said.get("line_end")?.as_u64()? as usize));
    let inside: Vec<_> = match said {
        Value::Array(all) => all.iter().collect(),
        Value::Object(all) => all.values().collect(),
        _ => Vec::new(),
    };
    place().into_iter().chain(inside.into_iter().flat_map(places)).collect()
}

/// What a file says up to the end of a line. If it is not there it says nothing, and rustc showed nothing of it either:
/// so it is with the macros of the standard library.
fn start(file: &str, line: usize, roots: &Roots) -> Digest {
    let text = inputs::read(&roots.path(file)).unwrap_or_default();
    let end = text.split_inclusive(|it| *it == b'\n').take(line).map(<[u8]>::len).sum();
    Digest::of(&text[..end])
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::process::Command;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;

    fn write(worktree: &Path, file: &str, text: &str) {
        let file = worktree.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn warning(spans: &str, children: &str) -> Message {
        Message::Text(format!(r#"{{"message":"unused","spans":[{spans}],"children":[{children}],"rendered":"…"}}"#))
    }

    fn span(file: &str, line: usize, expansion: &str) -> String {
        format!(r#"{{"file_name":"{file}","line_start":1,"line_end":{line},"expansion":{expansion}}}"#)
    }

    #[test]
    fn they_hold_while_the_lines_that_are_shown_say_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let roots = Roots::of_member(dir.path());
        let (one, table) = ("leaf/src/lib.rs", "target/debug/build/leaf/1bc67de9803cd479/out/table.rs");
        let clean = || [one, table].map(|it| write(dir.path(), it, "a // A.\nb // B.\nc // C.\nd // D."));
        clean();
        let macros = span("/rustc/0/library/core/src/lib.rs", 7, "null");
        let inside = format!(r#"{{"span":{}}}"#, span(one, 2, "null"));
        let note = warning(&span(&format!("./{table}"), 3, "null"), "");
        let Message::Text(note) = note else { unreachable!() };
        let said = [warning(&span(one, 1, &inside), &note), warning(&macros, "")];
        let quotes = Quotes::of(&said, &roots).unwrap();
        for (file, text, holds) in [
            (one, "a // A.\nb // B.\nc // Other.\nd // D.", true),
            (one, "a // A.\nb // B.", false),
            (one, "a // A.\nb // Other.\nc // C.\nd // D.", false),
            (one, "a // Other.\nb // B.\nc // C.\nd // D.", false),
            (table, "a // A.\nb // B.\nc // C.\nd // Other.", true),
            (table, "a // A.\nb // B.\nc // Other.\nd // D.", false),
        ] {
            write(dir.path(), file, text);
            assert_eq!(quotes.hold(&roots), holds, "{file} {text}");
            clean();
        }
        assert!(quotes.hold(&roots));
        assert!(Quotes::of(&[], &roots).unwrap().hold(&roots));
    }

    /// A macro can print what looks like a message, with any name in it. Whoever opens a pipe waits until somebody
    /// writes.
    #[test]
    fn what_is_not_a_file_shows_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Command::new("mkfifo").arg(dir.path().join("pipe")).status().unwrap().success());
        let (say, hear) = mpsc::channel();
        thread::spawn(move || {
            let roots = Roots::of_member(dir.path());
            let quotes = Quotes::of(&[warning(&span("pipe", 1, "null"), "")], &roots).unwrap();
            say.send(quotes.hold(&roots))
        });
        assert_eq!(hear.recv_timeout(Duration::from_secs(60)), Ok(true), "it never ends");
    }

    #[test]
    fn nobody_knows_what_an_odd_message_shows() {
        let roots = Roots::of_member(Path::new("/w"));
        assert_eq!(Quotes::of(&[Message::Text("LLVM is not happy".into())], &roots), None);
        let ready = Message::Ready { name: "leaf.d".into(), emit: "dep-info".into() };
        assert_eq!(Quotes::of(&[ready], &roots), Some(Quotes(BTreeMap::new())));
    }
}
