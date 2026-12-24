//! Makes sense of a log: who made what, and so what came from outside.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::{fs, mem};

use crate::addresses::Addresses;
use crate::line::{Event, detail};
use crate::log::{DAMAGED, Entry, FIRST, Log};
use crate::paths::{Change, How, Paths, is_harmless_device};
use crate::processes::{Gifts, Processes};
use crate::{Blind, Closed, Compiled, Known, Seen};

/// Says what the programs of a log looked at, or why nobody can know.
pub(crate) fn tell(log: &Log, own: &[PathBuf], knows: &dyn Fn(&Closed) -> Option<Known>) -> Result<Seen, Blind> {
    Story::of(log, own, knows).end(None)
}

/// The same for the macros of a compiler. Nothing if it never said that it was there.
pub(crate) fn tell_of_compiler(log: &Log, knows: &dyn Fn(&Closed) -> Option<Known>) -> Result<Option<Compiled>, Blind> {
    let mut story = Story::of(log, &[], knows);
    if !story.processes.has_arrived(FIRST) {
        return Ok(None);
    }
    let (opened, started) = (mem::take(&mut story.opened), mem::take(&mut story.started));
    Ok(Some(Compiled { macros: story.end(Some(FIRST))?, opened, started }))
}

struct Story<'a> {
    knows: &'a dyn Fn(&Closed) -> Option<Known>,
    /// The programs that in the end did not start.
    failed: HashSet<u32>,
    paths: Paths,
    processes: Processes,
    addresses: Addresses,
    /// Among what they have written, what was not there before, and what is not there now.
    new: HashSet<PathBuf>,
    gone: HashSet<PathBuf>,
    /// When somebody first found each thing, and when somebody first missed it, before it was theirs.
    found: HashMap<PathBuf, u32>,
    missed: HashMap<PathBuf, u32>,
    /// What the programs that nobody saw look at, but we do not know yet what it is.
    told: Vec<PathBuf>,
    /// What a compiler did itself, see `Compiled`.
    opened: BTreeSet<PathBuf>,
    started: BTreeSet<PathBuf>,
    seen: Seen,
    /// The first reason why nobody can know everything, but one about what changes by itself goes before the others.
    blind: Option<Blind>,
}

fn path_of(text: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(text))
}

fn text_of(text: &[u8]) -> Result<String, Blind> {
    String::from_utf8(text.into()).map_err(|_| Blind::unseen("uses names that are not text"))
}

/// The number at the start of a line, and what comes after.
fn number_of<'a>(entry: &Entry<'a>) -> Result<(u32, &'a [u8]), Blind> {
    let (number, rest) = entry.text.split_first_chunk().ok_or_else(|| Blind::unseen(DAMAGED))?;
    Ok((u32::from_ne_bytes(*number), rest))
}

fn who_did_not_start(entry: Result<Entry, Blind>) -> Option<u32> {
    let entry = entry.ok().filter(|it| it.event == Event::DoesNotStart)?;
    Some(number_of(&entry).ok()?.0)
}

/// Keeps the first time that something happened. We hear of everything in order.
fn remember(times: &mut HashMap<PathBuf, u32>, path: &Path, at: u32) {
    if !times.contains_key(path) {
        times.insert(path.into(), at);
    }
}

fn not_a_file(path: &Path) -> Blind {
    Blind::restless(format!("uses {}, which is not a file", path.display()))
}

/// Two texts with a zero in between.
fn both<'a>(entry: &Entry<'a>) -> Result<(&'a [u8], &'a [u8]), Blind> {
    let middle = entry.text.iter().position(|it| *it == 0).ok_or_else(|| Blind::unseen(DAMAGED))?;
    Ok((&entry.text[..middle], &entry.text[middle + 1..]))
}

impl<'a> Story<'a> {
    /// Hears all that there is in a log.
    fn of(log: &Log, own: &[PathBuf], knows: &'a dyn Fn(&Closed) -> Option<Known>) -> Self {
        let mut story = Self {
            knows,
            failed: log.entries().filter_map(who_did_not_start).collect(),
            paths: Paths::new(own),
            processes: Processes::default(),
            addresses: Addresses::default(),
            new: HashSet::new(),
            gone: HashSet::new(),
            found: HashMap::new(),
            missed: HashMap::new(),
            told: Vec::new(),
            opened: BTreeSet::new(),
            started: BTreeSet::new(),
            seen: Seen::default(),
            blind: None,
        };
        for entry in log.entries() {
            let heard = entry.and_then(|it| story.hear(&it));
            story.check(heard);
        }
        story
    }

    fn check(&mut self, result: Result<(), Blind>) {
        if let Err(blind) = result
            && self.blind.as_ref().is_none_or(|it| blind.is_restless && !it.is_restless)
        {
            self.blind = Some(blind);
        }
    }

    fn hear(&mut self, entry: &Entry) -> Result<(), Blind> {
        match entry.event {
            Event::Arrives => self.arrives(entry)?,
            Event::Starts => self.starts(entry)?,
            Event::Gives => {
                let (process, variable) = number_of(entry)?;
                self.processes.gifts(process).variables.push(text_of(variable)?);
            }
            Event::Passes => {
                let (process, word) = number_of(entry)?;
                self.processes.gifts(process).words.push(OsStr::from_bytes(word).into());
            }
            Event::StartsIn => {
                let (process, folder) = number_of(entry)?;
                let folder = self.paths.plain(path_of(folder), true).path;
                self.processes.gifts(process).folder = Some(folder);
            }
            Event::DoesNotStart => {}
            Event::Runs => self.processes.has_pid(number_of(entry)?.0 as i32),
            Event::Reaches => self.processes.reach(number_of(entry)?.0 as i32),
            Event::Reads | Event::Lists | Event::Measures | Event::Finds | Event::Follows => self.looks(entry)?,
            Event::Misses => self.misses(entry)?,
            Event::IsRefused => self.cannot_follow(entry, "is not allowed to look at")?,
            Event::ReadsMore => self.cannot_follow(entry, "looks at the attributes of")?,
            Event::ReadsAll => self.cannot_follow(entry, "looks at everything that is inside")?,
            Event::Talks => self.talks(entry)?,
            Event::Makes => self.makes(entry, entry.text)?,
            Event::Changes => self.changes(entry)?,
            Event::Removes => self.removes(entry, entry.text)?,
            Event::Moves => self.moves(entry)?,
            Event::Doubles => self.doubles(entry)?,
            Event::Links => {
                let (link, target) = both(entry)?;
                self.links(entry, link, path_of(target).into())?;
            }
            Event::Asks => self.asks(entry)?,
            Event::Sets => self.processes.set(entry, text_of(entry.text)?)?,
            Event::AsksForAll => _ = self.seen.all_variables.insert(self.processes.itself(entry.process)?),
            Event::AsksForTheDate => self.seen.clock = true,
            Event::AsksWhereItIs => self.seen.place = true,
            Event::AsksAboutTheMachine => _ = self.seen.machine.insert(text_of(entry.text)?),
            Event::Takes => self.addresses.take(entry.text)?,
            Event::Connects => self.addresses.connect(entry.text)?,
            Event::LooksUp => {
                return Err(Blind::restless(format!("looks for {} in the network", text_of(entry.text)?)));
            }
            Event::Calls => return Err(calls(&text_of(entry.text)?)),
            Event::Loses => return Err(Blind::unseen(text_of(entry.text)?)),
            Event::Depends => return Err(Blind::restless(text_of(entry.text)?)),
            Event::CompilerOpens => _ = self.opened.insert(path_of(entry.text).into()),
            Event::CompilerStarts => _ = self.started.insert(path_of(entry.text).into()),
        }
        Ok(())
    }

    fn starts(&mut self, entry: &Entry) -> Result<(), Blind> {
        let (number, name) = number_of(entry)?;
        let program = path_of(name);
        // If nobody knows where it is, it stays as somebody asked for it. A copy has no name.
        let program = if program.is_absolute() { self.paths.plain(program, true).path } else { program.into() };
        let is_theirs = self.paths.are_theirs(&program, entry.since);
        if self.failed.contains(&number) {
            return Ok(());
        }
        let gifts = self.processes.start(entry, number, program.clone(), is_theirs)?;
        if entry.detail & detail::UNSEEN == 0 || number == FIRST {
            return Ok(());
        }
        let blind = || Blind::unseen(format!("runs {}, which nobody can look into", program.display()));
        self.asks_who_knows(entry, number, &program, gifts).unwrap_or_else(|| Err(blind()))
    }

    /// Nobody can see a program, but whoever asks us may know what it looks at. Nothing if not.
    fn asks_who_knows(
        &mut self,
        entry: &Entry,
        number: u32,
        program: &Path,
        gifts: Gifts,
    ) -> Option<Result<(), Blind>> {
        let (folder, (name, args)) = (gifts.folder?, gifts.words.split_first()?);
        // Some programs do another thing if they have another name.
        (Path::new(name).file_name() == program.file_name()).then_some(())?;
        let known = (self.knows)(&Closed { program, args, folder: &folder })?;
        self.seen.known.insert(program.into());
        let from_outside = |it: &String| !self.processes.had_set(number, it, u32::MAX);
        self.seen.variables.extend(known.variables.into_iter().filter(from_outside));
        let start = Entry { event: Event::Reads, detail: 0, ..*entry };
        Some(known.files.iter().try_for_each(|file| {
            let path = self.outside(&start, folder.join(file).as_os_str().as_bytes())?;
            self.told.extend(path);
            Ok(())
        }))
    }

    fn arrives(&mut self, entry: &Entry) -> Result<(), Blind> {
        let (pid, rest) = number_of(entry)?;
        let (identity, name) = rest.split_first_chunk().ok_or_else(|| Blind::unseen(DAMAGED))?;
        let itself = (!name.is_empty()).then(|| self.paths.plain(path_of(name), true).path);
        let program = self.processes.arrive(entry.process, pid as i32, u64::from_ne_bytes(*identity), itself)?;
        // Whoever reads the log knows the first one already.
        if entry.process != FIRST {
            self.seen.programs.extend(program);
        }
        // If it is a script, who runs it is another program. If it was started through a link, this is where it leads.
        if !name.is_empty()
            && let Some(itself) = self.outside(entry, name)?
            && (entry.process != FIRST || self.processes.program(FIRST) != Some(&itself))
        {
            self.seen.programs.insert(itself);
        }
        Ok(())
    }

    /// What a path is, if it was not one of theirs when that line of the log happened. What it goes through counts too.
    fn outside(&mut self, entry: &Entry, path: &[u8]) -> Result<Option<PathBuf>, Blind> {
        let path = path_of(path);
        if !path.is_absolute() {
            return Err(Blind::unseen(DAMAGED));
        }
        let plain = self.paths.plain(path, entry.detail & detail::ITSELF == 0);
        let is_outside = |it: &PathBuf| !self.paths.are_theirs(it, entry.since) && !is_harmless_device(it);
        self.seen.present.extend(plain.folders.into_iter().filter(is_outside));
        self.seen.links.extend(plain.links.into_iter().filter(is_outside));
        Ok(Some(plain.path).filter(is_outside))
    }

    fn looks(&mut self, entry: &Entry) -> Result<(), Blind> {
        let Some(path) = self.outside(entry, entry.text)? else { return Ok(()) };
        remember(&mut self.found, &path, entry.at);
        let seen = &mut self.seen;
        let paths = match entry.event {
            Event::Reads => &mut seen.files,
            Event::Lists => &mut seen.folders,
            Event::Finds => &mut seen.present,
            Event::Follows => &mut seen.links,
            _ => {
                if entry.detail & detail::ITSELF != 0 {
                    seen.links.insert(path.clone());
                }
                &mut seen.dated
            }
        };
        paths.insert(path);
        Ok(())
    }

    fn misses(&mut self, entry: &Entry) -> Result<(), Blind> {
        if let Some(path) = self.outside(entry, entry.text)? {
            // If the folder had been there, it would not have failed like that.
            let folder = path.parent().filter(|_| entry.detail & detail::ITS_FOLDER != 0);
            let path = folder.unwrap_or(&path);
            remember(&mut self.missed, path, entry.at);
            self.seen.absent.insert(path.into());
        }
        Ok(())
    }

    fn cannot_follow(&mut self, entry: &Entry, what: &str) -> Result<(), Blind> {
        let path = self.outside(entry, entry.text)?;
        path.map_or(Ok(()), |it| Err(Blind::unseen(format!("{what} {}", it.display()))))
    }

    fn talks(&mut self, entry: &Entry) -> Result<(), Blind> {
        let path = self.outside(entry, entry.text)?;
        path.map_or(Ok(()), |it| Err(not_a_file(&it)))
    }

    /// From now on it is theirs, and it does not matter what was there.
    fn makes(&mut self, entry: &Entry, path: &[u8]) -> Result<(), Blind> {
        let plain = self.paths.plain(path_of(path), entry.detail & detail::ITSELF == 0).path;
        let is_new = entry.detail & (detail::NEW | detail::NEW_IN_SILENCE) != 0;
        if let Some(path) = self.outside(entry, path)? {
            if entry.detail & detail::NEW != 0 {
                remember(&mut self.missed, &path, entry.at);
                self.seen.absent.insert(path.clone());
            }
            if is_new {
                self.new.insert(path.clone());
            }
            if let Some(folder) = path.parent().filter(|it| !self.paths.are_theirs(it, entry.since)) {
                remember(&mut self.found, folder, entry.at);
                self.seen.present.insert(folder.into());
            }
            self.seen.written.insert(path);
        }
        self.gone.remove(&plain);
        let how = if is_new { How::Appears } else { How::Changes };
        self.paths.make(&plain, Change { how, since: entry.since, at: entry.at });
        Ok(())
    }

    fn changes(&mut self, entry: &Entry) -> Result<(), Blind> {
        if let Some(path) = self.outside(entry, entry.text)? {
            self.finds_and_changes(path, entry);
        }
        Ok(())
    }

    fn finds_and_changes(&mut self, path: PathBuf, entry: &Entry) {
        remember(&mut self.found, &path, entry.at);
        self.seen.present.insert(path.clone());
        self.seen.written.insert(path);
    }

    fn removes(&mut self, entry: &Entry, path: &[u8]) -> Result<(), Blind> {
        let plain = self.paths.plain(path_of(path), false).path;
        if let Some(path) = self.outside(entry, path)? {
            self.finds_and_changes(path, entry);
        }
        self.paths.make(&plain, Change { how: How::GoesAway, since: entry.since, at: entry.at });
        self.gone.insert(plain);
        Ok(())
    }

    fn moves(&mut self, entry: &Entry) -> Result<(), Blind> {
        let itself = Entry { detail: entry.detail | detail::ITSELF, ..*entry };
        let (from, to) = both(entry)?;
        if let Some(from) = self.outside(&itself, from)? {
            if entry.detail & detail::A_FILE == 0 {
                return Err(Blind::unseen(format!("moves {}, which was there before", from.display())));
            }
            // What was in one place is now in the other, which is theirs.
            self.seen.files.insert(from);
        }
        let [old, new] = [from, to].map(|it| self.paths.plain(path_of(it), false).path);
        let links = self.paths.take_links(&old);
        self.removes(&itself, from)?;
        self.makes(&itself, to)?;
        self.paths.put_links(links, &old, &new);
        Ok(())
    }

    fn doubles(&mut self, entry: &Entry) -> Result<(), Blind> {
        let itself = Entry { detail: entry.detail | detail::ITSELF, ..*entry };
        let (file, other) = both(entry)?;
        if let Some(file) = self.outside(&itself, file)? {
            remember(&mut self.found, &file, entry.at);
            self.seen.files.insert(file);
        }
        // Whoever writes in one writes in the other.
        let target = self.paths.plain(path_of(file), false).path;
        self.links(&itself, other, target)
    }

    fn links(&mut self, entry: &Entry, link: &[u8], target: PathBuf) -> Result<(), Blind> {
        self.makes(entry, link)?;
        let link = self.paths.plain(path_of(link), false).path;
        self.paths.link(&link, target);
        Ok(())
    }

    fn asks(&mut self, entry: &Entry) -> Result<(), Blind> {
        let name = text_of(entry.text)?;
        if !self.processes.had_set(entry.process, &name, entry.since) {
            self.seen.variables.insert(name);
        }
        Ok(())
    }

    /// Now that all of them are over, except perhaps for one.
    fn end(mut self, but: Option<u32>) -> Result<Seen, Blind> {
        for silence in self.processes.silences(but).collect::<Vec<_>>() {
            self.check(Err(silence));
        }
        if self.processes.reach_others() {
            let why = "asks about a process that it did not start, or sends it a signal";
            self.check(Err(Blind::restless(why)));
        }
        if let Some(stranger) = self.addresses.stranger() {
            let why = format!("connects to {stranger}, which is not one of its own servers");
            self.check(Err(Blind::restless(why)));
        }
        for path in mem::take(&mut self.told) {
            let looked = self.looked_unseen(path);
            self.check(looked);
        }
        self.seen.written.retain(|it| !self.new.contains(it) || !self.gone.contains(it));
        self.others_with_the_same_file();
        self.found_while_it_was_made();
        self.contradictions();
        if let Some(blind) = self.blind {
            return Err(blind);
        }
        forget_the_obvious(&mut self.seen);
        Ok(self.seen)
    }

    /// Finds out what a path is that nobody saw anybody open.
    fn looked_unseen(&mut self, path: PathBuf) -> Result<(), Blind> {
        let seen = &mut self.seen;
        // If they have changed it since then, it does not say any more what it was.
        let is_changed = seen.written.contains(&path) || self.paths.are_theirs(&path, u32::MAX);
        let paths = match fs::metadata(&path) {
            _ if is_changed => &mut seen.files,
            Ok(it) if it.is_file() => &mut seen.files,
            Ok(it) if it.is_dir() => &mut seen.folders,
            Ok(_) => return Err(not_a_file(&path)),
            Err(it) if matches!(it.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => &mut seen.absent,
            Err(_) => return Err(Blind::unseen(format!("is not allowed to look at {}", path.display()))),
        };
        paths.insert(path);
        Ok(())
    }

    /// A file can have several names, and whoever changes it through one changes them all. We know those that the
    /// programs gave, but there may have been others before.
    fn others_with_the_same_file(&mut self) {
        let identity = |path: &Path| fs::metadata(path).ok().map(|it| (it.dev(), it.ino()));
        let seen = &self.seen;
        // Whoever makes a link does not change what is behind it.
        let changed = seen.written.iter().filter(|it| !self.paths.is_link(it));
        let changed: HashSet<_> = changed.filter_map(|it| identity(it)).collect();
        if changed.is_empty() {
            return;
        }
        let looked = seen.files.iter().chain(&seen.dated).chain(&seen.folders);
        let same: Vec<_> = looked.filter(|it| identity(it).is_some_and(|it| changed.contains(&it))).cloned().collect();
        self.seen.written.extend(same);
    }

    /// Whether a line about a path was written when what made that path theirs had begun, at least.
    fn is_after(&self, line: Option<&u32>, change: Option<&Change>) -> bool {
        line.zip(change).is_some_and(|(at, change)| change.since <= *at)
    }

    /// Between the moment when somebody makes something and the line that says so, others can find it already. That
    /// does not come from outside: there was nothing before.
    fn found_while_it_was_made(&mut self) {
        let was_made = |(path, at): &(&PathBuf, &u32)| {
            let change = self.paths.first_change(path).filter(|it| it.how == How::Appears);
            self.is_after(Some(at), change)
        };
        let paths: Vec<_> = self.found.iter().filter(was_made).map(|(path, _)| path.clone()).collect();
        paths.iter().for_each(|it| self.seen.forget(it));
    }

    /// What was there and was not. If one of them was removing it, that says it all. Nobody else should be doing that
    /// now, and if there was somebody whom we did not see, it could be them.
    fn contradictions(&mut self) {
        let Seen { files, folders, dated, present, programs, absent, .. } = &self.seen;
        let was_there = [files, folders, dated, present, programs].into_iter().flatten();
        for path in was_there.filter(|it| absent.contains(*it)).cloned().collect::<BTreeSet<_>>() {
            let change = self.paths.first_change(&path).filter(|it| it.how == How::GoesAway);
            if self.is_after(self.missed.get(&path), change) {
                self.seen.absent.remove(&path);
                continue;
            }
            let why = format!("sees {} appear or go away, and we do not know why", path.display());
            let is_restless = self.blind.is_none() && self.seen.known.is_empty();
            self.check(Err(Blind { why, is_restless }));
        }
    }
}

impl Seen {
    /// Leaves out something that was not there.
    fn forget(&mut self, path: &Path) {
        let Self { files, folders, dated, present, links, programs, .. } = self;
        [files, folders, dated, present, links, programs].into_iter().for_each(|it| _ = it.remove(path));
    }
}

/// Leaves out what is known from something else that is in another list.
fn forget_the_obvious(seen: &mut Seen) {
    let Seen { files, folders, dated, present, programs, known, .. } = seen;
    let without = |paths: &mut BTreeSet<PathBuf>, more: &[&BTreeSet<PathBuf>]| {
        paths.retain(|path| !more.iter().any(|it| it.contains(path)));
    };
    without(files, &[programs]);
    without(dated, &[files, programs, known]);
    without(present, &[files, folders, dated, programs, known]);
}

/// Somebody called a function that is in none of our lists.
fn calls(function: &str) -> Blind {
    /// How the names start of those that have to do with the network, with other processes, with the devices of the
    /// machine, or with memory that several programs share.
    const RESTLESS: &str = "shm sem msg gethostby getaddrinfo getifaddrs if_ res_ dns_ DNSService nw_ connectx \
                            proc_ task_for_pid ptrace bootstrap_ mach_msg xpc_ notify_ getutx host_ processor_ \
                            IO CG SCDynamicStore SecItem";
    let why = format!("calls `{function}`, and we do not know what that looks at");
    Blind { why, is_restless: RESTLESS.split_whitespace().any(|it| function.starts_with(it)) }
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    fn set(paths: &[&str]) -> BTreeSet<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    /// What we say of a log if nobody knows any program.
    fn told(log: &Log) -> Result<Seen, Blind> {
        tell(log, &[], &|_| None)
    }

    fn unseen(log: &Log) -> String {
        let blind = told(log).unwrap_err();
        assert!(!blind.is_restless, "{blind:?}");
        blind.why
    }

    fn restless(log: &Log) -> String {
        let blind = told(log).unwrap_err();
        assert!(blind.is_restless, "{blind:?}");
        blind.why
    }

    /// The text of a line that starts with the number of a process.
    fn with(number: u32, text: &str) -> Vec<u8> {
        [&number.to_ne_bytes(), text.as_bytes()].concat()
    }

    #[test]
    fn a_log_where_nothing_happens() {
        assert_eq!(told(&Log::started()), Ok(Seen::default()));
    }

    #[test]
    fn a_look_that_started_before_the_file_was_made_is_from_outside() {
        let mut log = Log::started();
        let before = log.add(0, Event::Finds, "/a");
        let since = log.add_with(0, Event::Makes, 0, before, b"/file");
        log.add_with(1, Event::Reads, 0, before, b"/file");
        assert_eq!(told(&log).unwrap().files, set(&["/file"]));

        let mut log = Log::started();
        log.add(0, Event::Finds, "/a");
        log.add_with(0, Event::Makes, 0, before, b"/file");
        log.add_with(1, Event::Reads, 0, since, b"/file");
        assert_eq!(told(&log).unwrap().files, set(&[]));
    }

    #[test]
    fn a_file_that_appears_by_itself_is_restless() {
        let mut log = Log::started();
        log.add(0, Event::Misses, "/a/file");
        log.add(0, Event::Reads, "/a/file");
        assert_eq!(restless(&log), "sees /a/file appear or go away, and we do not know why");
    }

    /// Somebody finds a file before we hear who made it. That one may have begun before, or not.
    fn found_too_soon(event: Event, detail: u8, had_begun: bool) -> Log {
        let mut log = Log::started();
        let begins = log.add(0, Event::Lists, "/");
        log.add_with(0, Event::Reads, 0, begins, b"/a/file");
        let after = log.add_with(0, Event::Measures, detail::ITSELF, begins, b"/a/file");
        let text: &[u8] = if event == Event::Moves { b"/mine\0/a" } else { b"/a/file" };
        log.add_with(0, event, detail | detail::A_FILE, if had_begun { begins } else { after }, text);
        log
    }

    #[test]
    fn a_file_that_one_finds_while_another_one_is_making_it() {
        for (event, detail) in
            [(Event::Makes, detail::NEW), (Event::Makes, detail::NEW_IN_SILENCE), (Event::Moves, detail::NEW)]
        {
            let mut log = found_too_soon(event, detail, true);
            // What they do with it afterwards does not matter.
            log.add(0, Event::Removes, "/a/file");
            let seen = told(&log).unwrap();
            assert!(!seen.files.contains(Path::new("/a/file")), "{seen:?}");
            assert_eq!((seen.dated, seen.links), (set(&[]), set(&[])));
        }
        let seen = told(&found_too_soon(Event::Makes, detail::NEW_IN_SILENCE, false)).unwrap();
        assert_eq!(seen.files, set(&["/a/file"]));
        // There was another one before, and it is not theirs.
        let seen = told(&found_too_soon(Event::Makes, 0, true)).unwrap();
        assert_eq!(seen.files, set(&["/a/file"]));
        let why = "sees /a/file appear or go away, and we do not know why";
        assert_eq!(restless(&found_too_soon(Event::Makes, detail::NEW, false)), why);
    }

    #[test]
    fn a_file_that_one_misses_while_another_one_is_removing_it() {
        let goes_away = |begins_before: bool| {
            let mut log = Log::started();
            let begins = log.add(0, Event::Reads, "/a/file");
            let after = log.add_with(0, Event::Misses, 0, begins, b"/a/file");
            log.add_with(0, Event::Removes, detail::ITSELF, if begins_before { begins } else { after }, b"/a");
            log
        };
        let seen = told(&goes_away(true)).unwrap();
        assert_eq!((seen.files, seen.absent), (set(&["/a/file"]), set(&[])));
        assert_eq!(restless(&goes_away(false)), "sees /a/file appear or go away, and we do not know why");
    }

    #[test]
    fn a_variable_that_changes_while_a_program_starts() {
        let mut log = Log::started();
        let begins = log.add(0, Event::Sets, "BEFORE");
        log.add(0, Event::Sets, "WHILE");
        log.add_with(0, Event::Starts, 0, begins, &with(1, "/bin/a"));
        log.arrives(1, "/bin/a");
        log.add(1, Event::Asks, "BEFORE");
        log.add(1, Event::Asks, "WHILE");
        assert_eq!(told(&log).unwrap().variables, ["WHILE".to_owned()].into());
    }

    #[test]
    fn a_variable_is_theirs_from_the_first_time_that_they_change_it() {
        let asks_since = |asks: &dyn Fn(u32, u32) -> u32| {
            let mut log = Log::started();
            let begins = log.add(0, Event::Finds, "/a");
            let first = log.add(0, Event::Sets, "A");
            log.add(0, Event::Sets, "A");
            log.add_with(0, Event::Asks, 0, asks(begins, first), b"A");
            told(&log).unwrap().variables
        };
        assert_eq!(asks_since(&|_, first| first), [].into());
        // Another thread asks while this one changes it, and nobody knows what it got.
        assert_eq!(asks_since(&|begins, _| begins), ["A".to_owned()].into());
    }

    #[test]
    fn a_file_that_appears_when_there_is_somebody_whom_we_do_not_see_can_be_theirs() {
        let mut log = Log::started();
        log.add(0, Event::Misses, "/file");
        log.add(0, Event::Passes, with(1, "cc"));
        log.add(0, Event::StartsIn, with(1, "/"));
        log.add_with(0, Event::Starts, detail::UNSEEN, 0, &with(1, "/usr/bin/cc"));
        log.add(0, Event::Reads, "/file");
        let why = "sees /file appear or go away, and we do not know why".into();
        assert_eq!(tell(&log, &[], &|_| Some(Known::default())), Err(Blind { why, is_restless: false }));
        assert_eq!(unseen(&log), "runs /usr/bin/cc, which nobody can look into");
    }

    #[test]
    fn a_folder_that_is_missing_and_not_the_file() {
        let mut log = Log::started();
        log.add_with(0, Event::Misses, detail::ITS_FOLDER, 500, b"/a/new");
        assert_eq!(told(&log).unwrap().absent, set(&["/a"]));
    }

    #[test]
    fn a_program_that_never_says_that_it_is_there() {
        let mut log = Log::started();
        log.add(0, Event::Starts, with(1, "/bin/a"));
        assert_eq!(unseen(&log), "runs /bin/a, which never said that it was there");
        log.arrives(1, "/bin/a");
        assert_eq!(told(&log).unwrap().programs, set(&["/bin/a"]));
    }

    #[test]
    fn a_first_program_that_never_says_that_it_is_there() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("log");
        for is_seen in [true, false] {
            crate::log::create(&path, Path::new("/program"), is_seen).unwrap();
            let log = crate::log::read(&path).unwrap();
            assert_eq!(unseen(&log), "does not let anybody look into it");
        }
    }

    #[test]
    fn a_copy_that_never_says_that_it_is_there() {
        let mut log = Log::started();
        log.add_with(0, Event::Starts, detail::COPY, 500, &with(1, ""));
        assert_eq!(unseen(&log), "makes a copy of itself that never said that it was there");
        log.arrives(1, "");
        assert_eq!(told(&log), Ok(Seen::default()));
    }

    #[test]
    fn a_program_that_did_not_start_is_nobody() {
        let mut log = Log::started();
        log.add(0, Event::Starts, with(1, "/bin/a"));
        log.add_with(0, Event::Starts, detail::UNSEEN, 500, &with(2, "/bin/b"));
        log.add(0, Event::DoesNotStart, with(1, ""));
        log.add(0, Event::DoesNotStart, with(2, ""));
        assert_eq!(told(&log), Ok(Seen::default()));
    }

    #[test]
    fn a_script_has_another_program_behind_and_a_link_has_its_target() {
        let mut log = Log::started();
        log.add(0, Event::Starts, with(1, "/bin/script"));
        log.arrives(1, "/bin/interpreter");
        assert_eq!(told(&log).unwrap().programs, set(&["/bin/script", "/bin/interpreter"]));
    }

    #[test]
    fn who_could_look_at_all_the_variables() {
        let mut log = Log::started();
        log.add(0, Event::Starts, with(1, "/bin/script"));
        log.arrives(1, "/bin/interpreter");
        log.add(1, Event::AsksForAll, "");
        assert_eq!(told(&log).unwrap().all_variables, set(&["/bin/interpreter"]));
        // It does not matter who made it.
        log.add(0, Event::Makes, "/mine");
        log.add(0, Event::Starts, with(2, "/mine"));
        log.arrives(2, "/mine");
        log.add(2, Event::AsksForAll, "");
        // A copy is the same program.
        log.add_with(0, Event::Starts, detail::COPY, 500, &with(3, ""));
        log.arrives(3, "");
        log.add(3, Event::AsksForAll, "");
        assert_eq!(told(&log).unwrap().all_variables, set(&["/bin/interpreter", "/mine", "/program"]));
    }

    #[test]
    fn a_program_that_they_made_is_theirs() {
        let mut log = Log::started();
        log.add(0, Event::Makes, "/a");
        log.add(0, Event::Starts, with(1, "/a/program"));
        log.arrives(1, "/a/program");
        assert_eq!(told(&log).unwrap().programs, set(&[]));
    }

    #[test]
    fn a_signal_to_a_process_of_their_own() {
        let mut log = Log::started();
        log.add(0, Event::Reaches, with(7, ""));
        assert_eq!(restless(&log), "asks about a process that it did not start, or sends it a signal");
        log.add(0, Event::Runs, with(7, ""));
        assert_eq!(told(&log), Ok(Seen::default()));
    }

    #[test]
    fn a_line_about_a_process_that_nobody_knows() {
        let mut log = Log::started();
        log.arrives(5, "/bin/a");
        assert_eq!(unseen(&log), DAMAGED);
        for (event, text) in [(Event::Starts, "1"), (Event::Moves, "/a"), (Event::Reads, "a")] {
            let mut log = Log::started();
            log.add(0, event, text);
            assert_eq!(unseen(&log), DAMAGED, "{event:?}");
        }
    }

    #[test]
    fn a_number_is_only_for_one_process() {
        let mut log = Log::started();
        log.add(0, Event::Starts, with(0, "/bin/a"));
        assert_eq!(unseen(&log), DAMAGED);
    }

    #[test]
    fn names_that_are_not_text() {
        let mut log = Log::started();
        log.add(0, Event::Asks, b"\xff");
        assert_eq!(unseen(&log), "uses names that are not text");
    }

    #[test]
    fn some_functions_that_we_do_not_know_are_restless() {
        for (function, is_restless) in
            [("shm_open", true), ("sem_open", true), ("getifaddrs", true), ("fts_open", false), ("nftw", false)]
        {
            let mut log = Log::started();
            log.add(0, Event::Calls, function);
            let why = format!("calls `{function}`, and we do not know what that looks at");
            assert_eq!(told(&log), Err(Blind { why, is_restless }));
        }
    }

    #[test]
    fn the_first_reason_is_enough_unless_another_one_is_restless() {
        let mut log = Log::started();
        log.add(0, Event::Loses, "does one thing");
        log.add(0, Event::Loses, "does another thing");
        assert_eq!(unseen(&log), "does one thing");
        log.add(0, Event::Depends, "asks somebody");
        log.add(0, Event::Depends, "asks somebody else");
        assert_eq!(restless(&log), "asks somebody");
    }

    #[test]
    fn a_damaged_log_is_a_story_or_there_is_a_reason() {
        let mut log = Log::started();
        let program = "/program";
        log.add(0, Event::Reads, "/etc/hosts");
        log.add(0, Event::Asks, "HOME");
        log.add_with(0, Event::Makes, detail::NEW, 0, b"/t/new");
        log.add(0, Event::Links, b"/t/link\0/etc");
        log.add(0, Event::Reads, "/t/link/passwd");
        log.add_with(0, Event::Moves, detail::A_FILE, 0, b"/t/new\0/t/old");
        log.add(0, Event::Doubles, b"/t/old\0/t/other");
        log.add(0, Event::Removes, "/t/other");
        log.add(0, Event::Gives, with(1, "A=b"));
        log.add(0, Event::Passes, with(1, "sh"));
        log.add(0, Event::Passes, with(1, "word"));
        log.add(0, Event::StartsIn, with(1, "/t"));
        log.add_with(0, Event::Starts, detail::UNSEEN, 0, &with(1, "/bin/sh"));
        log.arrives(1, program);
        log.add(1, Event::Sets, "C=d");
        log.add(1, Event::Runs, with(7, ""));
        log.add(1, Event::Reaches, with(7, ""));
        log.add(1, Event::Misses, "/nothing/here");
        let knows = |_: &Closed| Some(Known { files: vec!["a".into()], ..Known::default() });
        assert_eq!(tell(&log, &[], &knows).map(drop), Ok(()));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        read_damaged(&[log.written()], move |bytes| {
            let _ = &dir;
            fs::write(&path, bytes).unwrap();
            if let Ok(log) = crate::log::read(&path) {
                _ = tell(&log, &["/t".into()], &knows);
                _ = tell_of_compiler(&log, &knows);
            }
        });
    }
}
