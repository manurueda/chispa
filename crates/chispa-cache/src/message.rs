//! What rustc tells Cargo while it compiles: diagnostics, and which outputs are ready.

use std::borrow::Cow;
use std::path::Path;

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::roots::Roots;

/// One line of rustc's standard error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum Message {
    /// An output is ready: its name in the output directory, and what rustc calls its kind.
    Ready { name: String, emit: String },
    /// Anything else, as rustc wrote it, which is the same in every worktree.
    Text(String),
}

#[derive(Serialize, Deserialize)]
struct Artifact<'a> {
    #[serde(rename = "$message_type")]
    message_type: &'a str,
    #[serde(borrow)]
    artifact: Cow<'a, str>,
    emit: &'a str,
}

const ARTIFACT: &str = "artifact";

impl Message {
    /// Understands a line of a compile that writes in this directory.
    pub fn read(line: &str, out_dir: &Path) -> Self {
        // Few lines are about outputs, and the others can be long.
        let is_ready = line.starts_with(r#"{"$message_type":"artifact""#);
        let artifact = is_ready.then(|| serde_json::from_str::<Artifact>(line).ok()).flatten();
        let output = artifact.as_ref().and_then(|it| {
            let path = Path::new(&*it.artifact);
            (path.parent() == Some(out_dir)).then(|| path.file_name()?.to_str())?.zip(Some(it.emit))
        });
        match output {
            Some((name, emit)) => Self::Ready { name: name.into(), emit: emit.into() },
            None => Self::Text(line.into()),
        }
    }

    /// The line that Cargo should get here.
    pub fn line(&self, out_dir: &Path, roots: &Roots) -> String {
        match self {
            Self::Ready { name, emit } => {
                let artifact = out_dir.join(name).to_string_lossy().into_owned().into();
                // Texts can always be written as JSON.
                serde_json::to_string(&Artifact { message_type: ARTIFACT, artifact, emit }).unwrap_or_default()
            }
            Self::Text(line) => {
                let line = with_real_paths(line, roots);
                match roots.below_here(out_dir).filter(|_| self.names_a_file()) {
                    Some(from_here) => line.replace(&quoted(from_here), &quoted(out_dir)),
                    None => line.into_owned(),
                }
            }
        }
    }

    /// Whether it says where this worktree is.
    pub fn says_where(&self, roots: &Roots) -> bool {
        let Self::Text(line) = self else { return false };
        // JSON puts another character before these two.
        roots.are_in(line.replace("\\\"", "\"").replace("\\\\", "\\").as_bytes())
    }

    /// Whether it names a file that is only here. rustc writes a type that is too long for a message in one, and it
    /// does not say that it is an output.
    pub fn names_a_file(&self) -> bool {
        matches!(self, Self::Text(line) if line.contains(".long-type-"))
    }

    /// Whether some of it was drawn for a terminal. Cargo has every crate say a line that is only for it, and that one
    /// is the same for everybody. In a text there would be another character before these quotes.
    pub fn is_drawn(&self) -> bool {
        matches!(self, Self::Text(line) if line.contains(r#""rendered":""#))
    }

    /// Whether it complains about this machine and this moment, and not about the code. Whoever gets the
    /// result later has nothing to do with that.
    pub fn is_about_the_machine(&self) -> bool {
        #[derive(Deserialize)]
        struct Diagnostic {
            message: String,
        }
        let Self::Text(line) = self else { return false };
        // What is about the code has a place in it, or a code of its own.
        line.contains(r#""code":null,"level":"warning","spans":[],"#)
            && serde_json::from_str::<Diagnostic>(line)
                .is_ok_and(|it| ["jobserver", "incremental compilation"].iter().any(|what| it.message.contains(what)))
    }

    /// Whether it says that the compiler [has lost an object](lacks_an_object).
    pub fn lacks_an_object(&self) -> bool {
        matches!(self, Self::Text(line) if lacks_an_object(line))
    }

    /// Whether it is an error with a place in the code, and not one of the linker or of the machine.
    pub fn is_error_in_code(&self) -> bool {
        #[derive(Deserialize)]
        struct Diagnostic {
            level: String,
            spans: Vec<IgnoredAny>,
        }
        let Self::Text(line) = self else { return false };
        serde_json::from_str::<Diagnostic>(line).is_ok_and(|it| it.level == "error" && !it.spans.is_empty())
    }
}

/// Whether the compiler says in this line that it remembers a part of a crate, and not where its object is. It leaves
/// that if somebody deletes the target directory while it is writing there. Then it refuses each edit until somebody
/// deletes what it remembers too.
pub(crate) fn lacks_an_object(line: &str) -> bool {
    line.contains("should have an object file, but doesn't")
}

/// A diagnostic with the paths that it would have without us. We made rustc write relative ones.
pub(crate) fn with_real_paths<'a>(line: &'a str, roots: &Roots) -> Cow<'a, str> {
    let mut shown = Cow::Borrowed(line);
    for rest in line.split(r#""file_name":""#).skip(1) {
        let name = rest.split('"').next().unwrap_or_default();
        if let Some((directory, rest)) = roots.behind(name) {
            let directory = serde_json::to_string(directory).unwrap_or_default();
            // The same path is also in the text for people, in the same line.
            shown = shown.replace(name, &format!("{}/{rest}", directory.trim_matches('"'))).into();
        }
    }
    shown
}

/// How a message starts to name a file in a directory.
fn quoted(directory: &Path) -> String {
    let directory = serde_json::to_string(&directory.to_string_lossy()).unwrap_or_default();
    format!("'{}/", directory.trim_matches('"'))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use chispa_vandal::read_damaged;
    use serde_json::Value;

    use super::*;

    const OUT: &str = "/w/target/debug/build/leaf/2bc67de9803cd479/out";
    const READY: &str = r#"{"$message_type":"artifact","artifact":"/w/target/debug/build/leaf/2bc67de9803cd479/out/libleaf-2b.rmeta","emit":"metadata"}"#;
    const WARNING: &str = r#"{"$message_type":"diagnostic","message":"function `x` is never used","code":{"code":"dead_code","explanation":null},"level":"warning","spans":[{"file_name":"./target/debug/build/leaf/11/out/t.rs","label":null},{"file_name":"leaf/src/lib.rs"}],"children":[],"rendered":" \u001b[1m--> \u001b[0m./target/debug/build/leaf/11/out/t.rs:2:4\n --> leaf/src/lib.rs"}"#;

    fn roots(workspace: &str) -> Roots {
        Roots::of_member(Path::new(workspace))
    }

    #[test]
    fn an_output_that_is_ready_here_is_ready_there() {
        let message = Message::read(READY, Path::new(OUT));
        assert_eq!(message, Message::Ready { name: "libleaf-2b.rmeta".into(), emit: "metadata".into() });
        assert_eq!(message.line(Path::new(OUT), &roots("/w")), READY);
        let other = OUT.replace("/w", "/my \\\"other\"");
        let line = message.line(Path::new(&other), &roots("/w"));
        assert_eq!(Message::read(&line, Path::new(&other)), message, "{line}");
    }

    #[test]
    fn an_output_somewhere_else_is_only_text() {
        let line = READY.replace("/out/", "/out/deeper/");
        assert_eq!(Message::read(&line, Path::new(OUT)), Message::Text(line));
        assert_eq!(Message::read("thread panicked", Path::new(OUT)), Message::Text("thread panicked".into()));
    }

    #[test]
    fn a_damaged_line_is_only_text() {
        read_damaged(&[READY, WARNING], |bytes| {
            let line = String::from_utf8_lossy(bytes);
            let message = Message::read(&line, Path::new(OUT));
            assert!(message == Message::Text(line.into()) || message.line(Path::new(OUT), &roots("/w")).contains(OUT));
            let _ = (message.says_where(&roots("/w")), message.is_about_the_machine());
            let _ = message.line(Path::new(OUT), &roots("/other"));
        });
    }

    #[test]
    fn a_directory_is_noticed_however_json_writes_it() {
        for name in ["/w", "/my \"other\"", "/a\\b", "/a\\\"b\\"] {
            let says = |text: String| {
                let line = serde_json::json!({ "message": text, "rendered": "\u{1b}[1mwarning" }).to_string();
                Message::Text(line).says_where(&roots(name))
            };
            assert!(says(format!("written to '{name}/target/debug/leaf.txt'")), "{name}");
            assert!(!says("written to '/v/target/debug/leaf.txt'".into()), "{name}");
        }
    }

    /// Every kind of line that rustc 1.100.1 writes, as it wrote them for a crate with a function that nobody uses. It
    /// says when each part starts and ends with `--json=timings`, and something about the future with
    /// `-Zfuture-incompat-test`.
    const KINDS: &str = include_str!("message-kinds.txt");

    #[test]
    fn only_what_is_for_people_is_drawn() {
        let is_drawn = |line: &str| Message::read(line, Path::new("")).is_drawn();
        let kinds = |drawn: bool| -> BTreeSet<String> {
            let lines = KINDS.lines().filter(|it| is_drawn(it) == drawn);
            let kind =
                |line: &str| serde_json::from_str::<Value>(line).unwrap()["$message_type"].as_str().map(String::from);
            lines.filter_map(kind).collect()
        };
        assert_eq!(kinds(true), ["diagnostic", "future_incompat"].map(String::from).into());
        assert_eq!(kinds(false), ["artifact", "section_timing", "unused_extern"].map(String::from).into());
        // The next one that is only for Cargo, and one that nobody has drawn about a text that looks as if somebody
        // had.
        for line in [r#"{"$message_type":"new"}"#, r#"{"message":"expected `\"rendered\":\"x\"`","rendered":null}"#] {
            assert!(!is_drawn(line), "{line}");
        }
    }

    #[test]
    fn an_error_in_the_code_has_a_place_in_it() {
        let error = WARNING.replace(r#""level":"warning""#, r#""level":"error""#);
        let of_the_linker = r#"{"message":"linking with `cc` failed","code":null,"level":"error","spans":[]}"#;
        for (line, is_one) in [(&*error, true), (WARNING, false), (of_the_linker, false), (READY, false), ("ow", false)]
        {
            assert_eq!(Message::Text(line.into()).is_error_in_code(), is_one, "{line}");
        }
    }

    #[test]
    fn a_diagnostic_has_the_paths_it_would_have_without_us() {
        let shown = with_real_paths(WARNING, &roots("/w"));
        assert_eq!(shown, WARNING.replace("./target/debug/", "/w/target/debug/"));
        let there = Message::Text(WARNING.into()).line(Path::new(OUT), &roots("/other"));
        assert_eq!(there, WARNING.replace("./target/debug/", "/other/target/debug/"));
        let both = WARNING.replace(r#""leaf/src/lib.rs"#, r#""./target/debug/build/leaf/11/out/u.rs"#);
        assert_eq!(with_real_paths(&both, &roots("/w")), both.replace("./target/debug/", "/w/target/debug/"));
        let outside = WARNING.replace("./target/debug/build/leaf/11/out/t.rs", "./src/lib.rs");
        assert_eq!(with_real_paths(&outside, &roots("/w")), outside.replace("./src/", "/w/src/"));
    }

    /// It says where the file is from where rustc runs, if that is how we named the directory to it.
    #[test]
    fn a_file_that_a_diagnostic_names_has_its_whole_name() {
        let line = |file: &str| WARNING.replace(" is never used", &format!(" is long: see '{file}'"));
        let file = format!("{OUT}/leaf-2b.long-type-71.txt");
        let from_here = Message::Text(line(file.strip_prefix("/w/").unwrap()));
        assert!(from_here.names_a_file() && !Message::Text(WARNING.into()).names_a_file());
        let shown = line(&file).replace("./target/debug/", "/w/target/debug/");
        for message in [from_here, Message::Text(line(&file))] {
            assert_eq!(message.line(Path::new(OUT), &roots("/w")), shown);
        }
    }

    #[test]
    fn what_has_nothing_of_ours_is_not_touched() {
        let line = WARNING.replace("./target", "/usr");
        assert!(matches!(with_real_paths(&line, &roots("/w")), Cow::Borrowed(same) if same == line));
    }

    #[test]
    fn complaints_about_the_machine_are_told_apart() {
        let about = |line: &str| Message::Text(line.into()).is_about_the_machine();
        assert!(!about(WARNING));
        for (message, is_about_it) in [
            ("2 warnings emitted", false),
            ("unstable feature specified for `-Ctarget-feature`: `x`", false),
            ("hard linking files in the incremental compilation cache failed. copying files instead", true),
        ] {
            let line = format!(
                r#"{{"$message_type":"diagnostic","message":"{message}","code":null,"level":"warning","spans":[],"children":[],"rendered":"x"}}"#
            );
            assert_eq!(about(&line), is_about_it, "{message}");
        }
        assert!(about(
            r#"{"$message_type":"diagnostic","message":"failed to connect to jobserver from environment variable","code":null,"level":"warning","spans":[],"children":[{"message":"the build environment is likely misconfigured","code":null,"level":"note","spans":[],"children":[],"rendered":null}],"rendered":"x"}"#
        ));
    }
}
