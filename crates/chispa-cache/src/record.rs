//! What we keep of a compile, to do as if it happened again.

use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use crate::arguments::Compile;
use crate::dep_info::DepInfo;
use crate::message::Message;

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
    /// Whether rustc remembered nothing of the crate when it made this. Otherwise what it shows is written in another order.
    pub from_nothing: bool,
    /// The name that it has with every version that is the same for rustc, if we can tell.
    pub placed: Option<Digest>,
    /// The name of what it shows to other crates, if we can tell. It is the same for every version that shows the same.
    pub shows: Option<Digest>,
    /// The names in the output directory, and what is in them.
    pub outputs: Vec<(String, Digest)>,
    #[serde(flatten)]
    pub said: Said,
}

/// What the compiler said, to Cargo and to people.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Said {
    /// The width of the terminal that its messages were drawn for, if any was drawn.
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
        self.width.as_ref().is_none_or(|it| *it == compile.width.clone().unwrap_or_default())
    }
}
