//! Keeps verdicts on disk, for every command and every worktree of one user.
//!
//! - **Complete or absent.** An entry is written elsewhere and then takes its name, and it is sealed. If a machine
//!   loses power in the middle, what is left does not fit its seal, and it is as if it were not there.
//! - **Only what we wrote.** The seal is a hash with a key, over the content and the name of the entry. If somebody
//!   edits an entry, or moves it to the place of another source, it does not fit either. The key is in the same
//!   directory, so this stops accidents, other users and programs that do not know us. It does not stop a program that
//!   runs as the same user and wants to forge a verdict: that one can read the key.
//! - **The last word stays.** What stock Rust has said is never replaced by something less sure, but only by what it
//!   says later: a test may change its mind. Unless [nobody can tell](Book::record_anew) whether it is about the same.
//! - **Bad news arrives.** The book knows what each worktree believes about each source, which is the last thing that
//!   it was told. While that is wrong there is an [alarm](Book::alarms) for it, also if they are working on something
//!   else by now. It ends when they have [heard](Book::heard) it, or when stock Rust speaks again and they turn out to
//!   be right. Alarms are written before the verdict and removed after it. So a process that dies in between may make
//!   one arrive twice, and loses none.
//! - **Nobody's name.** Worktrees are kept as hashes with the key, never as paths.
//!
//! A program that finds a book of a newer version does not touch it. It works without one, which is always possible:
//! everything here can be found out again. One of an older version starts again, and everybody asks again.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::disk;
use crate::time::Time;
use crate::verdict::{Digest, Record, State, Subject, Verdict, Word};

/// The version of everything below. Nobody but us has had the first one, so nothing here reads it: it did not say all
/// that an answer was about. Once people have a version, the next one has to read what it wrote.
const SCHEMA: u32 = 2;

/// The verdicts of one user.
#[derive(Clone)]
pub struct Book {
    dir: PathBuf,
    key: [u8; 32],
}

/// What makes a directory a book.
#[derive(Serialize, Deserialize)]
struct Cover {
    schema: u32,
    key: [u8; 32],
}

/// What is known about one subject.
#[derive(Serialize, Deserialize)]
struct Entry {
    // Only here can a verdict be written without its message for programs.
    #[serde(serialize_with = "write_inside", deserialize_with = "read_inside")]
    verdict: Verdict,
    /// The worktrees that asked. An alarm has none.
    told: BTreeMap<String, Told>,
}

fn write_inside<S: Serializer>(verdict: &Verdict, to: S) -> Result<S::Ok, S::Error> {
    verdict.0.serialize(to)
}

fn read_inside<'a, D: Deserializer<'a>>(from: D) -> Result<Verdict, D::Error> {
    Record::deserialize(from).map(Verdict::new)
}

/// What a worktree believes.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Told {
    word: Word,
    /// Whether its source is still this one.
    here: bool,
}

impl Entry {
    /// Somebody asks, and is told this. If they believed something else that was wrong, they go on believing it until
    /// they hear the alarm: whoever asks for them may not show them the answer.
    fn tell(&mut self, who: String) {
        let word = self.verdict.belief();
        let told = self.told.entry(who).or_insert(Told { word, here: true });
        told.here = true;
        if !self.verdict.misled(told.word) {
            told.word = word;
        }
    }
}

impl Book {
    /// Opens the book in this directory, or starts it. The directory becomes private to this user.
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        disk::directory(&dir)?;
        if fs::metadata(&dir)?.permissions().mode() & 0o077 != 0 {
            // Only its owner can do this, so a directory of somebody else is an error.
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        }
        let cover = dir.join("book");
        let text = match disk::read(&cover)?.filter(|it| counts(it)) {
            Some(it) => it,
            None => start(&dir, &cover)?,
        };
        match serde_json::from_slice(&text) {
            Ok(Cover { schema: SCHEMA, key }) => Ok(Self { dir, key }),
            _ => {
                let reason = format!("{} is from another version, so it is left alone", cover.display());
                Err(io::Error::new(io::ErrorKind::Unsupported, reason))
            }
        }
    }

    /// What is known about something, for somebody in this worktree. If it turns out to be wrong, they will get an
    /// alarm.
    ///
    /// If it was superseded, it is provisional again: the source is back, and the answer was about it.
    pub fn ask(&self, subject: &Subject, worktree: &Path) -> io::Result<Option<Verdict>> {
        let (place, who) = (self.place(subject)?, self.who(worktree));
        let Some(Entry { verdict, told }) = self.read(&place)? else { return Ok(None) };
        let known = Told { word: verdict.belief(), here: true };
        if verdict.word() != Word::Superseded && told.get(&who) == Some(&known) {
            return Ok(Some(verdict));
        }
        let _lock = lock(&self.dir)?;
        // It may have changed while nobody had the lock.
        let Some(mut entry) = self.read(&place)? else { return Ok(None) };
        if let State::Superseded { engine, .. } = entry.verdict.0.state {
            entry.verdict.0.state = State::waiting(engine.0);
        }
        entry.tell(who);
        self.publish(&place, &entry)?;
        Ok(Some(entry.verdict))
    }

    /// Somebody asks this, and gets this answer. If it was there [before anybody asked](Verdict::unasked), it counts
    /// like all the others from now on.
    pub fn asked(&self, mut verdict: Verdict) -> io::Result<Verdict> {
        if verdict.0.is_unasked {
            let place = self.place(verdict.subject())?;
            let _lock = lock(&self.dir)?;
            if let Some(mut entry) = self.read(&place)? {
                entry.verdict.0.is_unasked = false;
                self.publish(&place, &entry)?;
            }
            verdict.0.is_unasked = false;
        }
        Ok(verdict)
    }

    /// Writes down what somebody in this worktree is going to be told, or what stock Rust said about what they were
    /// told. Returns what the book says now, which may be better.
    pub fn record(&self, verdict: &Verdict, worktree: &Path) -> io::Result<Verdict> {
        self.write_down(verdict, worktree, |old| sureness(old) > sureness(verdict))
    }

    /// The same, if the source may not be as it was for whoever answered before, and nobody can tell. Then only this
    /// one counts, however sure the other was.
    pub fn record_anew(&self, verdict: &Verdict, worktree: &Path) -> io::Result<Verdict> {
        self.write_down(verdict, worktree, |_| false)
    }

    fn write_down(
        &self,
        verdict: &Verdict,
        worktree: &Path,
        stays: impl FnOnce(&Verdict) -> bool,
    ) -> io::Result<Verdict> {
        let subject = verdict.subject();
        let (place, who) = (self.place(subject)?, self.who(worktree));
        let _lock = lock(&self.dir)?;
        let mut entry = Entry { verdict: verdict.clone(), told: BTreeMap::new() };
        if let Some(old) = self.read(&place)? {
            entry.told = old.told;
            // Whoever makes sure of it may have begun before somebody asked.
            entry.verdict = entry.verdict.asked_like(&old.verdict);
            if stays(&old.verdict) {
                entry.verdict = old.verdict;
            }
        }
        entry.tell(who);
        self.publish(&place, &entry)?;
        Ok(entry.verdict)
    }

    /// This worktree has a newer source, called `by`. When all the worktrees that asked have moved on, a provisional
    /// verdict is superseded.
    pub fn moved_on(&self, subject: &Subject, worktree: &Path, by: Digest, at: Time) -> io::Result<()> {
        let (place, who) = (self.place(subject)?, self.who(worktree));
        let _lock = lock(&self.dir)?;
        let Some(mut entry) = self.read(&place)? else { return Ok(()) };
        entry.told.entry(who).and_modify(|it| it.here = false);
        if entry.told.values().all(|it| !it.here)
            && let Ok(superseded) = entry.verdict.clone().superseded(by, at)
        {
            entry.verdict = superseded;
        }
        self.publish(&place, &entry)
    }

    /// Everything that is known about one source, whatever was asked about it, the oldest first.
    ///
    /// This does not count as telling anybody. Before showing one of these to somebody, [ask](Self::ask) for it, or no
    /// alarm will reach them.
    pub fn about(&self, snapshot: &Digest, environment: &Digest) -> io::Result<Vec<Verdict>> {
        self.all(&self.shelf(snapshot, environment)?)
    }

    /// What whoever is in this worktree goes by about one source, the oldest first: for each command, what is known
    /// with the same [`left`](Subject::left), or else the last thing that they were told. What others were told where
    /// there is something else is not for them.
    ///
    /// This does not count as telling anybody either.
    pub fn known(
        &self,
        snapshot: &Digest,
        environment: &Digest,
        left: Option<Digest>,
        worktree: &Path,
    ) -> io::Result<Vec<Verdict>> {
        let who = self.who(worktree);
        let is_here = |it: &Entry| it.verdict.subject().left == left;
        let mut entries = self.entries(&self.shelf(snapshot, environment)?)?;
        entries.retain(|it| is_here(it) || it.told.contains_key(&who));
        entries.sort_by_key(|it| (is_here(it), it.verdict.answered_at(), it.verdict.settled_at()));
        let (mut seen, last) = (HashSet::new(), entries.into_iter().rev().map(|it| it.verdict));
        let mut known: Vec<_> = last.filter(|it| seen.insert(it.subject().command.clone())).collect();
        known.sort_by_key(Verdict::answered_at);
        Ok(known)
    }

    /// The verdicts about which this worktree was told something that is wrong, the oldest first. Give them with the
    /// next answer, whatever the question was, and then say that they were [heard](Self::heard).
    ///
    /// Wrong is that it passes, when stock Rust says that it does not, and that it fails, when an engine was wrong
    /// about that. If they were told that it fails and it was an unstable test, there is no alarm: there would be too
    /// many, and nobody would read the others.
    pub fn alarms(&self, worktree: &Path) -> io::Result<Vec<Verdict>> {
        self.all(&format!("alarms/{}", self.who(worktree)))
    }

    /// These have been shown to whoever is in this worktree, so now they believe them.
    pub fn heard(&self, worktree: &Path, alarms: &[Verdict]) -> io::Result<()> {
        let who = self.who(worktree);
        for alarm in alarms {
            let place = self.place(alarm.subject())?;
            let _lock = lock(&self.dir)?;
            if let Some(mut entry) = self.read(&place)? {
                let word = alarm.belief();
                entry.told.entry(who.clone()).or_insert(Told { word, here: false }).word = word;
                self.publish(&place, &entry)?;
            } else {
                disk::remove(&self.dir.join(self.alarm(&who, alarm.subject())?))?;
            }
        }
        Ok(())
    }

    /// Forgets everything that happened before this moment, and says how many entries that was.
    pub fn forget(&self, before: Time) -> io::Result<usize> {
        let _lock = lock(&self.dir)?;
        let mut forgotten = 0;
        let shelves = disk::list(&self.dir.join("verdicts"))?.into_iter().chain(disk::list(&self.dir.join("alarms"))?);
        // Finder leaves files of its own wherever somebody looks.
        for shelf in shelves.filter(|it| it.is_dir()) {
            for file in disk::list(&shelf)? {
                // The time of the file is the one of its verdict, so there is no need to read it.
                if Time::from(fs::metadata(&file)?.modified()?) < before {
                    fs::remove_file(&file)?;
                    forgotten += 1;
                }
            }
            if disk::list(&shelf)?.is_empty() {
                fs::remove_dir(&shelf)?;
            }
        }
        Ok(forgotten)
    }

    /// A name that means nothing without the key.
    fn name(&self, what: &[u8]) -> String {
        blake3::keyed_hash(&self.key, what).to_hex().to_string()
    }

    /// What we call a worktree.
    fn who(&self, worktree: &Path) -> String {
        self.name(worktree.as_os_str().as_bytes())
    }

    /// Where everything about one source is.
    fn shelf(&self, snapshot: &Digest, environment: &Digest) -> io::Result<String> {
        Ok(format!("verdicts/{}", self.name(&serde_json::to_vec(&(snapshot, environment))?)))
    }

    fn place(&self, subject: &Subject) -> io::Result<String> {
        let Subject { snapshot, environment, left, command } = subject;
        let what = serde_json::to_vec(&(command, left))?;
        Ok(format!("{}/{}", self.shelf(snapshot, environment)?, self.name(&what)))
    }

    fn alarm(&self, who: &str, subject: &Subject) -> io::Result<String> {
        Ok(format!("alarms/{who}/{}", self.name(&serde_json::to_vec(subject)?)))
    }

    /// The hash that only we can make, for this content in this place.
    fn seal(&self, place: &str, body: &[u8]) -> blake3::Hash {
        blake3::Hasher::new_keyed(&self.key).update(place.as_bytes()).update(b"\n").update(body).finalize()
    }

    /// What is in a place, if it is ours and complete.
    fn read(&self, place: &str) -> io::Result<Option<Entry>> {
        let Some(bytes) = disk::read(&self.dir.join(place))? else { return Ok(None) };
        let Some((seal, body)) = bytes.split_at_checked(blake3::OUT_LEN * 2) else { return Ok(None) };
        let fits = blake3::Hash::from_hex(seal).is_ok_and(|it| it == self.seal(place, body));
        Ok(if fits { serde_json::from_slice(body).ok() } else { None })
    }

    /// Every verdict that can be read in a directory, the oldest first.
    fn all(&self, shelf: &str) -> io::Result<Vec<Verdict>> {
        let mut verdicts: Vec<_> = self.entries(shelf)?.into_iter().map(|it| it.verdict).collect();
        verdicts.sort_by_key(Verdict::answered_at);
        Ok(verdicts)
    }

    fn entries(&self, shelf: &str) -> io::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for file in disk::list(&self.dir.join(shelf))? {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            entries.extend(self.read(&format!("{shelf}/{name}"))?);
        }
        Ok(entries)
    }

    /// Writes what is known about something, with an alarm for each worktree that it misled and for no other. Only with
    /// the lock.
    fn publish(&self, place: &str, entry: &Entry) -> io::Result<()> {
        let Entry { verdict, told } = entry;
        let (misled, right): (Vec<_>, Vec<_>) = told.iter().partition(|(_, it)| verdict.misled(it.word));
        for (who, _) in misled {
            let alarm = Entry { verdict: verdict.clone(), told: BTreeMap::new() };
            self.write(&self.alarm(who, verdict.subject())?, &alarm)?;
        }
        self.write(place, entry)?;
        for (who, _) in right {
            disk::remove(&self.dir.join(self.alarm(who, verdict.subject())?))?;
        }
        Ok(())
    }

    /// Puts something in a place. Only with the lock.
    fn write(&self, place: &str, entry: &Entry) -> io::Result<()> {
        let body = serde_json::to_vec(entry)?;
        let mut bytes = self.seal(place, &body).to_hex().as_bytes().to_vec();
        bytes.extend(body);
        let file = self.dir.join(place);
        file.parent().map_or(Ok(()), disk::directory)?;
        let when = entry.verdict.settled_at().unwrap_or(entry.verdict.answered_at());
        put(&self.dir, &file, &bytes, |it| it.set_modified(when.into()))
    }
}

/// How much a verdict is worth beside another one about the same.
fn sureness(verdict: &Verdict) -> u8 {
    match verdict.0.state {
        State::Superseded { .. } => 0,
        State::Unanswered { .. } => 1,
        State::Provisional { .. } => 2,
        State::Confirmed { .. } | State::Contradicted { .. } => 3,
    }
}

/// Starts a book, unless somebody else is quicker. Returns its cover. If the one that was there is damaged, or older,
/// nobody has its key from now on, so whatever is in the book is as if it were not there.
fn start(dir: &Path, cover: &Path) -> io::Result<Vec<u8>> {
    let _lock = lock(dir)?;
    if let Some(theirs) = disk::read(cover)?.filter(|it| counts(it)) {
        return Ok(theirs);
    }
    let mut key = [0; 32];
    File::open("/dev/urandom")?.read_exact(&mut key)?;
    let text = serde_json::to_vec(&Cover { schema: SCHEMA, key })?;
    // Half an entry costs only itself, but half a cover costs the whole book.
    put(dir, cover, &text, File::sync_all)?;
    Ok(text)
}

/// Whether this can be the cover of a book of this version, or of a newer one. They are all one object, and half of one
/// is not JSON.
fn counts(cover: &[u8]) -> bool {
    match serde_json::from_slice::<Cover>(cover) {
        Ok(it) => it.schema >= SCHEMA,
        Err(_) => serde_json::from_slice::<IgnoredAny>(cover).is_ok(),
    }
}

/// Lets one write at a time, until the file is dropped. The system also ends it if the process dies.
fn lock(dir: &Path) -> io::Result<File> {
    let file = disk::open(&dir.join("lock"), |it| it.write(true))?;
    file.lock()?;
    Ok(file)
}

/// Makes a file appear with all of its content. Only with the lock, because the one that is being written has always
/// the same name: then a process that dies leaves one behind, and never two.
fn put(dir: &Path, file: &Path, bytes: &[u8], finish: impl Fn(&File) -> io::Result<()>) -> io::Result<()> {
    let new = dir.join("new");
    let mut writer = disk::open(&new, |it| it.write(true).truncate(true))?;
    writer.write_all(bytes)?;
    finish(&writer)?;
    fs::rename(new, file)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;
    use std::thread;

    use chispa_vandal::read_damaged;

    use super::*;
    use crate::compare::{Comparison, TestName};
    use crate::examples::{about, at, says, settle};
    use crate::kept::Kept;
    use crate::verdict::{STOCK, Stock};

    const HERE: &str = "/work/here";
    const THERE: &str = "/work/there";

    /// A book in a directory that disappears.
    fn book() -> (tempfile::TempDir, Book) {
        let dir = tempfile::tempdir().unwrap();
        let book = Book::open(dir.path().join("book")).unwrap();
        (dir, book)
    }

    fn answered(command: &str, words: &str) -> Verdict {
        Verdict::answered(about(command), says("fast", words), at(1))
    }

    fn stock(command: &str, words: &str) -> Stock {
        Stock::new(about(command), says(STOCK, words), "1.0").unwrap()
    }

    /// Somebody in this worktree makes stock Rust speak again.
    fn again(book: &Book, words: &str, worktree: &str) -> Word {
        let verdict = Verdict::by_stock(stock("test", words), at(3));
        book.record(&verdict, Path::new(worktree)).unwrap().word()
    }

    fn asked(book: &Book, command: &str, worktree: &str) -> Option<Word> {
        book.ask(&about(command), Path::new(worktree)).unwrap().map(|it| it.word())
    }

    fn alarms(book: &Book, worktree: &str) -> Vec<Word> {
        book.alarms(Path::new(worktree)).unwrap().iter().map(Verdict::word).collect()
    }

    /// What somebody in this worktree goes by, where tests have left this.
    fn known(book: &Book, left: Option<Digest>, worktree: &str) -> Vec<Word> {
        let Subject { snapshot, environment, .. } = about("test");
        book.known(&snapshot, &environment, left, Path::new(worktree)).unwrap().iter().map(Verdict::word).collect()
    }

    /// Every entry of the book, but not its cover.
    fn entries(book: &Book, group: &str) -> Vec<PathBuf> {
        let list = |dir: PathBuf| fs::read_dir(dir).into_iter().flatten().map(|it| it.unwrap().path());
        let mut files: Vec<_> = list(book.dir.join(group)).flat_map(list).collect();
        files.sort();
        files
    }

    /// It has what stock Rust has confirmed there, with nothing about what tests had left. If somebody read that as
    /// nothing, it would be an answer also where it is not true. Here there is an alarm.
    #[test]
    fn what_the_first_version_wrote_is_not_there_and_everybody_asks_again() {
        let dir = tempfile::tempdir().unwrap();
        for file in include_str!("first-book.txt").lines() {
            let (place, content) = file.split_once(' ').unwrap();
            let path = dir.path().join(place);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        let (subject, open) = (about("d"), || Book::open(dir.path()).unwrap());
        assert_eq!(open().about(&subject.snapshot, &subject.environment).unwrap(), []);
        assert_eq!((known(&open(), None, THERE), alarms(&open(), HERE)), (vec![], vec![]));
        assert_eq!(asked(&open(), "d", THERE), None);
        open().record(&answered("d", "a+"), Path::new(THERE)).unwrap();
        assert_eq!(known(&open(), None, THERE), [Word::ProvisionalPass], "it starts again only once");
    }

    /// A test leaves something, and those of another command pass thanks to that. In another worktree it is not there.
    #[test]
    fn everybody_goes_by_what_is_true_where_they_are() {
        let (_dir, book) = book();
        let [one, two] = [about("test").snapshot, about("test").environment].map(Some);
        let says = |words: &str, left, worktree: &str| {
            let verdict = Verdict::by_stock(stock("test", words), at(3)).with_left(left);
            assert_eq!(book.record(&verdict, Path::new(worktree)).unwrap(), verdict);
        };
        says("a+", one, HERE);
        says("a-", None, THERE);
        for _ in 0..2 {
            assert_eq!(known(&book, one, HERE), [Word::ConfirmedPass]);
            assert_eq!(known(&book, None, THERE), [Word::ConfirmedFail]);
        }
        assert_eq!((alarms(&book, HERE), alarms(&book, THERE)), (vec![], vec![]), "both are right");
        assert_eq!(known(&book, one, "/work/elsewhere"), [Word::ConfirmedPass], "there it is as in the first one");
        assert_eq!(known(&book, two, "/work/elsewhere"), [], "and there it is as nowhere");
        // Their tests leave something more, and until they ask again this is what they were told.
        assert_eq!(known(&book, two, HERE), [Word::ConfirmedPass]);
        assert_eq!(known(&book, two, THERE), [Word::ConfirmedFail]);
        says("a-", two, HERE);
        assert_eq!(known(&book, two, HERE), [Word::ConfirmedFail]);
        assert_eq!(known(&book, one, HERE), [Word::ConfirmedPass], "somebody has put it back");
    }

    #[test]
    fn a_verdict_is_found_by_what_it_is_about() {
        let (_dir, book) = book();
        assert_eq!(asked(&book, "test", HERE), None);
        let verdict = answered("test", "a+ lib/b- c~");
        assert_eq!(book.record(&verdict, Path::new(HERE)).unwrap(), verdict);
        assert_eq!(book.ask(&about("test"), Path::new(THERE)).unwrap(), Some(verdict.clone()));
        assert_eq!(asked(&book, "check", HERE), None, "another command");
        for change in [
            |it: &mut Subject| it.command.dir = "leaf".into(),
            |it: &mut Subject| it.snapshot = it.environment,
            |it: &mut Subject| it.environment = it.snapshot,
        ] {
            let mut subject = about("test");
            change(&mut subject);
            assert_eq!(book.ask(&subject, Path::new(HERE)).unwrap(), None);
        }
    }

    #[test]
    fn everything_comes_back_as_it_was_also_to_another_process() {
        let (_dir, book) = book();
        let test = |name: &str| TestName { program: Some("lib".into()), name: Some(name.into()) };
        let in_doubt = State::Confirmed {
            engine: Some(Kept(says("fast", "lib/a- lib/b+"))),
            stock: Kept(says(STOCK, "lib/a+ lib/b-")),
            comparison: Some(Comparison::SameConclusion { why: "one of them changes its mind".into() }),
            unstable: vec![test("a")],
            failed_only_in_copy: vec![test("b")],
            at: at(4),
        };
        let all = [
            answered("a", "a+ b="),
            answered("b", "?killed"),
            settle(&answered("c", "a-"), "a-"),
            settle(&answered("d", "a+"), "E0502@lib.rs:9"),
            Verdict::by_stock(stock("e", "a+"), at(3)),
            Verdict::new(Record { subject: about("f"), at: at(1), state: in_doubt, is_unasked: false }),
            answered("check", "E0308@lib.rs:3"),
        ];
        all.iter().for_each(|it| assert_eq!(&book.record(it, Path::new(HERE)).unwrap(), it));
        let book = Book::open(&book.dir).unwrap();
        for verdict in &all {
            assert_eq!(book.ask(verdict.subject(), Path::new(HERE)).unwrap().as_ref(), Some(verdict));
        }
        let subject = about("a");
        let mut found = book.about(&subject.snapshot, &subject.environment).unwrap();
        assert_eq!(found.len(), all.len());
        assert!(found.is_sorted_by_key(Verdict::answered_at));
        found.retain(|it| !all.contains(it));
        assert_eq!(found, []);
        assert_eq!(book.about(&subject.environment, &subject.snapshot).unwrap(), []);
    }

    /// Only a question changes that. Neither whoever looks nor whoever makes sure of an answer has asked.
    #[test]
    fn an_answer_before_the_question_waits_for_somebody_to_ask() {
        let (_dir, book) = book();
        let ahead = answered("test -p leaf", "a+").unasked();
        let is_unasked = || book.ask(ahead.subject(), Path::new(THERE)).unwrap().unwrap().is_unasked();
        assert!(book.record(&ahead, Path::new(HERE)).unwrap().is_unasked() && is_unasked());
        assert!(book.record(&settle(&answered("test -p leaf", "a+"), "a+"), Path::new(HERE)).unwrap().is_unasked());
        assert!(is_unasked(), "stock Rust has only made sure of it");

        let asked = book.asked(book.ask(ahead.subject(), Path::new(HERE)).unwrap().unwrap()).unwrap();
        assert_eq!((asked.word(), asked.is_unasked(), is_unasked()), (Word::ConfirmedPass, false, false));
        // Somebody began before that and ends now.
        for late in [ahead.clone(), settle(&ahead, "a+")] {
            assert!(!book.record(&late, Path::new(HERE)).unwrap().is_unasked() && !is_unasked());
            assert!(!book.record_anew(&late, Path::new(HERE)).unwrap().is_unasked() && !is_unasked());
        }
        let nowhere = book.asked(answered("test -p other", "a+").unasked()).unwrap();
        assert!(!nowhere.is_unasked() && asked_nothing(&book, "test -p other"), "nothing is written for that");
    }

    fn asked_nothing(book: &Book, command: &str) -> bool {
        asked(book, command, HERE).is_none()
    }

    #[test]
    fn what_was_edited_or_moved_or_cut_is_not_there() {
        let (_dir, book) = book();
        book.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
        let file = entries(&book, "verdicts").remove(0);
        book.record(&Verdict::by_stock(stock("check", "a+"), at(1)), Path::new(HERE)).unwrap();
        let other = entries(&book, "verdicts").into_iter().find(|it| *it != file).unwrap();
        let (good, confirmed) = (fs::read_to_string(&file).unwrap(), fs::read_to_string(&other).unwrap());
        assert_eq!(asked(&book, "test", HERE), Some(Word::ProvisionalPass));
        for bad in [
            &good.replace("provisional", "confirmed"),
            &good.replace("passed", "failed"),
            &confirmed,
            &good[..good.len() - 1],
            &good[1..],
            &good[..40],
            "",
        ] {
            fs::write(&file, bad).unwrap();
            assert_eq!(asked(&book, "test", HERE), None, "{bad}");
        }
        fs::write(&file, good).unwrap();
        assert_eq!(asked(&book, "test", HERE), Some(Word::ProvisionalPass));
    }

    #[test]
    fn a_damaged_entry_is_not_there_whatever_its_seal_says() {
        let (dir, book) = book();
        let verdict = settle(&answered("test", "lib/a+ b= c~"), "E0502@lib.rs:9 lib/a-");
        book.record(&verdict, Path::new(HERE)).unwrap();
        let place = book.place(&about("test")).unwrap();
        let good = fs::read(book.dir.join(&place)).unwrap();
        read_damaged(&[good], move |text| {
            let _ = &dir;
            let write = |bytes: &[u8]| fs::write(book.dir.join(&place), bytes).unwrap();
            write(text);
            assert!(book.read(&place).unwrap().is_none_or(|it| it.verdict == verdict));
            // Somebody who knows the key, or a mistake of ours.
            let body = text.get(blake3::OUT_LEN * 2..).unwrap_or_default();
            write(&[book.seal(&place, body).to_hex().as_bytes(), body].concat());
            let found = book.about(&about("test").snapshot, &about("test").environment).unwrap();
            for verdict in &found {
                let current = verdict.subject().snapshot;
                _ = serde_json::to_string(&crate::message::Message::new(verdict, &current, false, &found)).unwrap();
            }
            _ = book.ask(&about("test"), Path::new(THERE));
            _ = book.alarms(Path::new(THERE)).and_then(|it| book.heard(Path::new(THERE), &it));
        });
    }

    #[test]
    fn the_entry_of_another_book_is_not_ours() {
        let ((_one, ours), (_two, theirs)) = (book(), book());
        ours.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
        theirs.record(&Verdict::by_stock(stock("test", "a+"), at(1)), Path::new(HERE)).unwrap();
        fs::copy(&entries(&theirs, "verdicts")[0], &entries(&ours, "verdicts")[0]).unwrap();
        assert_eq!(asked(&ours, "test", HERE), None);
    }

    #[test]
    fn what_stock_said_stays() {
        let (_dir, book) = book();
        let record = |verdict: &Verdict| book.record(verdict, Path::new(HERE)).unwrap().word();
        assert_eq!(record(&answered("test", "?crashed")), Word::Unanswered);
        assert_eq!(record(&answered("test", "a+")), Word::ProvisionalPass);
        assert_eq!(record(&answered("test", "?crashed")), Word::ProvisionalPass, "something is better than nothing");
        assert_eq!(record(&answered("test", "a-")), Word::ProvisionalFail, "the last one counts");
        assert_eq!(record(&settle(&answered("test", "a-"), "a-")), Word::ConfirmedFail);
        assert_eq!(record(&answered("test", "a+")), Word::ConfirmedFail);
    }

    /// And whoever was told what stock Rust said hears it if that turns out to be wrong.
    #[test]
    fn what_is_written_anew_takes_the_place_of_what_stock_said() {
        let (_dir, book) = book();
        book.record(&settle(&answered("test", "a+"), "a+"), Path::new(THERE)).unwrap();
        let anew = book.record_anew(&answered("test", "a+"), Path::new(HERE)).unwrap();
        assert_eq!(anew.word(), Word::ProvisionalPass);
        assert_eq!(asked(&book, "test", HERE), Some(Word::ProvisionalPass));
        assert_eq!(alarms(&book, THERE), [], "it may still be right");
        assert_eq!(again(&book, "a-", HERE), Word::ConfirmedFail);
        assert_eq!(alarms(&book, THERE), [Word::ConfirmedFail]);
    }

    #[test]
    fn the_last_thing_that_stock_rust_says_is_what_counts() {
        let (_dir, book) = book();
        book.record(&settle(&answered("test", "a+"), "E0502@lib.rs:9"), Path::new(HERE)).unwrap();
        for (words, word) in [("a+", Word::ConfirmedPass), ("a-", Word::ConfirmedFail), ("a+", Word::ConfirmedPass)] {
            assert_eq!(again(&book, words, HERE), word, "a test that changes its mind");
            for unsure in ["a+", "a-", "?crashed"] {
                assert_eq!(book.record(&answered("test", unsure), Path::new(HERE)).unwrap().word(), word, "{unsure}");
            }
            assert_eq!(asked(&book, "test", THERE), Some(word));
        }
    }

    #[test]
    fn asking_the_same_again_only_reads() {
        let (_dir, book) = book();
        let written = || fs::metadata(&entries(&book, "verdicts")[0]).unwrap().ino();
        for verdict in [answered("test", "a+"), Verdict::by_stock(stock("test", "a+"), at(3))] {
            book.record(&verdict, Path::new(HERE)).unwrap();
            asked(&book, "test", THERE);
            let before = written();
            asked(&book, "test", HERE);
            asked(&book, "test", THERE);
            assert_eq!(written(), before, "{}", verdict.word());
        }
    }

    #[test]
    fn a_contradiction_reaches_everybody_who_was_told_otherwise() {
        let (_dir, book) = book();
        let verdict = answered("test", "a+");
        book.record(&verdict, Path::new(HERE)).unwrap();
        assert_eq!(asked(&book, "test", THERE), Some(Word::ProvisionalPass));
        assert_eq!((alarms(&book, HERE), alarms(&book, THERE)), (vec![], vec![]));

        book.record(&settle(&verdict, "E0502@lib.rs:9"), Path::new(HERE)).unwrap();
        assert_eq!(alarms(&book, HERE), [Word::Contradicted]);
        assert_eq!(alarms(&book, HERE), [Word::Contradicted], "until it has been heard");
        book.heard(Path::new(HERE), &book.alarms(Path::new(HERE)).unwrap()).unwrap();
        assert_eq!(alarms(&book, HERE), []);
        assert_eq!(alarms(&book, THERE), [Word::Contradicted], "they are not the same people");
        assert_eq!(alarms(&book, "/work/elsewhere"), [], "they never asked");

        book.heard(Path::new(THERE), &book.alarms(Path::new(THERE)).unwrap()).unwrap();
        book.record(&settle(&verdict, "E0502@lib.rs:9"), Path::new(HERE)).unwrap();
        assert_eq!((alarms(&book, HERE), alarms(&book, THERE)), (vec![], vec![]), "they know already");
    }

    #[test]
    fn asking_is_not_hearing() {
        let (_dir, book) = book();
        let wrong = settle(&book.record(&answered("test", "a+"), Path::new(HERE)).unwrap(), "E0502@lib.rs:9");
        book.record(&wrong, Path::new(HERE)).unwrap();
        assert_eq!(asked(&book, "test", HERE), Some(Word::Contradicted));
        assert_eq!(alarms(&book, HERE), [Word::Contradicted], "who asks may want to run it again, and show nothing");
    }

    #[test]
    fn an_alarm_lasts_for_as_long_as_it_is_true() {
        let (_dir, book) = book();
        book.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
        again(&book, "a-", THERE);
        assert_eq!(alarms(&book, HERE), [Word::ConfirmedFail]);
        again(&book, "a+", THERE);
        assert_eq!(alarms(&book, HERE), [], "it does pass, as they were told");
        again(&book, "a-", THERE);
        assert_eq!(alarms(&book, HERE), [Word::ConfirmedFail], "that is still the only thing that they were told");
    }

    #[test]
    fn a_crash_in_the_middle_loses_no_alarm() {
        let (_dir, book) = book();
        book.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
        let shelf = entries(&book, "verdicts")[0].parent().unwrap().to_owned();
        // The verdict cannot be written, as if the process had died just before.
        let crash = |words| {
            fs::set_permissions(&shelf, fs::Permissions::from_mode(0o500)).unwrap();
            let verdict = Verdict::by_stock(stock("test", words), at(3));
            assert!(book.record(&verdict, Path::new(THERE)).is_err());
            fs::set_permissions(&shelf, fs::Permissions::from_mode(0o700)).unwrap();
        };
        crash("a-");
        assert_eq!(alarms(&book, HERE), [Word::ConfirmedFail]);
        again(&book, "a-", THERE);
        crash("a+");
        assert_eq!(asked(&book, "test", THERE), Some(Word::ConfirmedFail));
        assert_eq!(alarms(&book, HERE), [Word::ConfirmedFail], "it still fails, as far as the book knows");
    }

    #[test]
    fn an_alarm_ends_when_it_is_heard_whatever_happened_to_the_verdict() {
        for is_written_again in [false, true] {
            let (_dir, book) = book();
            let wrong = settle(&book.record(&answered("test", "a+"), Path::new(HERE)).unwrap(), "E0502@lib.rs:9");
            book.record(&wrong, Path::new(HERE)).unwrap();
            fs::write(&entries(&book, "verdicts")[0], "somebody was here").unwrap();
            if is_written_again {
                book.record(&wrong, Path::new(THERE)).unwrap();
            }
            assert_eq!(alarms(&book, HERE), [Word::Contradicted]);
            book.heard(Path::new(HERE), &[wrong]).unwrap();
            assert_eq!(alarms(&book, HERE), [], "written again: {is_written_again}");
        }
    }

    #[test]
    fn hearing_about_a_source_is_not_being_there() {
        let (_dir, book) = book();
        let (first, subject) = (answered("test", "a+"), about("test"));
        book.record(&first, Path::new(THERE)).unwrap();
        // An alarm from before the book lost this page.
        book.heard(Path::new(HERE), &[settle(&first, "E0502@lib.rs:9")]).unwrap();
        book.moved_on(&subject, Path::new(THERE), subject.environment, at(5)).unwrap();
        let known = book.about(&subject.snapshot, &subject.environment).unwrap();
        assert_eq!(known[0].word(), Word::Superseded, "nobody works on it any more");
    }

    #[test]
    fn whoever_was_told_by_stock_rust_can_be_wrong_too() {
        let (_dir, book) = book();
        again(&book, "a+", HERE);
        assert_eq!(asked(&book, "test", THERE), Some(Word::ConfirmedPass));
        again(&book, "a-", "/work/elsewhere");
        assert_eq!((alarms(&book, HERE), alarms(&book, THERE)), (vec![Word::ConfirmedFail], vec![Word::ConfirmedFail]));
        assert_eq!(alarms(&book, "/work/elsewhere"), []);
    }

    #[test]
    fn what_changes_while_somebody_reads_is_another_alarm() {
        let (_dir, book) = book();
        let here = Path::new(HERE);
        let wrong = settle(&book.record(&answered("test", "E0308@lib.rs:3"), here).unwrap(), "a+");
        book.record(&wrong, Path::new(THERE)).unwrap();
        let reading = book.alarms(here).unwrap();
        assert_eq!(reading, [wrong], "there is nothing to fix");
        again(&book, "a-", THERE);
        assert_eq!(alarms(&book, HERE), [], "it does fail, as they were told");
        book.heard(here, &reading).unwrap();
        assert_eq!(alarms(&book, HERE), [Word::ConfirmedFail], "and now they have read that it passes");
        book.heard(here, &book.alarms(here).unwrap()).unwrap();
        assert_eq!(alarms(&book, HERE), []);
    }

    #[test]
    fn everybody_is_judged_by_what_they_were_told() {
        let (_dir, book) = book();
        book.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
        book.record(&answered("test", "a-"), Path::new(THERE)).unwrap();
        book.record(&settle(&answered("test", "a-"), "a-"), Path::new(THERE)).unwrap();
        assert_eq!(alarms(&book, HERE), [Word::ConfirmedFail], "another engine had said that it passes");
        assert_eq!(alarms(&book, THERE), []);

        let (_dir, book) = self::book();
        book.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
        let wrong = book.record(&answered("test", "E0308@lib.rs:3"), Path::new(THERE)).unwrap();
        book.record(&settle(&wrong, "a+"), Path::new(THERE)).unwrap();
        assert_eq!(alarms(&book, THERE), [Word::Contradicted]);
        assert_eq!(alarms(&book, HERE), [], "their engine was right, and it was the other one that was not");
    }

    #[test]
    fn alarms_wait_in_order_and_survive_everything_else() {
        let (_dir, book) = book();
        for (command, when) in [("late", 9), ("early", 5)] {
            let verdict = Verdict::answered(about(command), says("fast", "a+"), at(when));
            book.record(&verdict, Path::new(HERE)).unwrap();
            book.moved_on(&about(command), Path::new(HERE), about("test").environment, at(when)).unwrap();
            book.record(&settle(&verdict, "a+ E0502@lib.rs:9"), Path::new(THERE)).unwrap();
        }
        let commands: Vec<_> =
            book.alarms(Path::new(HERE)).unwrap().iter().map(|it| it.subject().command.to_string()).collect();
        assert_eq!(commands, ["early", "late"]);
    }

    #[test]
    fn it_is_superseded_when_everybody_has_moved_on_and_comes_back_with_them() {
        let (_dir, book) = book();
        let (newer, subject) = (about("test").environment, about("test"));
        let known = || {
            let all = book.about(&subject.snapshot, &subject.environment).unwrap();
            all.iter().find(|it| *it.subject() == subject).unwrap().word()
        };
        book.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
        asked(&book, "test", THERE);
        book.moved_on(&subject, Path::new(HERE), newer, at(5)).unwrap();
        assert_eq!(known(), Word::ProvisionalPass, "somebody is still there");
        book.moved_on(&subject, Path::new(THERE), newer, at(6)).unwrap();
        assert_eq!(known(), Word::Superseded);
        assert_eq!(asked(&book, "test", HERE), Some(Word::ProvisionalPass), "they have undone their change");
        assert_eq!(known(), Word::ProvisionalPass);
        asked(&book, "test", THERE);
        book.moved_on(&subject, Path::new(HERE), newer, at(6)).unwrap();
        asked(&book, "test", HERE);
        book.moved_on(&subject, Path::new(THERE), newer, at(6)).unwrap();
        assert_eq!(known(), Word::ProvisionalPass, "whoever comes back is there again");

        let superseded = answered("check", "a+").superseded(newer, at(6)).unwrap();
        book.record(&superseded, Path::new(HERE)).unwrap();
        assert_eq!(asked(&book, "check", HERE), Some(Word::ProvisionalPass), "whoever wrote it down");

        book.record(&settle(&answered("test", "a+"), "a+"), Path::new(HERE)).unwrap();
        book.moved_on(&subject, Path::new(HERE), newer, at(7)).unwrap();
        assert_eq!(known(), Word::ConfirmedPass, "what is confirmed stays true");
        book.moved_on(&about("never asked"), Path::new(HERE), newer, at(7)).unwrap();
    }

    #[test]
    fn a_newer_book_is_left_alone() {
        let (_dir, book) = book();
        let cover = book.dir.join("book");
        let newer = fs::read_to_string(&cover).unwrap().replace(r#""schema":2"#, r#""schema":3"#);
        for text in [&newer, r#"{"pages":[]}"#] {
            fs::write(&cover, text).unwrap();
            let error = Book::open(&book.dir).err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::Unsupported);
            assert_eq!(fs::read_to_string(&cover).unwrap(), text);
        }
    }

    #[test]
    fn one_whose_cover_is_damaged_starts_again() {
        let (_dir, book) = book();
        book.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
        let cover = book.dir.join("book");
        let good = fs::read(&cover).unwrap();
        let zeros = vec![0; good.len()];
        for bad in [&good[..0], &good[..good.len() / 2], &zeros, b"what is this"] {
            fs::write(&cover, bad).unwrap();
            let [ours, theirs] = [(); 2].map(|()| Book::open(&book.dir).unwrap());
            assert_eq!(asked(&ours, "test", HERE), None, "nobody has the key of what was there");
            ours.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
            assert_eq!(asked(&theirs, "test", HERE), Some(Word::ProvisionalPass));
        }
        assert_eq!(book.forget(at(2)).unwrap(), 5, "and what nobody can read goes when it is old");
    }

    #[test]
    fn nobody_else_can_look_inside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book");
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let book = Book::open(&path).unwrap();
        book.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&path), mode(&path.join("book"))), (0o700, 0o600));
        assert_eq!(mode(&entries(&book, "verdicts")[0]), 0o600);
        let text = fs::read_to_string(&entries(&book, "verdicts")[0]).unwrap();
        assert!(!text.contains("/work"), "worktrees have no names here: {text}");
    }

    #[test]
    fn many_can_open_a_new_one_and_write_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book");
        thread::scope(|scope| {
            for who in 0..8 {
                let path = &path;
                scope.spawn(move || {
                    let (book, worktree) = (Book::open(path).unwrap(), format!("/work/{who}"));
                    for turn in 0..25 {
                        let verdict = answered(&format!("test {turn}"), "a+");
                        book.record(&verdict, Path::new(&worktree)).unwrap();
                        let known = book.ask(verdict.subject(), Path::new(&worktree)).unwrap();
                        assert_eq!(known.unwrap(), verdict);
                    }
                });
            }
        });
        let book = Book::open(&path).unwrap();
        book.record(&settle(&answered("test 7", "a+"), "E0502@lib.rs:9"), Path::new(HERE)).unwrap();
        for who in 0..8 {
            assert_eq!(alarms(&book, &format!("/work/{who}")), [Word::Contradicted], "nobody was lost");
        }
    }

    #[test]
    fn what_a_dead_process_left_behind_does_not_matter() {
        let (_dir, book) = book();
        book.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
        fs::write(book.dir.join("new"), "half an ent").unwrap();
        assert_eq!(book.record(&answered("check", "a+"), Path::new(HERE)).unwrap().word(), Word::ProvisionalPass);
        assert_eq!(asked(&book, "check", HERE), Some(Word::ProvisionalPass));
        assert_eq!(asked(&book, "test", HERE), Some(Word::ProvisionalPass));
    }

    #[test]
    fn old_things_are_forgotten() {
        let (_dir, book) = book();
        let old = answered("old", "a+");
        book.record(&old, Path::new(HERE)).unwrap();
        book.record(&settle(&old, "E0502@lib.rs:9"), Path::new(HERE)).unwrap();
        book.record(&Verdict::answered(about("new"), says("fast", "a+"), at(50)), Path::new(HERE)).unwrap();
        let reading = book.alarms(Path::new(HERE)).unwrap();
        assert_eq!(book.forget(at(2)).unwrap(), 0, "it was settled at that moment");
        assert_eq!(book.forget(at(3)).unwrap(), 2, "the verdict and its alarm");
        book.heard(Path::new(HERE), &reading).unwrap();
        assert_eq!(alarms(&book, HERE), []);
        assert_eq!((asked(&book, "old", HERE), asked(&book, "new", HERE)), (None, Some(Word::ProvisionalPass)));
        assert_eq!(book.forget(at(51)).unwrap(), 1);
        assert!(fs::read_dir(book.dir.join("verdicts")).unwrap().next().is_none(), "no empty directories either");
    }

    #[test]
    fn a_file_of_somebody_else_does_not_stop_forgetting() {
        let (_dir, book) = book();
        book.record(&answered("test", "a+"), Path::new(HERE)).unwrap();
        let theirs = book.dir.join("verdicts/.DS_Store");
        fs::write(&theirs, "of Finder").unwrap();
        assert_eq!(book.forget(at(2)).unwrap(), 1);
        assert_eq!(asked(&book, "test", HERE), None);
        assert!(theirs.exists());
    }
}
