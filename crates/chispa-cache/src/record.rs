//! What we keep of a compile, to do as if it happened again.

use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use crate::arguments::Compile;
use crate::dep_info::DepInfo;
use crate::message::Message;
use crate::sources::Sources;

/// What ties a result to the worktree where it was made.
#[derive(Serialize, Deserialize)]
pub(crate) struct Tie {
    /// The digest of its directories.
    pub to: Digest,
    pub why: String,
}

/// A result, in the words that mean the same in every worktree. What it was made from is in its name.
#[derive(Serialize, Deserialize)]
pub(crate) struct Record {
    /// The only place where it is good, if it is not good everywhere.
    pub tie: Option<Tie>,
    /// The ways to say where the directory of the profile is where it was made, if it is a program that somebody will
    /// run. The names of its objects start with one of them.
    pub made_in: Vec<String>,
    /// Whether rustc remembered nothing of the crate when it made this. Otherwise what it shows is written in another
    /// order.
    pub from_nothing: bool,
    /// The name that it has with every version that is the same for rustc, if we can tell.
    pub placed: Option<Digest>,
    /// The name of what it shows to other crates, if we can tell. It is the same for every version that shows the same.
    pub shows: Option<Digest>,
    /// What gives it those two names, if nobody needed them when it was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unnamed: Option<Sources>,
    /// The names in the output directory, and what is in them.
    pub outputs: Vec<(String, Digest)>,
    #[serde(flatten)]
    pub said: Said,
}

/// What the compiler said, to Cargo and to people.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Said {
    /// The width of the terminal that the compiler was told, if there was one. Its messages were drawn for that.
    pub width: Option<String>,
    /// The name of the list of inputs that Cargo reads, and what it says.
    pub list: (String, DepInfo),
    pub messages: Vec<Message>,
    pub stdout: String,
    /// Processor time that it needed, in milliseconds.
    pub cost: u64,
}

impl Record {
    /// The names of everything that it puts in the output directory.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.outputs.iter().map(|it| &*it.0).chain([&*self.said.list.0])
    }
}

impl Said {
    /// Whether its messages can be shown to whoever asks for this compile.
    pub fn fits(&self, compile: &Compile) -> bool {
        self.width == compile.width || !self.messages.iter().any(Message::is_drawn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_drawing_is_for_one_width() {
        let width = |it: &str| (it != "none").then(|| it.to_owned());
        let fits = |line: &str, was: &str, is: &str| {
            let messages = vec![Message::Text(line.into())];
            let said = Said { width: width(was), list: Default::default(), messages, stdout: String::new(), cost: 0 };
            said.fits(&Compile { width: width(is), ..Compile::default() })
        };
        let (drawn, for_cargo) = (r#"{"rendered":"warning"}"#, r#"{"unused_extern_names":[]}"#);
        for (was, is, is_same) in [
            ("80", "80", true),
            ("none", "none", true),
            ("80", "120", false),
            ("80", "none", false),
            ("none", "80", false),
        ] {
            assert_eq!((fits(drawn, was, is), fits(for_cargo, was, is)), (is_same, true), "{was} and {is}");
        }
    }
}
