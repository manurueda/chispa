//! Where a run builds: our copies of the workload, and what has been learnt about them.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::{Map, Value};

use super::{Halt, Request, Round, World, workload};
use crate::clients::{self, Turn};
use crate::correct::{Judge, State};
use crate::daemon::Daemon;
use crate::edits::Change;
use crate::environment::{self, UNREADABLE};
use crate::machine::{self, Conditions, Vitals};
use crate::measure::{self, Cost, measure};
use crate::memory::Memory;
use crate::results::{Ended, Sample, SetupUsed, Writer};
use crate::scenario::{Mode, Scenario, Setup};
use crate::source::Repository;
use crate::workshop::Workshop;
use crate::workspace::Workspace;
use crate::{launch, sys};

/// Our copies of the workload.
pub(super) struct Site<'a> {
    request: &'a Request<'a>,
    world: &'a World<'a>,
    repository: Repository,
    changes: Vec<Change>,
    judge: Option<Judge<'a>>,
    /// The worktrees of each setup that stay from one block to the next, one for each client.
    places: Vec<Vec<Place>>,
    linkers: Vec<OnceLock<Option<String>>>,
    made: usize,
    // The last one, because everything else is inside.
    workshop: Workshop,
}

/// A worktree and the change that it has now.
struct Place {
    at: Workspace,
    state: State,
}

impl Place {
    /// Saves the files that take it to another state.
    fn put(&mut self, state: State, changes: &[Change]) -> Result<(), String> {
        let saved = |error: std::io::Error| format!("the source cannot be changed: {error}");
        if let Some((last, _)) = self.state.take() {
            changes[last].undo(&self.at.source).map_err(saved)?;
        }
        if let Some((edit, number)) = state {
            changes[edit].make(&self.at.source, number).map_err(saved)?;
        }
        self.state = state;
        Ok(())
    }
}

impl<'a> Site<'a> {
    pub(super) fn open(request: &'a Request<'a>, world: &'a World<'a>) -> Result<Self, String> {
        let scenario = request.scenario;
        // Not the name of the run: two of them can have the same one, in different directories.
        let workshop = Workshop::open(request.work, &std::process::id().to_string())?;
        let Scenario { workload, .. } = scenario;
        let repository =
            Repository::clone_from(&workload.directory, &workload.commit, workshop.root().join("repository"))?;
        let patience = Duration::from_secs_f64(scenario.timeout_seconds);
        let mut site = Self {
            request,
            world,
            repository,
            changes: Vec::new(),
            judge: scenario.correct.as_ref().map(|correct| Judge::new(correct, patience)),
            places: scenario.setups.iter().map(|_| Vec::new()).collect(),
            linkers: scenario.setups.iter().map(|_| OnceLock::new()).collect(),
            made: 0,
            workshop,
        };
        let reading = site.new_place(None)?;
        let read = |edit: &crate::scenario::Edit| Change::read(&edit.patch, edit.vary.as_deref(), &reading.at.source);
        site.changes = scenario.edits.iter().map(read).collect::<Result<_, _>>()?;
        for setup in 0..scenario.setups.len() {
            fs::create_dir_all(site.store(Some(setup))).map_err(|error| error.to_string())?;
        }
        remove(&reading.at.source)?;
        Ok(site)
    }

    /// Which compiler each setup really gets.
    pub(super) fn setups_used(&mut self) -> Result<Vec<SetupUsed>, String> {
        let reading = self.new_place(None)?;
        let used = |setup: &Setup| {
            let ask = |words: &[&str]| {
                let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
                let cost = measure::ask(reading.at.command(&words, &setup.env), self.patience(), self.world.stop);
                cost.ok().filter(Cost::succeeded).map(|cost| cost.said.trim().to_owned())
            };
            let unless_unreadable = |said: Option<String>| said.unwrap_or_else(|| UNREADABLE.to_owned());
            // It answers `MACOSX_DEPLOYMENT_TARGET=11.0`.
            let oldest = ask(&["rustc", "--print", "deployment-target"]);
            SetupUsed {
                name: setup.name.clone(),
                command: setup.command.clone(),
                env: setup.env.clone(),
                rustc: unless_unreadable(ask(&["rustc", "-vV"])),
                cargo: unless_unreadable(ask(&["cargo", "-V"])),
                oldest_macos: unless_unreadable(oldest.and_then(|it| Some(it.split_once('=')?.1.to_owned()))),
            }
        };
        let used = self.request.scenario.setups.iter().map(used).collect();
        remove(&reading.at.source)?;
        Ok(used)
    }

    pub(super) fn environment(&self, vitals: &Vitals, conditions: &Conditions) -> Map<String, Value> {
        let mut fields = environment::read(vitals, conditions, self.workshop.root(), &machine::ask);
        let files = cargo_files(self.workshop.root());
        fields.insert(
            "cargo_settings_outside".into(),
            environment::cargo_settings(files.iter().map(String::as_str)).into(),
        );
        fields.insert("file_cache".into(), "as the system had it: nobody empties it".into());
        fields.insert("spotlight".into(), "it skips the directory where everything is built".into());
        fields
    }

    /// Measures one case of a block and writes each sample as soon as it has it.
    pub(super) fn round(&mut self, round: &Round, turns: &[Vec<Turn>], results: &mut Writer) -> Result<(), Halt> {
        self.learn(turns)?;
        let setup = round.case.setup;
        let mut places = self.ready(setup, turns.len(), round.case.edit)?;
        let measured = self.measure(round, turns, &mut places, results);
        self.leave(setup, places)?;
        measured
    }

    fn measure(
        &self,
        round: &Round,
        turns: &[Vec<Turn>],
        places: &mut [Place],
        results: &mut Writer,
    ) -> Result<(), Halt> {
        let daemon = self.setup(round.case.setup).daemon.as_deref().map(Daemon::named);
        let table = Table {
            site: self,
            round,
            clients: turns.len(),
            memory: Memory::watch(daemon.clone()),
            daemon_time: Meter::new(daemon.as_ref().map_or(Duration::ZERO, Daemon::cpu)),
            daemon,
            own_time: Meter::new(sys::own_cpu()),
            began: self.world.clock.now(),
        };
        let (send, samples) = mpsc::channel();
        thread::scope(|scope| {
            let table = &table;
            let lives: Vec<_> = (places.iter_mut().zip(turns).enumerate())
                .map(|(client, (place, turns))| {
                    let send = send.clone();
                    scope.spawn(move || table.live(client, place, turns, &send))
                })
                .collect();
            drop(send);
            let mut written = Ok(());
            for sample in samples {
                if written.is_ok() {
                    written = results.append(&sample).map_err(|error| {
                        // Nobody goes on building what cannot be written down.
                        self.world.stop.store(true, Ordering::Relaxed);
                        Halt::Broken(format!("a sample cannot be written: {error}. Those before it are safe"))
                    });
                    (self.world.say)(&self.describe(&sample));
                }
            }
            let lived = lives.into_iter().map(|life| life.join().unwrap_or(Err(Halt::Broken("a client died".into()))));
            // If one breaks it stops the others, and the reason is what broke.
            let halts: Vec<Halt> = [written].into_iter().chain(lived).filter_map(Result::err).collect();
            let broken = halts.iter().position(|halt| matches!(halt, Halt::Broken(_))).unwrap_or(0);
            halts.into_iter().nth(broken).map_or(Ok(()), Err)
        })
    }

    fn describe(&self, sample: &Sample) -> String {
        let blocks = self.request.scenario.warmup + self.request.scenario.blocks;
        let mut text = format!("block {} of {blocks}, {}", sample.block + 1, sample.setup);
        for part in
            [&sample.edit, &(sample.clients > 1).then(|| format!("{} clients", sample.clients))].into_iter().flatten()
        {
            text += &format!(", {part}");
        }
        text += &format!(": {:.3} s", sample.latency_s);
        match (sample.ended, sample.exit) {
            (Ended::Exited, Some(0)) => {}
            (Ended::Exited, exit) => text += &format!(", failed with {}", exit.unwrap_or_default()),
            (Ended::Killed, _) => text += ", was killed",
            (Ended::TimedOut, _) => text += ", took too long",
            (Ended::Superseded, _) => text += ", nobody waited for it",
        }
        if sample.correct == Some(false) {
            text += ", WRONG: a clean build does something else";
        }
        text
    }

    /// Builds cleanly every state that these turns go through, unless it was done before.
    fn learn(&mut self, turns: &[Vec<Turn>]) -> Result<(), Halt> {
        if self.judge.is_none() {
            return Ok(());
        }
        for turns in turns {
            let mut state = None;
            for turn in turns {
                state = self.next_state(state, turn);
                if self.judge.as_ref().is_some_and(|judge| judge.knows(state)) {
                    continue;
                }
                let mut place = self.new_place(None)?;
                place.put(state, &self.changes)?;
                if let Some(judge) = &mut self.judge {
                    judge.learn(state, &place.at, self.world.stop)?;
                }
                remove(&place.at.source)?;
                self.go_on()?;
            }
        }
        Ok(())
    }

    /// The source that a turn builds, when it finds another.
    fn next_state(&self, state: State, turn: &Turn) -> State {
        let Some(edit) = turn.edit else { return state };
        let about = &self.request.scenario.edits[edit];
        let number = if about.vary.is_some() { turn.number } else { 0 };
        (!about.back).then_some((edit, number))
    }

    /// Gives each client a worktree in the state from which the mode starts.
    fn ready(&mut self, setup: usize, clients: usize, edit: Option<usize>) -> Result<Vec<Place>, Halt> {
        self.go_on()?;
        match self.request.scenario.mode {
            Mode::Cold => {
                let store = self.store(Some(setup));
                remove(&store)?;
                fs::create_dir_all(&store).map_err(|error| error.to_string())?;
                (0..clients).map(|_| Ok(self.new_place(Some(setup))?)).collect()
            }
            Mode::Fresh => {
                let built = self.built(setup, 1)?;
                self.places[setup] = built;
                (0..clients).map(|_| Ok(self.new_place(Some(setup))?)).collect()
            }
            Mode::Noop | Mode::Incremental => {
                let mut places = self.built(setup, clients)?;
                let back = edit.filter(|edit| self.request.scenario.edits[*edit].back);
                if let Some(edit) = back {
                    // It will be undone, so it has to be built first.
                    for place in &mut places {
                        place.put(Some((edit, 0)), &self.changes)?;
                        self.build(setup, &place.at)?;
                    }
                }
                Ok(places)
            }
        }
    }

    /// The worktrees that stay, with the commit as it is and everything built.
    fn built(&mut self, setup: usize, clients: usize) -> Result<Vec<Place>, Halt> {
        let mut places = std::mem::take(&mut self.places[setup]);
        while places.len() < clients {
            places.push(self.new_place(Some(setup))?);
        }
        let others = places.split_off(clients);
        for place in &mut places {
            place.put(None, &self.changes)?;
            self.build(setup, &place.at)?;
        }
        self.places[setup] = others;
        Ok(places)
    }

    /// Runs the command of a setup without measuring it, and waits until nothing goes on in the background.
    fn build(&self, setup: usize, at: &Workspace) -> Result<(), Halt> {
        let setup = self.setup(setup);
        let cost = measure(at.command(&setup.command, &setup.env), self.patience(), self.world.stop)?;
        if let Some(daemon) = &setup.daemon {
            Daemon::named(daemon).settle(self.patience(), self.world.stop);
        }
        self.go_on()?;
        let how = match cost.exit {
            Some(0) => return Ok(()),
            Some(code) => format!("its command ends with {code}"),
            None if cost.ended == Ended::TimedOut => format!("it takes more than {} s", self.patience().as_secs_f64()),
            None => "something kills it".to_owned(),
        };
        Err(Halt::Broken(format!("{} has to build before anything is measured, and {how}\n{}", setup.name, cost.said)))
    }

    fn leave(&mut self, setup: usize, places: Vec<Place>) -> Result<(), Halt> {
        if let (Some(stop), Some(place)) = (&self.setup(setup).stop, places.first()) {
            measure(place.at.command(stop, &self.setup(setup).env), self.patience(), self.world.stop)?;
        }
        match self.request.scenario.mode {
            Mode::Cold | Mode::Fresh => places.iter().try_for_each(|place| remove(&place.at.source))?,
            Mode::Noop | Mode::Incremental => {
                let others = std::mem::replace(&mut self.places[setup], places);
                self.places[setup].extend(others);
            }
        }
        Ok(())
    }

    fn new_place(&mut self, setup: Option<usize>) -> Result<Place, String> {
        self.made += 1;
        let source = self.workshop.root().join(format!("tree-{:04}", self.made));
        self.repository.check_out(&source)?;
        let at = Workspace { source, store: self.store(setup), here: self.request.scenario.here.clone() };
        Ok(Place { at, state: None })
    }

    /// What outlives the worktrees of a setup. Clean builds have none.
    fn store(&self, setup: Option<usize>) -> PathBuf {
        let name = setup.map_or("none", |setup| &self.setup(setup).name);
        self.workshop.root().join(format!("store-{name}"))
    }

    fn setup(&self, setup: usize) -> &'a Setup {
        &self.request.scenario.setups[setup]
    }

    fn patience(&self) -> Duration {
        Duration::from_secs_f64(self.request.scenario.timeout_seconds)
    }

    fn go_on(&self) -> Result<(), Halt> {
        if self.world.stop.load(Ordering::Relaxed) { Err(Halt::Stopped) } else { Ok(()) }
    }
}

/// What the clients of one round share.
struct Table<'a> {
    site: &'a Site<'a>,
    round: &'a Round<'a>,
    clients: usize,
    memory: Memory,
    daemon: Option<Daemon>,
    daemon_time: Meter,
    own_time: Meter,
    began: Duration,
}

impl Table<'_> {
    fn live(&self, client: usize, place: &mut Place, turns: &[Turn], samples: &Sender<Sample>) -> Result<(), Halt> {
        let mut left = turns.len();
        let lived = clients::live(turns, self.site.world.clock, |turn, due| {
            left -= 1;
            let (sample, ended) = self.build(client, place, turn, due, left == 0)?;
            samples.send(sample).map_err(|_| Halt::Stopped)?;
            Ok(ended)
        });
        if lived.is_err() {
            // The others have nothing to go on for.
            self.site.world.stop.store(true, Ordering::Relaxed);
        }
        lived
    }

    /// Builds, checks the result, and says also when the build ended.
    fn build(
        &self,
        client: usize,
        place: &mut Place,
        turn: &Turn,
        due: Option<Duration>,
        last: bool,
    ) -> Result<(Sample, Duration), Halt> {
        let Site { world, request, changes, .. } = self.site;
        let scenario = request.scenario;
        let setup = self.site.setup(self.round.case.setup);
        let patience = turn.gives_up.map_or(self.site.patience(), |gives_up| gives_up.min(self.site.patience()));
        let state = self.site.next_state(place.state, turn);

        self.site.go_on()?;
        let before = world.machine.vitals();
        if turn.edit.is_some() {
            place.put(state, changes)?;
        }
        let started = world.clock.now();
        let command = place.at.command(&setup.command, &setup.env);
        let (cost, peak) = self.memory.peak_during(|| measure(command, patience, world.stop));
        let cost = cost?;
        let ended = world.clock.now();
        self.site.go_on()?;

        // After its last build a client waits for what goes on in the background, which was caused by all of them.
        let settled =
            self.daemon.as_ref().filter(|_| last).map(|daemon| daemon.settle(self.site.patience(), world.stop));
        let daemon_s = self.daemon.as_ref().map(|daemon| self.daemon_time.since_last(daemon.cpu()).as_secs_f64());
        let after = world.machine.vitals();
        let harness_cpu_s = self.own_time.since_last(sys::own_cpu()).as_secs_f64();
        let [first_launch_s, second_launch_s] = self.launch_twice(&cost, &place.at)?;
        let linker = self.linker(&cost, &place.at);
        let correct = match &self.site.judge {
            Some(judge) if cost.ended == Ended::Exited => {
                Some(judge.is_right(state, cost.succeeded(), &place.at, world.stop)?)
            }
            _ => None,
        };
        self.site.go_on()?;

        let gave_up = cost.ended == Ended::TimedOut && patience < self.site.patience();
        let sample = Sample {
            run: request.name.to_owned(),
            block: self.round.block.number,
            setup: setup.name.clone(),
            workload: workload(scenario),
            edit: turn.edit.map(|edit| scenario.edits[edit].name.clone()),
            mode: scenario.mode,
            clients: self.clients,
            client,
            arrival: scenario.clients.as_ref().map(|clients| clients.arrival),
            started_s: started.saturating_sub(self.began).as_secs_f64(),
            wall_s: cost.wall.as_secs_f64(),
            latency_s: due.map_or(cost.wall, |due| ended.saturating_sub(due)).as_secs_f64(),
            user_s: cost.user.as_secs_f64(),
            system_s: cost.system.as_secs_f64(),
            daemon_s,
            settled_after_s: settled.filter(|_| self.clients == 1).map(|settled| settled.as_secs_f64()),
            peak_footprint_bytes: peak,
            ended: if gave_up { Ended::Superseded } else { cost.ended },
            exit: cost.exit,
            correct,
            warmup: self.round.block.warmup,
            noisy: self.round.noisy,
            first_launch_s,
            second_launch_s,
            linker,
            load_before: before.load,
            swap_before_bytes: before.swap_bytes,
            swap_delta_bytes: growth(before.swap_bytes, after.swap_bytes),
            compressor_before_bytes: before.compressor_bytes,
            compressor_delta_bytes: growth(before.compressor_bytes, after.compressor_bytes),
            thermal_before: before.thermal,
            thermal_state: after.thermal,
            harness_cpu_s,
        };
        Ok((sample, ended))
    }

    fn launch_twice(&self, cost: &Cost, at: &Workspace) -> Result<[Option<f64>; 2], Halt> {
        let Some(words) = self.site.request.scenario.launch.as_ref().filter(|_| cost.succeeded()) else {
            return Ok([None; 2]);
        };
        let Some(program) = launch::find(Path::new(&at.fill(&words[0]))) else { return Ok([None; 2]) };
        let words = [&[program.to_string_lossy().into_owned()], &words[1..]].concat();
        let time = || {
            let cost = measure(at.command(&words, &BTreeMap::new()), self.site.patience(), self.site.world.stop)?;
            Ok(cost.succeeded().then_some(cost.wall.as_secs_f64()))
        };
        time().and_then(|first| Ok([first, time()?])).map_err(Halt::Broken)
    }

    /// Asks the program that was built. All the builds of a setup use the same linker, so once is enough.
    fn linker(&self, cost: &Cost, at: &Workspace) -> Option<String> {
        let known = &self.site.linkers[self.round.case.setup];
        if !cost.succeeded() {
            return known.get().cloned().flatten();
        }
        let look = || {
            let launched = self.site.request.scenario.launch.as_ref().map(|words| PathBuf::from(at.fill(&words[0])));
            // Where Cargo leaves programs, before and since it gives each one its own directory.
            let built = ["debug/deps/*", "debug/build/*/*/out/*", "release/deps/*", "release/build/*/*/out/*"];
            let built = built.map(|pattern| at.target().join(pattern));
            let program = launched.into_iter().chain(built).find_map(|pattern| launch::find(&pattern))?;
            launch::linker_of(&program, &machine::ask)
        };
        known.get_or_init(look).clone()
    }
}

/// Says how much something has grown since the last time, so that nothing is counted twice.
struct Meter(Mutex<Duration>);

impl Meter {
    fn new(now: Duration) -> Self {
        Self(Mutex::new(now))
    }

    fn since_last(&self, now: Duration) -> Duration {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        now.saturating_sub(std::mem::replace(&mut last, now))
    }
}

fn growth(before: Option<u64>, after: Option<u64>) -> Option<i64> {
    Some(after?.cast_signed() - before?.cast_signed())
}

fn remove(directory: &Path) -> Result<(), String> {
    match fs::remove_dir_all(directory) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{} cannot be deleted: {error}", directory.display()))
        }
        _ => Ok(()),
    }
}

/// The configuration that Cargo reads besides that of the workload: of the directories above, and of the user.
fn cargo_files(work: &Path) -> Vec<String> {
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
    let home = home.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cargo")));
    let mut directories: Vec<PathBuf> = work.ancestors().map(|above| above.join(".cargo")).chain(home).collect();
    directories.dedup();
    let files = directories.iter().flat_map(|directory| ["config.toml", "config"].map(|name| directory.join(name)));
    files.filter_map(|file| fs::read_to_string(file).ok()).collect()
}
