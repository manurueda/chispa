//! Which processes there were, and what each one got from the one that started it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use crate::Blind;
use crate::alive::is_running;
use crate::line::detail;
use crate::log::{DAMAGED, Entry, FIRST};

#[derive(Default)]
pub(crate) struct Processes {
    /// By the number that we gave to each one.
    all: BTreeMap<u32, Process>,
    /// What each one is going to get. We hear of it before it starts.
    gifts: HashMap<u32, Gifts>,
    /// The number that the system gave to each one that started.
    pids: HashSet<i32>,
    /// Those that somebody asked about, or sent a signal to.
    reached: HashSet<i32>,
}

/// What a program gets from the one that starts it.
#[derive(Default)]
pub(crate) struct Gifts {
    /// The names of the variables that the other one changed.
    pub variables: Vec<String>,
    /// What it is called and what it has to do, if nobody can see it.
    pub words: Vec<OsString>,
    /// Where it starts, if nobody can see it.
    pub folder: Option<PathBuf>,
}

struct Process {
    /// As whoever started it called it.
    program: PathBuf,
    /// As it says itself, which is another one if that was a script or a link. A copy says nothing.
    itself: Option<PathBuf>,
    /// Whether the programs had made it themselves.
    is_theirs: bool,
    /// What whoever started it knew about it.
    detail: u8,
    /// Its pid, and another number that is only its own, once it says that it is here.
    arrived: Option<(i32, u64)>,
    /// The variables that the programs gave it or that it changed, and since when.
    variables: HashMap<String, u32>,
}

impl Processes {
    /// What a program that has not started yet is going to get.
    pub fn gifts(&mut self, number: u32) -> &mut Gifts {
        self.gifts.entry(number).or_default()
    }

    /// A process starts a program, or a copy of itself. Gives what the program got.
    pub fn start(&mut self, entry: &Entry, number: u32, program: PathBuf, is_theirs: bool) -> Result<Gifts, Blind> {
        let gifts = self.gifts.remove(&number).unwrap_or_default();
        let mut variables: HashMap<_, _> = gifts.variables.iter().map(|name| (name.clone(), 0)).collect();
        let mut itself = None;
        if let Some(parent) = self.all.get(&entry.process) {
            // It also gets what the one that starts it had changed for itself.
            let changed = parent.variables.iter().filter(|(_, at)| **at < entry.since);
            variables.extend(changed.map(|(name, _)| (name.clone(), 0)));
            itself = parent.itself.clone().filter(|_| entry.detail & detail::COPY != 0);
        }
        let process = Process { program, itself, is_theirs, detail: entry.detail, arrived: None, variables };
        self.all.insert(number, process).map_or(Ok(gifts), |_| Err(Blind::unseen(DAMAGED)))
    }

    /// One says that it is here. Gives its program, if the programs did not make it themselves.
    pub fn arrive(
        &mut self,
        number: u32,
        pid: i32,
        identity: u64,
        itself: Option<PathBuf>,
    ) -> Result<Option<PathBuf>, Blind> {
        self.has_pid(pid);
        let process = self.get(number)?;
        process.arrived = Some((pid, identity));
        process.itself = itself.or_else(|| process.itself.take());
        let is_a_copy = process.detail & detail::COPY != 0;
        Ok((!process.is_theirs && !is_a_copy).then(|| process.program.clone()))
    }

    pub fn program(&self, number: u32) -> Option<&PathBuf> {
        self.all.get(&number).map(|it| &it.program)
    }

    /// Where the program of a process really is.
    pub fn itself(&mut self, number: u32) -> Result<PathBuf, Blind> {
        self.get(number)?.itself.clone().ok_or_else(|| Blind::unseen(DAMAGED))
    }

    /// Whether a process has said that it is here.
    pub fn has_arrived(&self, number: u32) -> bool {
        self.all.get(&number).is_some_and(|it| it.arrived.is_some())
    }

    pub fn has_pid(&mut self, pid: i32) {
        self.pids.insert(pid);
    }

    pub fn reach(&mut self, pid: i32) {
        self.reached.insert(pid);
    }

    /// A process gives a value to a variable, or takes it away.
    pub fn set(&mut self, entry: &Entry, variable: String) -> Result<(), Blind> {
        self.get(entry.process)?.variables.entry(variable).or_insert(entry.at);
        Ok(())
    }

    /// Whether what a process finds in a variable at some point is something that they had written themselves.
    pub fn had_set(&self, number: u32, variable: &str, since: u32) -> bool {
        let process = self.all.get(&number);
        process.and_then(|it| it.variables.get(variable)).is_some_and(|at| *at < since)
    }

    fn get(&mut self, number: u32) -> Result<&mut Process, Blind> {
        self.all.get_mut(&number).ok_or_else(|| Blind::unseen(DAMAGED))
    }

    /// Whether they had to do with a process that was there before them.
    pub fn reach_others(&self) -> bool {
        !self.reached.is_subset(&self.pids)
    }

    /// Why we do not know what some of them did, now that all of them should be over, except perhaps for one. Those that
    /// nobody can see have said nothing, of course.
    pub fn silences(&self, but: Option<u32>) -> impl Iterator<Item = Blind> {
        self.all.iter().filter(move |(number, _)| Some(**number) != but).filter_map(|(number, process)| {
            let has = |what| process.detail & what != 0;
            Some(Blind::unseen(match process.arrived {
                Some((pid, identity)) => goes_on(pid, identity).then(|| "leaves something running".into())?,
                None if *number == FIRST => "does not let anybody look into it".into(),
                None if has(detail::COPY) => "makes a copy of itself that never said that it was there".into(),
                None if has(detail::UNSEEN) => return None,
                None => format!("runs {}, which never said that it was there", process.program.display()),
            }))
        })
    }
}

/// Whether a process is still there. One that has just been killed gets a moment to leave.
fn goes_on(pid: i32, identity: u64) -> bool {
    const A_MOMENT: Duration = Duration::from_millis(2);
    const MOMENTS: usize = 50;
    (0..MOMENTS).all(|_| {
        let is_there = is_running(pid, identity);
        if is_there {
            thread::sleep(A_MOMENT);
        }
        is_there
    })
}
