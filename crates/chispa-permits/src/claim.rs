//! What somebody holds, or is waiting for.

use std::fmt;
use std::num::ParseIntError;
use std::str::FromStr;
use std::time::Duration;

/// The client of what belongs to no build, such as whatever `chispa reserve` starts. No process has this number.
///
/// A build can always run one job. That is little if it is a compiler, but these take half of the machine for minutes,
/// and each command of an agent comes from another shell. So all of them count as one.
pub const RESERVED: u32 = 0;

/// Who goes first. What a person is waiting for comes before what nobody is looking at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// A fast answer somebody is waiting for.
    Answer = 1,
    /// A confirmation somebody is waiting for.
    Awaited = 2,
    /// A confirmation started by a pause or a checkpoint.
    Background = 3,
}

impl Priority {
    /// The most urgent one first.
    pub const ALL: [Self; 3] = [Self::Answer, Self::Awaited, Self::Background];

    pub(crate) fn from_number(number: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|it| *it as u8 == number)
    }

    /// What it is called where one program tells another how urgent its work is.
    pub fn name(self) -> &'static str {
        match self {
            Self::Answer => "answer",
            Self::Awaited => "awaited",
            Self::Background => "background",
        }
    }

    /// Whether a person is waiting for it.
    pub(crate) fn is_awaited(self) -> bool {
        matches!(self, Self::Answer | Self::Awaited)
    }

    /// Whether whoever does it runs it so that the system gives the processor to others first.
    pub(crate) fn gives_way(self) -> bool {
        !self.is_awaited()
    }

    /// How much older than an urgent request one of these has to be to go before it. Since it is
    /// finite, everything gets its turn. Since it is fixed, two requests never swap places.
    const fn handicap(self) -> Duration {
        Duration::from_secs(match self {
            Self::Answer => 0,
            Self::Awaited => 5,
            Self::Background => 30,
        })
    }
}

/// What somebody holds, or is waiting for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    /// What it is for, in the words of whoever asked.
    pub name: String,
    /// The build it belongs to.
    pub client: u32,
    /// The process that asked.
    pub process: u32,
    /// Cores it counts for.
    pub cores: u32,
    /// Memory it is expected to need, in bytes.
    pub bytes: u64,
    /// How urgent it is.
    pub priority: Priority,
    pub(crate) state: State,
    pub(crate) id: Id,
    /// The permit that this is a part of, if it was asked for by something that runs under one.
    pub(crate) within: Option<Id>,
}

/// Tells one claim from any other, before or after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Id {
    /// When it was asked for, on the clock that every process shares.
    pub arrived: Duration,
    /// Where in the shared table it is written.
    pub row: usize,
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.arrived.as_nanos(), self.row)
    }
}

impl FromStr for Id {
    type Err = ParseIntError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (arrived, row) = text.split_once('.').unwrap_or((text, ""));
        Ok(Self { arrived: Duration::from_nanos(arrived.parse()?), row: row.parse()? })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Waiting,
    /// It started, and was told that it may use this many threads.
    Held {
        threads: u32,
    },
}

impl Claim {
    /// It runs from now on. Without a limit, it counts for as many threads as cores.
    pub(crate) fn start(&mut self, threads: Option<u32>) {
        self.state = State::Held { threads: threads.unwrap_or(self.cores) };
    }

    /// Whether it has started. If not, it is waiting for its turn.
    pub fn is_held(&self) -> bool {
        matches!(self.state, State::Held { .. })
    }

    /// Whether it belongs to no build.
    pub(crate) fn is_reserved(&self) -> bool {
        self.client == RESERVED
    }

    /// Its place in the queue: the lowest goes first.
    pub(crate) fn turn(&self) -> Duration {
        self.id.arrived + self.priority.handicap()
    }

    /// Whether it goes before another one, if both are waiting. No two are ever level.
    pub(crate) fn goes_before(&self, other: &Self) -> bool {
        (self.turn(), self.id.row) < (other.turn(), other.id.row)
    }
}
