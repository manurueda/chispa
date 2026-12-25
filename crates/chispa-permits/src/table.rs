//! The table that everybody shares: one line of a file for each permit, held or waited for.
//!
//! Nobody has to tidy up after a process that dies. A line counts only while its owner has it locked, and
//! the kernel takes the locks from whoever ends, however it ends.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io;
use std::ops::Range;
use std::os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::claim::{Claim, Id, State};
use crate::{Priority, sys};

/// If the lines ever change, this has to change too, so that nobody reads what it does not understand.
const NAME: &str = "table-1";

/// Bytes in a line, with its end.
const WIDTH: usize = 256;

const BLANK: [u8; WIDTH] = {
    let mut line = [b' '; WIDTH];
    line[WIDTH - 1] = b'\n';
    line
};

/// The byte that is locked to decide. It is far beyond the lines: what is not there can be locked too.
const GATE: Range<u64> = 1 << 62..(1 << 62) + 1;

/// Deciding takes microseconds. If the gate is shut for this long, whoever is inside has been stopped, and
/// it is better to go on without a permit.
const TOO_LONG: Duration = Duration::from_secs(1);

/// The table, opened once for each permit, because a lock belongs to whoever opened the file.
#[derive(Debug)]
pub(crate) struct Table {
    file: Arc<File>,
}

/// While it exists, nobody else decides who starts.
pub(crate) struct Gate(Arc<File>);

/// A line of the table that is ours. It is free again when this goes.
#[derive(Debug)]
pub(crate) struct Line {
    pub(crate) table: Table,
    pub(crate) claim: Claim,
}

/// Locked while its owner is alive.
fn alive(row: usize) -> Range<u64> {
    let start = (row * WIDTH) as u64;
    start..start + 1
}

/// Locked as well while its owner waits, so that whoever goes next can sleep until it does not.
fn waiting(row: usize) -> Range<u64> {
    let start = alive(row).end;
    start..start + 1
}

impl Table {
    pub(crate) fn open(directory: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false).mode(0o600);
        let open = || options.open(directory.join(NAME));
        let file = open().or_else(|error| {
            if error.kind() != io::ErrorKind::NotFound {
                return Err(error);
            }
            DirBuilder::new().recursive(true).mode(0o700).create(directory)?;
            open()
        })?;
        Ok(Self { file: Arc::new(file) })
    }

    /// Waits until nobody else is deciding.
    pub(crate) fn gate(&self) -> io::Result<Gate> {
        self.gate_within(TOO_LONG)
    }

    fn gate_within(&self, limit: Duration) -> io::Result<Gate> {
        self.lock(GATE, limit)?;
        Ok(Gate(self.file.clone()))
    }

    fn lock(&self, bytes: Range<u64>, limit: Duration) -> io::Result<()> {
        let start = Instant::now();
        while !sys::lock_within(&self.file, bytes.clone(), limit.saturating_sub(start.elapsed()))? {
            if start.elapsed() >= limit {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "somebody keeps the table of permits locked"));
            }
        }
        Ok(())
    }

    /// What everybody else holds or waits for. Who has stepped out of the queue is not in it.
    pub(crate) fn claims(&self) -> io::Result<Vec<Claim>> {
        let mut claims = Vec::new();
        for (row, line) in self.read()?.chunks(WIDTH).enumerate() {
            if let Some(claim) = from_text(line, row)
                && sys::is_locked(&self.file, if claim.is_held() { alive(row) } else { waiting(row) })?
            {
                claims.push(claim);
            }
        }
        Ok(claims)
    }

    fn read(&self) -> io::Result<Vec<u8>> {
        let mut text = vec![0; 64 * WIDTH];
        let mut length = 0;
        loop {
            length += self.file.read_at(&mut text[length..], length as u64)?;
            if length < text.len() {
                text.truncate(length);
                return Ok(text);
            }
            text.resize(2 * length, 0);
        }
    }

    /// Writes a claim in a free line, which becomes its row, without trying those that are known to be
    /// taken. Only with the gate shut.
    pub(crate) fn add(self, mut claim: Claim, taken: &[usize]) -> io::Result<Line> {
        for row in (0..).filter(|row| !taken.contains(row)) {
            let end = if claim.is_held() { alive(row).end } else { waiting(row).end };
            if sys::try_lock(&self.file, alive(row).start..end)? {
                claim.id.row = row;
                break;
            }
        }
        let line = Line { table: self, claim };
        line.write(&to_text(&line.claim))?;
        Ok(line)
    }

    /// Sleeps until the claim in this row is not waiting any more, or until time is up.
    pub(crate) fn wait_for(&self, row: usize, limit: Duration) -> io::Result<()> {
        if sys::lock_within(&self.file, waiting(row), limit)? {
            sys::unlock(&self.file, waiting(row))?;
        }
        Ok(())
    }

    /// Something that wakes up when anybody writes in the table.
    pub(crate) fn watch(&self) -> io::Result<sys::Watch> {
        sys::Watch::new(&self.file)
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        // If it failed, closing the file would open the gate all the same.
        let _ = sys::unlock(&self.0, GATE);
    }
}

impl Line {
    /// Back in the queue, in the place that it had.
    pub(crate) fn step_in(&self) -> io::Result<()> {
        // It is ours, but whoever was waiting for us may have it for an instant.
        self.table.lock(waiting(self.claim.id.row), TOO_LONG)
    }

    /// Out of the queue, so that nobody waits for us while we do not wait for anything.
    pub(crate) fn step_out(&self) -> io::Result<()> {
        sys::unlock(&self.table.file, waiting(self.claim.id.row))
    }

    /// From waiting to held. Only with the gate shut.
    pub(crate) fn start(&mut self, threads: Option<u32>) -> io::Result<()> {
        self.claim.start(threads);
        self.write(&to_text(&self.claim))?;
        self.step_out()
    }

    fn write(&self, text: &[u8; WIDTH]) -> io::Result<()> {
        self.table.file.write_all_at(text, alive(self.claim.id.row).start)
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        // First the text, while the line is still ours: afterwards it may be somebody else's. Whoever is
        // next is watching the table, and wakes up now.
        let _ = self.write(&BLANK);
        // Closing the file would do, but not at once if a process that is being started shares it.
        let row = self.claim.id.row;
        let _ = sys::unlock(&self.table.file, alive(row).start..waiting(row).end);
    }
}

/// Fields with a space between them. The name goes last, because it may have more spaces and may be cut.
fn to_text(claim: &Claim) -> [u8; WIDTH] {
    let state = match claim.state {
        State::Waiting => "-".to_owned(),
        State::Held { threads } => threads.to_string(),
    };
    let Claim { name, client, process, cores, bytes, priority, id, within, .. } = claim;
    let (priority, arrived) = (*priority as u8, id.arrived.as_nanos());
    let within = within.map_or("-".to_owned(), |it| it.to_string());
    let name = name.replace(char::is_control, " ");
    let text = format!("{state} {client} {process} {cores} {bytes} {priority} {arrived} {within} {name}");
    let text = &text[..text.floor_char_boundary(WIDTH - 1)];
    let mut line = BLANK;
    line[..text.len()].copy_from_slice(text.as_bytes());
    line
}

fn from_text(line: &[u8], row: usize) -> Option<Claim> {
    let mut fields = str::from_utf8(line).ok()?.trim_end().splitn(9, ' ');
    let state = match fields.next()? {
        "-" => State::Waiting,
        threads => State::Held { threads: threads.parse().ok()? },
    };
    Some(Claim {
        state,
        client: fields.next()?.parse().ok()?,
        process: fields.next()?.parse().ok()?,
        cores: fields.next()?.parse().ok()?,
        bytes: fields.next()?.parse().ok()?,
        priority: Priority::from_number(fields.next()?.parse().ok()?)?,
        id: Id { arrived: Duration::from_nanos(fields.next()?.parse().ok()?), row },
        within: match fields.next()? {
            "-" => None,
            id => Some(id.parse().ok()?),
        },
        name: fields.next().unwrap_or_default().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::thread;
    use std::time::Instant;

    use chispa_vandal::read_damaged;
    use tempfile::TempDir;

    use super::*;
    use crate::policy::{self, Capacity, Pressure};

    fn claim(name: &str) -> Claim {
        Claim {
            name: name.into(),
            client: 71,
            process: 72,
            cores: 3,
            bytes: 5 << 30,
            priority: Priority::Background,
            state: State::Waiting,
            id: Id { arrived: Duration::from_nanos(123_456_789_012_345), row: 0 },
            within: Some(Id { arrived: Duration::from_nanos(98_765), row: 4 }),
        }
    }

    struct Place(TempDir);

    impl Place {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn open(&self) -> Table {
            Table::open(self.0.path()).unwrap()
        }

        fn add(&self, claim: Claim) -> Line {
            self.open().add(claim, &[]).unwrap()
        }

        fn names(&self) -> Vec<String> {
            self.open().claims().unwrap().into_iter().map(|it| it.name).collect()
        }
    }

    /// What is left when a process is killed: the line as it was, and no lock.
    fn kill(line: Line) {
        let Line { table, .. } = &line;
        sys::unlock(&table.file, 0..u64::MAX >> 1).unwrap();
        std::mem::forget(line);
    }

    #[test]
    fn everybody_reads_what_one_writes() {
        let place = Place::new();
        let mut line = place.add(claim("serde derive"));
        assert_eq!(place.open().claims().unwrap(), [claim("serde derive")]);
        assert!(line.table.claims().unwrap().is_empty(), "our own is not one of the others");
        line.start(Some(6)).unwrap();
        assert_eq!(
            place.open().claims().unwrap(),
            [Claim { state: State::Held { threads: 6 }, ..claim("serde derive") }]
        );
        let _second = place.add(Claim { within: None, ..claim("") });
        let expected = Claim { within: None, id: Id { row: 1, ..claim("").id }, ..claim("") };
        assert_eq!(place.open().claims().unwrap()[1], expected);
    }

    #[test]
    fn a_damaged_line_is_not_there_or_is_another_one() {
        let held = Claim { state: State::Held { threads: 6 }, ..claim("serde derive") };
        let alone = Claim { within: None, priority: Priority::Answer, ..claim("") };
        let text = [claim("a"), held, alone].map(|it| to_text(&it)).concat();
        read_damaged(&[text], |text| {
            let read = |(row, line)| from_text(line, row);
            let claims: Vec<_> = text.chunks(WIDTH).enumerate().filter_map(read).collect();
            for me in &claims {
                let machine = Capacity { cores: 4, bytes: 8 << 30 };
                let (others, room) = policy::rivals(me, claims.clone(), machine, |it| it % 2 == 0);
                for pressure in [Pressure::Normal, Pressure::Eased(me.turn()), Pressure::Warning, Pressure::Critical] {
                    policy::may_start(me, &others, room, pressure, me.turn());
                }
                _ = (policy::before(me, &others), policy::threads(me, &others, room));
                // The name may be cut.
                let again = from_text(&to_text(me), me.id.row).unwrap();
                assert_eq!(Claim { name: me.name.clone(), ..again }, *me);
            }
        });
    }

    #[test]
    fn a_line_counts_only_while_its_owner_is_alive() {
        let place = Place::new();
        let (first, second) = (place.add(claim("a")), place.add(claim("b")));
        kill(first);
        assert_eq!(place.names(), ["b"]);
        drop(second);
        assert!(place.names().is_empty());
    }

    /// While a thread of ours starts a process, that process shares all our open files for a moment.
    #[test]
    fn a_line_is_free_at_once_even_if_somebody_shares_the_open_file() {
        let place = Place::new();
        let line = place.add(claim("ours"));
        let shared = line.table.file.try_clone().unwrap();
        drop(line);
        assert!(!sys::is_locked(&place.open().file, 0..WIDTH as u64).unwrap());
        drop(shared);
    }

    #[test]
    fn free_lines_are_used_again() {
        let place = Place::new();
        for _ in 0..20 {
            kill(place.add(claim("killed")));
            drop(place.add(claim("ended")));
        }
        assert_eq!(fs::metadata(place.0.path().join(NAME)).unwrap().len(), WIDTH as u64);
    }

    #[test]
    fn no_name_breaks_the_table() {
        let place = Place::new();
        let _lines =
            [place.add(claim("two\nlines\u{1b}[2J")), place.add(claim(&"ñ".repeat(300))), place.add(claim("last"))];
        let names = place.names();
        assert_eq!((names[0].as_str(), names[2].as_str()), ("two lines [2J", "last"));
        assert!(names[1].len() > 100 && names[1].chars().all(|it| it == 'ñ'), "{}", names[1]);
    }

    #[test]
    fn what_makes_no_sense_is_nobodys_permit() {
        let place = Place::new();
        let table = place.open();
        table.file.write_all_at(&[0xff; WIDTH + 100], 0).unwrap();
        assert!(sys::try_lock(&table.file, 0..1).unwrap());
        assert!(place.names().is_empty());
        let _line = place.add(claim("ours"));
        assert_eq!(place.open().claims().unwrap()[0].id.row, 1, "somebody has the first one, whoever it is");
    }

    #[test]
    fn the_table_grows_as_it_has_to() {
        let place = Place::new();
        let lines: Vec<_> = (0..200).map(|it| place.add(claim(&it.to_string()))).collect();
        assert_eq!(place.names(), (0..200).map(|it| it.to_string()).collect::<Vec<_>>());
        drop(lines);
    }

    #[test]
    fn the_gate_lets_one_in_at_a_time_and_nobody_waits_at_it_for_ever() {
        let place = Place::new();
        let (ours, theirs) = (place.open(), place.open());
        let gate = ours.gate().unwrap();
        assert_eq!(theirs.gate_within(Duration::from_millis(20)).err().unwrap().kind(), io::ErrorKind::TimedOut);
        drop(gate);
        drop(theirs.gate().unwrap());
        drop(ours.gate().unwrap());
    }

    #[test]
    fn who_waits_for_another_wakes_up_when_it_starts() {
        let place = Place::new();
        let mut line = place.add(claim("before us"));
        let table = place.open();
        let (soon, late) = (Duration::from_millis(30), Duration::from_secs(20));
        let start = Instant::now();
        table.wait_for(0, soon).unwrap();
        assert!(start.elapsed() >= soon);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(soon);
                line.start(None).unwrap();
            });
            table.wait_for(0, late).unwrap();
        });
        assert!(start.elapsed() < late / 2);
        assert!(!sys::is_locked(&place.open().file, 1..2).unwrap(), "and leaves the way free");
        assert_eq!(place.names(), ["before us"], "which is still there");
    }

    #[test]
    fn it_makes_its_directory_and_is_nobody_elses_business() {
        let place = Place::new();
        let inner = place.0.path().join("not/there/yet");
        drop(Table::open(&inner).unwrap());
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&inner), mode(&inner.join(NAME))), (0o700, 0o600));
        fs::write(place.0.path().join("file"), "").unwrap();
        assert!(Table::open(&place.0.path().join("file")).is_err());
    }
}
