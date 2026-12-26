//! Where a run builds: our copies of the workload, and what has been learnt about them.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use chispa_process::files::if_there;
use serde_json::{Map, Value};

use super::kept::Kept;
use super::{Halt, Request, Round, World, workload};
use crate::clients::{self, Due, Turn};
use crate::correct::{Judge, State};
use crate::daemon::Daemon;
use crate::edits::{self, Change};
use crate::environment::{self, UNREADABLE};
use crate::machine::{self, Conditions, Vitals};
use crate::measure::{self, Cost, measure};
use crate::memory::Memory;
use crate::results::{Ended, Sample, SetupUsed, Writer};
use crate::scenario::{Edit, Mode, Scenario, Setup};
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
    /// What the baseline answered the first time to each client of each step of a life.
    baseline: Mutex<BTreeMap<(usize, usize), Cost>>,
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
            baseline: Mutex::default(),
            made: 0,
            workshop,
        };
        site.changes = if scenario.mode == Mode::Life { site.read_a_life()? } else { site.read_each_change()? };
        for setup in 0..scenario.setups.len() {
            fs::create_dir_all(site.store(Some(setup))).map_err(|error| error.to_string())?;
        }
        Ok(site)
    }

    /// Reads the edits as they are, each on top of the commit.
    fn read_each_change(&mut self) -> Result<Vec<Change>, String> {
        let reading = self.new_place(None)?;
        let read = |edit: &Edit| Change::read(&edit.patch, edit.vary.as_deref(), &reading.at.source);
        let changes = self.request.scenario.edits.iter().map(read).collect::<Result<_, _>>()?;
        clear(&reading.at)?;
        Ok(changes)
    }

    /// Reads the edits of a life, each on top of those that its worktree will have by then.
    fn read_a_life(&mut self) -> Result<Vec<Change>, String> {
        let scenario = self.request.scenario;
        let (mut places, mut changes) = (BTreeMap::new(), BTreeMap::new());
        for (worktree, name) in scenario.steps.iter().flat_map(|step| step.worktrees.iter().zip(&step.edits)) {
            let place = match places.entry(worktree) {
                Entry::Occupied(place) => place.into_mut(),
                Entry::Vacant(place) => place.insert(self.new_place(None)?),
            };
            let edit = scenario.edits.iter().find(|it| it.name == *name).ok_or("an edit that nobody knows")?;
            let change = Change::read(&edit.patch, None, &place.at.source)?;
            change.leave(&place.at.source)?;
            changes.insert(name, change);
        }
        places.values().try_for_each(|place| clear(&place.at))?;
        // Every edit happens in some step.
        Ok(scenario.edits.iter().filter_map(|edit| changes.remove(&edit.name)).collect())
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
                build: setup.build.clone(),
                confirm: setup.confirm.clone(),
                env: setup.env.clone(),
                rustc: unless_unreadable(ask(&["rustc", "-vV"])),
                cargo: unless_unreadable(ask(&["cargo", "-V"])),
                oldest_macos: unless_unreadable(oldest.and_then(|it| Some(it.split_once('=')?.1.to_owned()))),
            }
        };
        let used = self.request.scenario.setups.iter().map(used).collect();
        clear(&reading.at)?;
        Ok(used)
    }

    pub(super) fn environment(
        &self,
        busy: Option<f64>,
        vitals: &Vitals,
        conditions: &Conditions,
    ) -> Map<String, Value> {
        let mut fields = environment::read(busy, vitals, conditions, self.workshop.root(), &machine::ask);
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
        let round = Round { disk_before: self.disk_used(), ..*round };
        let measured = self.measure(&round, turns, &mut places, results);
        self.leave(setup, places)?;
        measured
    }

    /// Takes a setup through every step of a life, from an empty store and no worktree.
    pub(super) fn life(&mut self, round: &Round, results: &mut Writer) -> Result<(), Halt> {
        let setup = round.case.setup;
        let mut places = BTreeMap::new();
        let round = Round { disk_before: self.disk_used(), ..*round };
        let lived = self.steps(&round, &mut places, results);
        if matches!(lived, Err(Halt::Wrong(_))) {
            self.workshop.keep().map_err(|error| error.to_string())?;
            return lived;
        }
        let left = self.leave(setup, places.into_values().collect());
        lived.and(left)?;
        Ok(self.empty_store(setup)?)
    }

    fn steps(
        &mut self,
        round: &Round,
        places: &mut BTreeMap<&'a str, Place>,
        results: &mut Writer,
    ) -> Result<(), Halt> {
        let scenario = self.request.scenario;
        let mut kept = Kept::next_to(self.request.results);
        for (number, step) in scenario.steps.iter().enumerate() {
            self.go_on()?;
            let mut here = Vec::new();
            for name in &step.worktrees {
                let old = places.remove(name.as_str());
                here.push(old.map_or_else(|| self.new_place(Some(round.case.setup)), Ok)?);
            }
            let edit = |client: usize| {
                let name = step.edits.get(client)?;
                scenario.edits.iter().position(|it| it.name == *name)
            };
            let turn = |client| Turn { due: Due::After(Duration::ZERO), edit: edit(client), number: 0 };
            let turns: Vec<_> = (0..here.len()).map(|client| vec![turn(client)]).collect();
            let measured = self.measure(&Round { step: Some(number), ..*round }, &turns, &mut here, results);
            self.keep(&mut kept, round, number, &here);
            for (name, place) in step.worktrees.iter().zip(here) {
                // What it changed stays, and from now on it is part of the source.
                places.insert(name, Place { state: None, ..place });
            }
            measured?;
        }
        Ok(())
    }

    /// Copies what a setup wrote down about a step. Nothing is measured any more, and if it cannot be copied, the
    /// figures are as good as before.
    fn keep(&self, kept: &mut Kept, round: &Round, step: usize, here: &[Place]) {
        let setup = self.setup(round.case.setup);
        let name = format!("{:02}-{}-{:02}", round.block.number, setup.name, step + 1);
        for file in here.first().into_iter().flat_map(|place| setup.keep.iter().map(move |it| place.at.fill(it))) {
            if let Err(error) = kept.keep(&name, Path::new(&file)) {
                (self.world.say)(&format!("warning: nobody will know what {file} said about {name}: {error}"));
            }
        }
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
            machine_time: Meter::new(sys::machine_cpu().unwrap_or_default()),
            own_time: Meter::new(sys::own_cpu()),
            building: AtomicUsize::new(turns.len()),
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
            let (mut written, mut wrong) = (Ok(()), Ok(()));
            for sample in samples {
                if written.is_ok() {
                    written = results.append(&sample).map_err(|error| {
                        // Nobody goes on building what cannot be written down.
                        self.world.stop.store(true, Ordering::Relaxed);
                        Halt::Broken(format!("a sample cannot be written: {error}. Those before it are safe"))
                    });
                    (self.world.say)(&self.describe(&sample));
                }
                if round.step.is_some() && sample.correct == Some(false) {
                    let place = self.workshop.root().display();
                    let why = format!("{} is wrong. Everything is in {place}, as it was left", sample.setup);
                    wrong = Err(Halt::Wrong(why));
                }
            }
            let lived = lives.into_iter().map(|life| life.join().unwrap_or(Err(Halt::Broken("a client died".into()))));
            // If one breaks it stops the others, and the reason is what broke.
            let halts: Vec<Halt> = [written, wrong].into_iter().chain(lived).filter_map(Result::err).collect();
            let worst = halts.iter().position(|halt| !matches!(halt, Halt::Stopped)).unwrap_or(0);
            halts.into_iter().nth(worst).map_or(Ok(()), Err)
        })
    }

    fn describe(&self, sample: &Sample) -> String {
        let blocks = self.request.scenario.warmup + self.request.scenario.blocks;
        let mut text = format!("block {} of {blocks}, {}", sample.block + 1, sample.setup);
        let clients = (sample.clients > 1).then(|| format!("{} clients", sample.clients));
        for part in [&sample.step, &sample.edit, &clients].into_iter().flatten() {
            text += &format!(", {part}");
        }
        text += &format!(": {:.3} s", sample.latency_s);
        if let Some(confirmed) = sample.confirmed_s {
            text += &format!(", {confirmed:.3} s with stock Rust");
        }
        match (sample.ended, sample.exit) {
            (Ended::Exited, Some(0)) => {}
            (Ended::Exited, exit) => text += &format!(", failed with {}", exit.unwrap_or_default()),
            (Ended::Killed, _) => text += ", was killed",
            (Ended::TimedOut, _) => text += ", took too long",
        }
        if sample.correct == Some(false) {
            text += ", WRONG: stock Rust says something else";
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
                clear(&place.at)?;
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
            // Its steps say what there is, so nobody asks this for a life.
            Mode::Cold | Mode::Life => {
                self.empty_store(setup)?;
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
        let old = places.len();
        while places.len() < clients {
            places.push(self.new_place(Some(setup))?);
        }
        let others = places.split_off(clients);
        for (number, place) in places.iter_mut().enumerate() {
            place.put(None, &self.changes)?;
            self.build(setup, &place.at)?;
            if number >= old {
                self.build_what_nobody_has(setup, number, place)?;
            }
        }
        self.places[setup] = others;
        Ok(places)
    }

    /// Builds an edit that is only for this, and goes back. Whoever answers with what others know may leave nothing
    /// built in a new worktree, and the first edit there would pay for all of it. Whether there is a target directory
    /// does not say it: `chispa test` leaves one with nothing in it.
    fn build_what_nobody_has(&self, setup: usize, number: usize, place: &mut Place) -> Result<(), Halt> {
        let varies = |edit: &Edit| edit.vary.as_deref().map(edits::variations);
        let edits = &self.request.scenario.edits;
        let Some((edit, variations)) = edits.iter().enumerate().find_map(|(at, it)| Some((at, varies(it)?))) else {
            return Ok(());
        };
        // The clients count from the other end.
        place.put(Some((edit, variations - 1 - number as u64)), &self.changes)?;
        self.run(setup, &place.at)?;
        place.put(None, &self.changes)?;
        self.build(setup, &place.at)
    }

    /// Has a setup build without measuring it, and waits until nothing goes on in the background.
    fn run(&self, setup: usize, at: &Workspace) -> Result<Cost, Halt> {
        let setup = self.setup(setup);
        let command = setup.build.as_ref().unwrap_or(&setup.command);
        let cost = measure(at.command(command, &setup.env), self.patience(), self.world.stop)?;
        if let Some(daemon) = &setup.daemon {
            Daemon::named(daemon).settle(self.patience(), self.world.stop);
        }
        self.go_on()?;
        Ok(cost)
    }

    /// The same, for what has to go well.
    fn build(&self, setup: usize, at: &Workspace) -> Result<(), Halt> {
        let cost = self.run(setup, at)?;
        let name = &self.setup(setup).name;
        let how = match cost.exit {
            Some(0) => return Ok(()),
            Some(code) => format!("its command ends with {code}"),
            None if cost.ended == Ended::TimedOut => format!("it takes more than {} s", self.patience().as_secs_f64()),
            None => "something kills it".to_owned(),
        };
        Err(Halt::Broken(format!("{name} has to build before anything is measured, and {how}\n{}", cost.said)))
    }

    fn leave(&mut self, setup: usize, places: Vec<Place>) -> Result<(), Halt> {
        if let (Some(stop), Some(place)) = (&self.setup(setup).stop, places.first()) {
            measure(place.at.command(stop, &self.setup(setup).env), self.patience(), self.world.stop)?;
        }
        match self.request.scenario.mode {
            Mode::Cold | Mode::Fresh | Mode::Life => places.iter().try_for_each(|place| clear(&place.at))?,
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
        fs::create_dir_all(at.temporary()).map_err(|error| error.to_string())?;
        Ok(Place { at, state: None })
    }

    /// What outlives the worktrees of a setup. Clean builds have none.
    fn store(&self, setup: Option<usize>) -> PathBuf {
        let name = setup.map_or("none", |setup| &self.setup(setup).name);
        self.workshop.root().join(format!("store-{name}"))
    }

    fn empty_store(&self, setup: usize) -> Result<(), String> {
        let store = self.store(Some(setup));
        remove(&store)?;
        fs::create_dir_all(&store).map_err(|error| error.to_string())
    }

    fn setup(&self, setup: usize) -> &'a Setup {
        &self.request.scenario.setups[setup]
    }

    fn patience(&self) -> Duration {
        Duration::from_secs_f64(self.request.scenario.timeout_seconds)
    }

    fn disk_used(&self) -> Option<u64> {
        self.world.machine.disk_used(self.workshop.root())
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
    machine_time: Meter,
    own_time: Meter,
    began: Duration,
    /// Clients that have something to build yet.
    building: AtomicUsize,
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
        let state = self.site.next_state(place.state, turn);

        self.site.go_on()?;
        let before = world.machine.vitals();
        if turn.edit.is_some() {
            place.put(state, changes)?;
        }
        let started = world.clock.now();
        let command = place.at.command(&setup.command, &setup.env);
        let (went, seen) = self.memory.seen_during(|| {
            let cost = measure(command, self.site.patience(), world.stop)?;
            let ended = world.clock.now();
            self.confirm(&cost, &place.at).map(|stock| (cost, ended, stock))
        });
        let (cost, ended, stock) = went?;
        self.site.go_on()?;

        // After its last build a client waits for the others, and for what goes on in the background, which was caused
        // by all of them. Looking at the disk would disturb whoever is still building.
        if last {
            self.wait_for_the_others();
        }
        let settled =
            self.daemon.as_ref().filter(|_| last).map(|daemon| daemon.settle(self.site.patience(), world.stop));
        let daemon_s = self.daemon.as_ref().map(|daemon| self.daemon_time.since_last(daemon.cpu()).as_secs_f64());
        let machine_s = sys::machine_cpu().map(|now| self.machine_time.since_last(now).as_secs_f64());
        let after = world.machine.vitals();
        let harness_cpu_s = self.own_time.since_last(sys::own_cpu()).as_secs_f64();
        let disk_delta_bytes = if last { growth(self.round.disk_before, self.site.disk_used()) } else { None };
        let [first_launch_s, second_launch_s] = self.launch_twice(&cost, &place.at)?;
        let linker = self.linker(&cost, &place.at);
        let judged = match &self.site.judge {
            Some(judge) if cost.ended == Ended::Exited => {
                Some(judge.is_right(state, cost.succeeded(), &place.at, world.stop)?)
            }
            _ => None,
        };
        let baseline = self.round.step.map(|step| self.what_the_baseline_said(step, client, &cost));
        let others = [stock.as_ref(), baseline.as_ref()].into_iter().flatten();
        let agree = others.clone().map(|other| other.agrees_with(&cost));
        // Whoever says that it is wrong is enough.
        let correct = judged.into_iter().chain(agree).reduce(|one, other| one && other);
        if correct == Some(false) {
            let said =
                |it: &Cost| format!("--- it ended with {:?}, and of the tests {:?}\n{}", it.exit, it.tests, it.said);
            let others: String = others.map(said).collect();
            (world.say)(&format!("{} said:\n{}and stock Rust:\n{others}", setup.name, said(&cost)));
        }
        self.site.go_on()?;

        let latency = due.map_or(cost.wall, |due| ended.saturating_sub(due));
        let sample = Sample {
            run: request.name.to_owned(),
            block: self.round.block.number,
            setup: setup.name.clone(),
            workload: workload(scenario),
            edit: turn.edit.map(|edit| scenario.edits[edit].name.clone()),
            mode: scenario.mode,
            step: self.round.step.map(|step| scenario.steps[step].name.clone()),
            clients: self.clients,
            client,
            arrival: scenario.clients.as_ref().map(|clients| clients.arrival),
            started_s: started.saturating_sub(self.began).as_secs_f64(),
            wall_s: cost.wall.as_secs_f64(),
            latency_s: latency.as_secs_f64(),
            user_s: cost.user.as_secs_f64(),
            system_s: cost.system.as_secs_f64(),
            daemon_s,
            settled_after_s: settled.filter(|_| self.clients == 1).map(|settled| settled.as_secs_f64()),
            confirmed_s: stock.as_ref().map(|stock| (latency + stock.wall).as_secs_f64()),
            confirmed_exit: stock.as_ref().and_then(|stock| stock.exit),
            machine_s,
            disk_delta_bytes,
            tests: cost.tests,
            peak_footprint_bytes: seen.map(|it| it.peak_bytes),
            threads: seen.map(|it| it.threads()),
            most_threads: seen.map(|it| it.most_threads),
            ended: cost.ended,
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

    /// Waits until stock Rust has the last word about an answer, if the setup gives it before that.
    fn confirm(&self, answer: &Cost, at: &Workspace) -> Result<Option<Cost>, String> {
        let setup = self.site.setup(self.round.case.setup);
        let Some(confirm) = setup.confirm.as_ref().filter(|_| answer.ended == Ended::Exited) else { return Ok(None) };
        measure(at.command(confirm, &setup.env), self.site.patience(), self.site.world.stop).map(Some)
    }

    /// Whoever comes first says it, and that is the baseline in the first block.
    fn what_the_baseline_said(&self, step: usize, client: usize, answer: &Cost) -> Cost {
        let mut said = self.site.baseline.lock().unwrap_or_else(PoisonError::into_inner);
        said.entry((step, client)).or_insert_with(|| answer.clone()).clone()
    }

    fn wait_for_the_others(&self) {
        self.building.fetch_sub(1, Ordering::AcqRel);
        while self.building.load(Ordering::Acquire) > 0 && self.site.go_on().is_ok() {
            thread::sleep(Duration::from_millis(5));
        }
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

/// Deletes what only one client has.
fn clear(at: &Workspace) -> Result<(), String> {
    remove(&at.source)?;
    remove(&at.temporary())
}

fn remove(directory: &Path) -> Result<(), String> {
    let removed = if_there(fs::remove_dir_all(directory)).map(drop);
    removed.map_err(|error| format!("{} cannot be deleted: {error}", directory.display()))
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
