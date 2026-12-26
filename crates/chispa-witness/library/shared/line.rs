//! The log: what those who write it and those who read it have to agree on.
//!
//! It is a file that all the watched programs have in their memory at once. So there is no open file that a program
//! could find, count or close, and what somebody wrote is there even if they are killed right after.

use core::sync::atomic::{AtomicU32, AtomicU64};

/// What a log starts with. If anything below changes, so does this.
pub const MAGIC: u64 = u64::from_le_bytes(*b"witness3");

/// How long a log can be. The file has holes, so it only takes the room of what is written in it.
pub const SIZE: usize = 64 << 20;

/// Every line starts at a multiple of this.
pub const STEP: usize = 8;

/// What comes before the first line.
#[repr(C)]
pub struct Head {
    pub magic: u64,
    /// Where the next line goes. If it is past the end, something did not fit.
    pub end: AtomicU64,
    /// The number of the next process.
    pub processes: AtomicU64,
    /// How many times somebody has changed where a path leads to.
    pub turns: AtomicU64,
    /// The programs and libraries where somebody has already looked for what does not pass by us. If there are more, it
    /// only takes longer.
    pub looked_in: [AtomicU64; 64],
}

/// What comes before the text of a line.
#[repr(C)]
pub struct Line {
    /// The length of the text, plus one. It is written last: where there is a zero, somebody did not finish.
    pub size: AtomicU32,
    /// The number of the process that wrote it.
    pub process: u32,
    /// Where the log ended before the process did what the line says. What the lines before that point say had
    /// already happened. What the others say may have happened after.
    pub since: u32,
    pub event: u8,
    pub detail: u8,
    pub unused: u16,
}

/// Events, with the number that stands for each one.
macro_rules! events {
    ($($(#[$what:meta])* $event:ident,)*) => {
        /// What a line says.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum Event {
            $($(#[$what])* $event,)*
        }

        /// All of them, for whoever reads. The place of each one is its number.
        #[allow(dead_code)]
        pub const EVENTS: &[Event] = &[$(Event::$event,)*];
    };
}

events! {
    // Processes. Their text starts with a number of 4 bytes.
    /// It has arrived: its pid, a number of 8 bytes that the system never gives to another process, and its program.
    Arrives,
    /// Starts another one: the number that we gave to that process, and its program.
    Starts,
    /// Before starting another one, changes a variable for it: its number, and the name of the variable.
    Gives,
    /// Before starting another one that nobody will see, gives it a word: its number, and the word. The first one is
    /// what it is called.
    Passes,
    /// Before starting another one that nobody will see, chooses where: its number, and the folder.
    StartsIn,
    /// In the end, that process did not start: its number.
    DoesNotStart,
    /// It has started a program: the pid.
    Runs,
    /// Asks something about a process, or sends it a signal: the pid.
    Reaches,

    // Files and folders. Their text is a path, absolute but otherwise as somebody gave it.
    /// Opens a file to read it.
    Reads,
    /// Asks which names a folder has.
    Lists,
    /// Asks for its size, its dates or whose it is.
    Measures,
    /// Learns that it is there, and nothing else.
    Finds,
    /// Learns whether it is a link, and where it leads.
    Follows,
    /// Learns that it is not there.
    Misses,
    /// The system does not let it look. The detail is the error.
    IsRefused,
    /// Reads something of a file that is not its content, its size or its dates.
    ReadsMore,
    /// Reads all that there is below a folder.
    ReadsAll,
    /// Makes it, or empties it. What was there before does not matter any more.
    Makes,
    /// Changes something and leaves the rest.
    Changes,
    /// Removes it.
    Removes,
    /// Moves it to another place, which comes after a zero.
    Moves,
    /// Gives a file a second name, which comes after a zero.
    Doubles,
    /// Makes a link. After a zero, where it leads.
    Links,

    // Variables. Their text is a name.
    /// Asks for a variable.
    Asks,
    /// Gives a value to a variable, or takes it away.
    Sets,
    /// Goes through all of them.
    AsksForAll,

    // Everything else.
    /// Asks for the date.
    AsksForTheDate,
    /// Asks which folder it is in, or where its program is.
    AsksWhereItIs,
    /// Asks something about the machine or its users: what.
    AsksAboutTheMachine,
    /// Takes an address, for others to connect to it. The address is as the system wants it.
    Takes,
    /// Connects to an address, or sends something there.
    Connects,
    /// Uses something that has a path and is not a file: a device, or a way to talk with another program.
    Talks,
    /// Looks for a machine by its name.
    LooksUp,
    /// Calls a function of the system that we know nothing about: its name.
    Calls,
    /// Does something with consequences that we cannot follow: what, for people.
    Loses,
    /// Does something whose answer can change although no file does: what, for people.
    Depends,

    // What a compiler does itself, and not its macros.
    /// Opens a library: its path.
    CompilerOpens,
    /// Starts a program: what it calls it, which may be only a name.
    CompilerStarts,
}

/// More about what happened.
pub mod detail {
    /// It is about the path itself, even if it is a link.
    pub const ITSELF: u8 = 1;
    /// There was nothing there before.
    pub const NEW: u8 = 2;
    /// What is missing could be the folder where the path would be.
    pub const ITS_FOLDER: u8 = 4;
    /// There was nothing there before, but the program does not know.
    pub const NEW_IN_SILENCE: u8 = 8;
    /// What moves is a file, and not a folder with others.
    pub const A_FILE: u8 = 16;

    /// Nobody will see what the program that starts does.
    pub const UNSEEN: u8 = 1;
    /// It is not a program that starts, but a copy of this process.
    pub const COPY: u8 = 2;
}
