//! What a file is cut into.

use blake3::Hasher;
use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use crate::names::Name;

/// A module, and what is in it if its items are in this file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Module {
    pub name: String,
    pub is_public: bool,
    /// Its attributes, and what else there is in front of its items.
    pub header: Digest,
    /// Whether rustc compiles it, with tests and without them. `None` is that we cannot tell.
    pub is_compiled: [Option<bool>; 2],
    pub place: Place,
    /// The path of each `*`.
    pub stars: Vec<Vec<Name>>,
    pub modules: Vec<Module>,
    /// The macros that it calls between its items with nothing in the brackets. What they write can have more modules.
    pub calls: Vec<Name>,
    pub pieces: Vec<Piece>,
}

/// Where the items of a module are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum Place {
    /// Between its braces. The modules in it have their files in this directory, if a `#[path]` says so.
    Here(Option<String>),
    /// In another file.
    File {
        /// What each `#[path]` says. If there are several, conditions that we cannot check decide.
        paths: Vec<String>,
        /// It can also be where modules usually are.
        is_usual: bool,
    },
}

/// Some code that other crates need whole or not at all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "Kept", into = "Kept")]
pub(crate) struct Piece {
    /// The start of a digest of what it says, without what nobody else needs. A crate has thousands of these.
    pub digest: u64,
    pub kind: Kind,
    pub reach: Reach,
    /// Who mentions one of these mentions it. The first one is what it is called, and a trait has more.
    pub names: Vec<Name>,
    /// Nobody can use it without mentioning each of these.
    pub needs: Vec<Name>,
    pub mentions: Vec<Name>,
}

/// The same without the names of the fields, which would be longer than what they have.
type Kept = (u64, Kind, Reach, Vec<Name>, Vec<Name>, Vec<Name>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum Kind {
    Code,
    /// Code that could mean something else if its module imported another trait.
    UsesTraits,
    /// A macro, so what it mentions is looked for wherever somebody calls it.
    Macro,
    /// It says that there is a module.
    AModule,
    /// It imports something that can be a trait. Those bring methods, and nobody mentions the trait to call them.
    ATrait,
    /// It imports something that is not a trait, if this is the standard library and not a module of the crate.
    OfStd(Name),
    /// It imports something of this crate, which has this path.
    Ours(Vec<Name>),
    /// The names in a module that can hide a trait that comes with a `*`.
    Names,
}

impl Kind {
    pub fn is_import(&self) -> bool {
        matches!(self, Self::ATrait | Self::OfStd(_) | Self::Ours(_))
    }
}

/// Why other crates can need a piece.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) enum Reach {
    Always,
    /// It is public, so they need it if they can get to its module.
    WithModule,
    /// Something that they need has to mention it.
    ByName,
    /// The same, but only its module and those inside can: it is private.
    FromInside,
}

impl Piece {
    /// Something that everybody needs, until we know more of it.
    pub fn new(says: &Hasher) -> Self {
        let [a, b, c, d, e, f, g, h, ..] = *says.finalize().as_bytes();
        Self {
            digest: u64::from_le_bytes([a, b, c, d, e, f, g, h]),
            kind: Kind::Code,
            reach: Reach::Always,
            names: Vec::new(),
            needs: Vec::new(),
            mentions: Vec::new(),
        }
    }
}

impl From<Kept> for Piece {
    fn from((digest, kind, reach, names, needs, mentions): Kept) -> Self {
        Self { digest, kind, reach, names, needs, mentions }
    }
}

impl From<Piece> for Kept {
    fn from(it: Piece) -> Self {
        (it.digest, it.kind, it.reach, it.names, it.needs, it.mentions)
    }
}
