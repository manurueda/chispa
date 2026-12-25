//! Makes again what an edit has made old, as Cargo had it made.
//!
//! Cargo goes by dates, so it makes everything again that is above an edit. We go by what there is, and that is less:
//!
//! - A library is compiled again if somebody has edited it, or if one that it uses shows something else now.
//! - What is linked is made again if the code of any library in it is another one now. If that is all, somebody can
//!   know how to do it [here](Links), or whoever is in the place of rustc without the compiler.
//!
//! Before anything of a part changes, we forget what we knew of it, and [Cargo finds](Part::clear) that nobody has made
//! it. So whatever happens to us, whoever comes later makes it again.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::io::{self, Read, Seek};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitStatus;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
use std::{fs, thread};

use super::launch::Launch;
use super::links::Links;
use super::part::Part;
use super::reason::Reason;
use super::unit::{Found, Moment, Unit, Units};
use crate::cargo;

/// How rustc ends if it does not accept something.
const REFUSED: i32 = 1;

/// How long there can be no news.
const TICK: Duration = Duration::from_millis(20);

/// What there is to make, and what there is already.
pub(super) struct Work<'a> {
    parts: &'a [Part],
    now: &'a Moment<'a>,
    units: Units,
    /// What may have to be made again. First comes what most of the others wait for, as with Cargo. If not, a program
    /// that nobody waits for would keep a processor from the library that everybody needs.
    pending: BTreeMap<(Reverse<usize>, usize), Pending>,
    /// How many somebody is making.
    running: usize,
    /// Whether there is one that the compiler does not accept.
    is_refused: bool,
    cpu_seconds: f64,
}

struct Pending {
    launch: Launch,
    /// What came out the last time, if somebody ended it.
    before: Option<Unit>,
}

/// All that there is in the end.
pub(super) struct Done {
    pub units: Units,
    /// Whether nothing is missing. If something is, there have been news of what the compiler does not accept.
    pub is_whole: bool,
    pub cpu_seconds: f64,
}

/// What there is to tell while things are made. What the compiler `said` of something it says again while nobody makes
/// it again. What it `printed` came through its standard output, and nobody repeats that.
pub(super) enum News<'a> {
    /// Nobody makes this after all, because what it is made with has come out as before.
    Kept {
        part: &'a Part,
        said: &'a [String],
    },
    Starts(&'a Launch),
    Made {
        part: &'a Part,
        said: &'a [String],
        printed: &'a str,
    },
    /// The compiler does not accept it. `blame` is how Cargo counts what it said, and `are_others` whether somebody has
    /// to end something else first.
    Refused {
        part: &'a Part,
        said: &'a [String],
        blame: &'a str,
        printed: &'a str,
        are_others: bool,
    },
    /// All goes on, so there is time to look after something else.
    Nothing,
}

/// What the compiler says of something that it does not accept.
struct Refusal {
    said: Vec<String>,
    blame: String,
}

/// One that has to be made now.
struct Task<'a> {
    at: usize,
    part: &'a Part,
    launch: Launch,
    /// The name of what it is made with.
    with: String,
}

/// How it went with one.
struct Ended {
    result: Result<Unit, Refusal>,
    printed: String,
    cpu_seconds: f64,
}

/// What whoever makes something tells us, with the place of what they make.
enum Signal {
    /// Others can see it already, and this is what they see.
    Shows(usize, String),
    Ended(usize, Result<Ended, Reason>),
}

impl<'a> Work<'a> {
    /// Finds out what may have to be made: what somebody has edited, and all that is made with it. `before` is what
    /// came out the last time, and `launch` says how to make something, or why only Cargo can. Nothing changes yet.
    pub fn new(
        parts: &'a [Part],
        before: Vec<Option<Found>>,
        now: &'a Moment,
        launch: impl Fn(&Part) -> Result<Launch, Reason>,
    ) -> Result<Self, Reason> {
        let mut above = BTreeMap::new();
        parts.iter().flat_map(|it| it.below.iter().flatten()).for_each(|it| *above.entry(*it).or_insert(0) += 1);
        let (units, pending) = (Units::default(), BTreeMap::new());
        let mut it = Self { parts, now, units, pending, running: 0, is_refused: false, cpu_seconds: 0.0 };
        for (at, (part, before)) in parts.iter().zip(before).enumerate() {
            let with = it.units.with(part);
            let is_good = |it: &Found| with.as_ref().is_some_and(|with| it.is_good(with));
            match before {
                Some(found) if is_good(&found) => it.units.add(at, found.unit),
                before => {
                    let before = before.map(|it| it.unit);
                    let turn = (Reverse(above.get(&at).copied().unwrap_or_default()), at);
                    it.pending.insert(turn, Pending { launch: launch(part)?, before });
                }
            }
        }
        Ok(it)
    }

    /// What nobody has to make again, as far as we know before anything starts, and what the compiler said of it.
    pub fn kept(&self) -> impl Iterator<Item = (&Part, &[String])> {
        self.units.iter().map(|(at, unit)| (&self.parts[at], &*unit.said))
    }

    /// Makes what has to be made, up to so many at the same time. As with Cargo, once the compiler does not accept
    /// something nobody starts with anything else.
    pub fn run(
        mut self,
        jobs: usize,
        links: &dyn Links,
        stop: &AtomicBool,
        tell: &mut dyn FnMut(News),
    ) -> Result<Done, Reason> {
        let (now, (send, signals)) = (self.now, mpsc::channel());
        thread::scope(|scope| {
            loop {
                while !self.is_refused
                    && self.running < jobs
                    && let Some(task) = self.next(tell)
                {
                    tell(News::Starts(&task.launch));
                    let send = send.clone();
                    scope.spawn(move || {
                        let ended = catch_unwind(AssertUnwindSafe(|| task.run(now, links, stop, &send)));
                        let ended = ended.unwrap_or_else(|_| Err(Reason::Failed(task.part.name())));
                        // Nobody listens if another one has failed.
                        _ = send.send(Signal::Ended(task.at, ended));
                    });
                    self.running += 1;
                }
                if self.running == 0 {
                    break Ok(());
                }
                // We have the other end too, so there is always somebody who can say something.
                match listen(&signals, tell)? {
                    Signal::Shows(at, face) => self.units.show(at, face),
                    Signal::Ended(at, ended) => self.ended(at, ended?, tell),
                }
            }
        })?;
        self.done()
    }

    fn ended(&mut self, at: usize, ended: Ended, tell: &mut dyn FnMut(News)) {
        self.running -= 1;
        self.cpu_seconds += ended.cpu_seconds;
        let (part, printed) = (&self.parts[at], &*ended.printed);
        match ended.result {
            Ok(unit) => {
                tell(News::Made { part, said: &unit.said, printed });
                self.units.add(at, unit);
            }
            Err(Refusal { said, blame }) => {
                self.is_refused = true;
                tell(News::Refused { part, said: &said, blame: &blame, printed, are_others: self.running > 0 });
            }
        }
    }

    /// What there is once nobody makes anything any more.
    fn done(self) -> Result<Done, Reason> {
        let done = Done { units: self.units, is_whole: !self.is_refused, cpu_seconds: self.cpu_seconds };
        if self.is_refused {
            return Ok(done);
        }
        // It would be made with something that is not there, or with itself.
        if let Some((_, at)) = self.pending.keys().next() {
            return Err(Reason::Edited(self.parts[*at].name()));
        }
        // Another question can have left another program with the same name.
        match self.parts.iter().find(|it| it.leave_copies().is_err()) {
            Some(part) => Err(Reason::Failed(part.name())),
            None => Ok(done),
        }
    }

    /// Takes one that has to be made, once all that it is made with is there. In the end that can be the same as
    /// before, and then so is what comes out.
    fn next(&mut self, tell: &mut dyn FnMut(News)) -> Option<Task<'a>> {
        loop {
            let with = |at: usize| self.units.with(&self.parts[at]);
            let (turn, with) = self.pending.keys().find_map(|turn| Some((*turn, with(turn.1)?)))?;
            let (at, Pending { launch, before }) = (turn.1, self.pending.remove(&turn)?);
            match before.filter(|it| it.is_good(&with, self.now)) {
                Some(unit) => {
                    tell(News::Kept { part: &self.parts[at], said: &unit.said });
                    self.units.add(at, unit);
                }
                None => return Some(Task { at, part: &self.parts[at], launch, with }),
            }
        }
    }
}

/// Waits for the next signal, and says now and then that there is none yet.
fn listen(signals: &Receiver<Signal>, tell: &mut dyn FnMut(News)) -> Result<Signal, Reason> {
    loop {
        match signals.recv_timeout(TICK) {
            Err(RecvTimeoutError::Timeout) => tell(News::Nothing),
            signal => return signal.map_err(|_| Reason::New),
        }
    }
}

impl Task<'_> {
    fn run(&self, now: &Moment, links: &dyn Links, stop: &AtomicBool, send: &Sender<Signal>) -> Result<Ended, Reason> {
        let failed = || Reason::Failed(self.part.name());
        self.prepare().map_err(|_| failed())?;
        let (mut said, mut shown) = (Vec::new(), None);
        let mut hear = |line: &str| match cargo::ready(line) {
            // The compiler goes on, and whoever only wants to see this one can start.
            Some("metadata") => {
                shown = self.part.face().ok();
                shown.iter().for_each(|it| _ = send.send(Signal::Shows(self.at, it.clone())));
            }
            Some(_) => {}
            None => said.push(line.to_owned()),
        };
        let (status, printed, cpu_seconds) = self.compile(links, stop, &mut hear).map_err(|_| failed())?;
        if !status.success() {
            // If a signal ended it, or if it crashed, it has not said all that it had to say.
            let has_said_it = status.code() == Some(REFUSED);
            let blame = cargo::blame(said.iter().map(String::as_str)).filter(|_| has_said_it).ok_or_else(failed)?;
            return Ok(Ended { result: Err(Refusal { said, blame }), printed, cpu_seconds });
        }
        self.part.leave_copies().map_err(|_| failed())?;
        let unit = Unit::made(self.part, said, self.with.clone(), now)?;
        // What others have been compiled with is not there any more.
        if shown.is_some_and(|it| !unit.shows(&it)) {
            return Err(failed());
        }
        Ok(Ended { result: Ok(unit), printed, cpu_seconds })
    }

    /// Leaves everything as Cargo does before it starts rustc.
    fn prepare(&self) -> io::Result<()> {
        Unit::forget(self.part)?;
        self.part.clear()?;
        // Nobody else does it for the tests that use it. If somebody has just deleted what is above it, that comes
        // back, but rustc starts now and makes it again by itself.
        self.launch.variable("CARGO_TARGET_TMPDIR").map_or(Ok(()), fs::create_dir_all)
    }

    /// Gives how it ended, what it printed and the processor time that it took.
    fn compile(
        &self,
        links: &dyn Links,
        stop: &AtomicBool,
        line: &mut dyn FnMut(&str),
    ) -> io::Result<(ExitStatus, String, f64)> {
        // For a library there is always something to compile.
        if let Some(linked) = self.part.is_linked().then(|| links.link(&self.launch, stop)).flatten() {
            linked.said.lines().for_each(line);
            return Ok((ExitStatus::default(), linked.printed, linked.cpu_seconds));
        }
        let mut output = tempfile::tempfile()?;
        let mut command = self.launch.command();
        command.stdout(output.try_clone()?);
        let ended = chispa_process::run_and_listen(command, stop, line)?;
        let mut printed = Vec::new();
        output.rewind()?;
        output.read_to_end(&mut printed)?;
        Ok((ended.status, String::from_utf8_lossy(&printed).into_owned(), ended.cpu_seconds()))
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::super::apart::testing::apart;
    use super::super::dep_info::testing::written;
    use super::super::files::Files;
    use super::super::links::Linked;
    use super::super::part::testing::{Place, above, tick};
    use super::*;

    /// Shows the first line of its source to others, and has the rest inside.
    const LIBRARY: &str = r#"
        head -1 leaf/src/NAME > HOME/out/libleaf-1.rmeta
        echo '{"$message_type":"artifact","artifact":"/w/libleaf-1.rmeta","emit":"metadata"}' >&2
        echo NAME says something >&2; echo NAME prints something
        cp leaf/src/NAME HOME/out/libleaf-1.rlib"#;
    const PROGRAM: &str = "cat debug/build/leaf/*/out/*.rlib > HOME/out/my_app";

    /// Where somebody makes a library, another one that uses it, and a program with both.
    struct Workshop {
        place: Place,
        parts: Vec<Part>,
        /// How each one is made.
        scripts: [String; 3],
        links: Box<dyn Links>,
    }

    /// Links this program by itself, and says so.
    struct Linker(PathBuf);

    impl Links for Linker {
        fn link(&self, launch: &Launch, _: &AtomicBool) -> Option<Linked> {
            assert!(launch.args[1].to_string_lossy().contains("my_app"), "it is not a program");
            fs::write(&self.0, "linked here").ok()?;
            Some(Linked { said: "a warning\nand a note\n".into(), printed: "hello\n".into(), cpu_seconds: 1000.0 })
        }
    }

    impl Workshop {
        fn new() -> Self {
            let place = Place::new();
            let homes = [1, 2, 3].map(|it| format!("debug/build/leaf/{it}"));
            let [low, high] = [&homes[0], &homes[1]].map(|it| place.library(it));
            let program = place.program(&homes[2], "bin", "my_app", "debug/my-app");
            let list = |home: &str, file: &str, sources: &[&str]| {
                place.write(&format!("{home}/out/{file}"), &written(home, sources));
            };
            list(&homes[0], "leaf-1.d", &["leaf/src/lib.rs", "leaf/src/low"]);
            list(&homes[1], "leaf-1.d", &["leaf/src/lib.rs", "leaf/src/high"]);
            list(&homes[2], "my_app.d", &["leaf/src/lib.rs"]);
            ["low", "high"].iter().for_each(|it| _ = place.write(&format!("leaf/src/{it}"), "shows\ncode\n"));
            let script = |at: usize, script: &str, name| script.replace("HOME", &homes[at]).replace("NAME", name);
            let scripts = [script(0, LIBRARY, "low"), script(1, LIBRARY, "high"), script(2, PROGRAM, "")];
            let parts = vec![above(&[], low), above(&[0], high), above(&[0, 1], program)];
            Self { parts, place, scripts, links: Box::new(()) }
        }

        fn launch(&self, part: &Part) -> Launch {
            let at = self.parts.iter().position(|it| it.home == part.home).unwrap();
            let variables = [("PATH", "/usr/bin:/bin"), ("CARGO_PKG_NAME", "leaf"), ("CARGO_PKG_VERSION", "0.1.0")];
            Launch {
                program: "/bin/sh".into(),
                args: ["-c", &self.scripts[at]].map(Into::into).into(),
                dir: self.place.path(""),
                variables: variables.map(|(name, value)| (name.into(), value.into())).into(),
            }
        }

        /// Gives also the news, each one in a line.
        fn ask(&self, launch: impl Fn(&Part) -> Result<Launch, Reason>) -> Result<(Done, Vec<String>), Reason> {
            tick();
            let files = &Files::read(&self.place.path("leaf"));
            let now = Moment { world: "here".into(), apart: &apart(&[]), files };
            let before = self.parts.iter().map(|it| Found::read(&it.home, &now)).collect();
            let mut heard = Vec::new();
            let at = |home: &Path| home.file_name().unwrap().to_str().unwrap().to_owned();
            let tell = &mut |news: News| {
                heard.push(match news {
                    News::Nothing => {
                        self.place.write("nothing new", "");
                        return;
                    }
                    News::Kept { part, said } => format!("{} is kept: {}", at(&part.home), said.join("|")),
                    News::Starts(launch) => {
                        let part = self.parts.iter().find(|it| self.launch(it) == *launch).unwrap();
                        format!("{} starts", at(&part.home))
                    }
                    News::Made { part, said, printed } => {
                        format!("{} is made: {}|{printed}", at(&part.home), said.join("|"))
                    }
                    News::Refused { part, said, blame, printed, are_others } => {
                        self.place.write("refused", "");
                        let others = if are_others { " while others go on" } else { "" };
                        format!("{} is refused{blame}{others}: {} lines|{printed}", at(&part.home), said.len())
                    }
                });
            };
            let work = Work::new(&self.parts, before, &now, launch)?;
            let done = work.run(2, &*self.links, &AtomicBool::new(false), tell)?;
            Ok((done, heard))
        }

        /// The places of what has to be made again now.
        fn made(&self) -> Result<Vec<usize>, Reason> {
            let (done, news) = self.ask(|it| Ok(self.launch(it)))?;
            assert!(done.is_whole, "{news:?}");
            let place = |it: &String| Some(it.strip_suffix(" starts")?.parse::<usize>().unwrap() - 1);
            Ok(news.iter().filter_map(place).collect())
        }

        fn text(&self, path: &str) -> String {
            fs::read_to_string(self.place.path(path)).unwrap_or_default()
        }
    }

    #[test]
    fn only_what_would_come_out_in_another_way_is_made_again() {
        let it = Workshop::new();
        assert_eq!(it.made(), Ok(vec![0, 1, 2]), "nobody knows anything about these");
        assert_eq!(it.made(), Ok(vec![]));
        for (path, text, made) in [
            ("leaf/src/low", "shows\nother code\n", vec![0, 2]),
            ("leaf/src/low", "shows more\nother code\n", vec![0, 1, 2]),
            ("leaf/src/high", "shows\nother code\n", vec![1, 2]),
            ("leaf/src/lib.rs", "", vec![0, 1, 2]),
        ] {
            it.place.write(path, text);
            assert_eq!(it.made(), Ok(made), "{text:?} in {path}");
            assert_eq!(it.made(), Ok(vec![]));
        }
        assert_eq!(it.text("debug/my-app"), "shows more\nother code\nshows\nother code\n");
    }

    #[test]
    fn a_library_is_used_as_soon_as_others_can_see_it() {
        let mut it = Workshop::new();
        let wait = "for i in $(seq 1000); do [ -e started ] && exit 0; sleep 0.01; done; exit 1";
        it.scripts[0] = format!("{}\n{wait}", it.scripts[0]);
        it.scripts[1] = format!("touch started\n{}", it.scripts[1]);
        assert_eq!(it.made(), Ok(vec![0, 1, 2]));
    }

    #[test]
    fn what_others_wait_for_comes_first() {
        let mut it = Workshop::new();
        it.parts[1].below = Some(vec![]);
        it.parts[2].below = Some(vec![1]);
        assert_eq!(it.made(), Ok(vec![1, 0, 2]), "nobody waits for the first one");
    }

    #[test]
    fn whoever_listens_gets_a_turn_while_something_is_made() {
        let mut it = Workshop::new();
        let wait = "for i in $(seq 1000); do [ -e 'nothing new' ] && exit 0; sleep 0.01; done; exit 1";
        it.scripts[2] = format!("{}\n{wait}", it.scripts[2]);
        assert_eq!(it.made(), Ok(vec![0, 1, 2]));
    }

    #[test]
    fn it_tells_what_it_does() {
        let mut it = Workshop::new();
        let news = |it: &Workshop| it.ask(|part| Ok(it.launch(part))).unwrap().1;
        // Nobody can use the first one before it ends.
        it.scripts[0] = it.scripts[0].lines().filter(|it| !it.contains("artifact")).collect::<Vec<_>>().join("\n");
        let (low, high) = ("low says something|low prints something\n", "high says something|high prints something\n");
        let first = ["1 starts", &format!("1 is made: {low}"), "2 starts", &format!("2 is made: {high}")];
        assert_eq!(news(&it)[..4], first.map(str::to_owned));
        it.place.write("leaf/src/low", "shows\nother code\n");
        let second =
            ["1 starts", &format!("1 is made: {low}"), "2 is kept: high says something", "3 starts", "3 is made: |"];
        assert_eq!(news(&it), second);
    }

    #[test]
    fn a_program_that_somebody_links_here_does_not_start_anybody() {
        let mut it = Workshop::new();
        it.links = Box::new(Linker(it.place.path("debug/build/leaf/3/out/my_app")));
        it.scripts[2] = format!("exit 1; {PROGRAM}");
        let (done, news) = it.ask(|part| Ok(it.launch(part))).unwrap();
        assert_eq!(news.last().unwrap(), "3 is made: a warning|and a note|hello\n");
        assert!(done.is_whole && done.cpu_seconds >= 1000.0);
        assert_eq!(it.text("debug/my-app"), "linked here", "people find it where they look for it");
        assert_eq!(it.made(), Ok(vec![]), "and it is as good as any other");
    }

    #[test]
    fn once_something_is_wrong_nobody_starts_anything_else() {
        let mut it = Workshop::new();
        let mistake = r#"{"$message_type":"diagnostic","level":"error","code":null,"message":"no","spans":[{"file_name":"low","line_start":1,"is_primary":true}]}"#;
        let refuse = format!("echo '{mistake}' >&2; echo hello; exit 1");
        it.scripts[0] = refuse.clone();
        let (done, news) = it.ask(|part| Ok(it.launch(part))).unwrap();
        let blame = " due to 1 previous error";
        assert_eq!(news, ["1 starts".to_owned(), format!("1 is refused{blame}: 1 lines|hello\n")]);
        assert!(!done.is_whole && Unit::read(&it.parts[0].home).is_none());

        // Whoever is in the middle of something ends it, and that is good for the next time.
        let wait = "for i in $(seq 1000); do [ -e refused ] && break; sleep 0.01; done";
        // Only two can do something at the same time, and the third one has nothing to wait for but that.
        it.parts[1].below = Some(vec![]);
        it.parts[2].below = Some(vec![]);
        it.scripts[1] = format!("{wait}\n{}", it.scripts[1]);
        fs::remove_file(it.place.path("refused")).unwrap();
        let (done, news) = it.ask(|part| Ok(it.launch(part))).unwrap();
        assert!(news[2].starts_with(&format!("1 is refused{blame} while others go on")), "{news:?}");
        assert!(news.len() == 4 && news[3].starts_with("2 is made") && !done.is_whole, "{news:?}");
        assert!(Unit::read(&it.parts[1].home).is_some());

        // If it does not say what is wrong, Cargo has to say it.
        for odd in [refuse.replace("exit 1", "exit 101"), refuse.replace("\"error\"", "\"warning\""), "kill $$".into()]
        {
            it.scripts[0] = odd;
            assert_eq!(it.made(), Err(Reason::Failed("`leaf` (lib)".into())));
        }
    }

    #[test]
    fn whoever_comes_after_a_mistake_makes_it_again() {
        let mut it = Workshop::new();
        it.made().unwrap();
        it.scripts[0] = format!("grep -q broken leaf/src/low && exit 1\n{}", it.scripts[0]);
        it.place.write("leaf/src/low", "shows\nbroken\n");
        let failed = Err(Reason::Failed("`leaf` (lib)".into()));
        assert_eq!(it.made(), failed);
        assert_eq!(Unit::read(&it.parts[0].home), None);
        assert_eq!(it.made(), failed, "and it is not forgotten");
        it.place.write("leaf/src/low", "shows\ncode\n");
        assert_eq!(it.made(), Ok(vec![0, 2]));

        // The other library is already being compiled with something that is not there in the end.
        let wait = "for i in $(seq 1000); do [ -e started ] && break; sleep 0.01; done";
        it.scripts[0] = format!("{}\n{wait}\necho else > debug/build/leaf/1/out/libleaf-1.rmeta", it.scripts[0]);
        it.scripts[1] = format!("touch started\n{}", it.scripts[1]);
        it.place.write("leaf/src/low", "shows more\nother code\n");
        assert_eq!(it.made(), failed);
    }

    #[test]
    fn nothing_changes_if_only_cargo_can_make_a_part_of_it() {
        let it = Workshop::new();
        it.made().unwrap();
        it.place.write("leaf/src/low", "shows\nother code\n");
        let program = it.parts[2].home.clone();
        let only_cargo = |part: &Part| match part.home == program {
            true => Err(Reason::Script(part.name())),
            false => Ok(it.launch(part)),
        };
        assert_eq!(it.ask(only_cargo).err(), Some(Reason::Script("`leaf` (bin \"my-app\")".into())));
        assert_eq!(it.text("debug/build/leaf/1/out/libleaf-1.rlib"), "shows\ncode\n");
        assert!(it.parts.iter().all(|it| Unit::read(&it.home).is_some_and(|it| it.touched().is_none())));
    }

    #[test]
    fn the_program_that_people_find_is_the_one_that_was_asked_for() {
        let it = Workshop::new();
        it.made().unwrap();
        let program = it.text("debug/my-app");
        it.place.replace("debug/my-app", "the one of another question");
        assert_eq!(it.made(), Ok(vec![]));
        assert_eq!(it.text("debug/my-app"), program);
    }

    #[test]
    fn what_cannot_be_made_is_for_cargo() {
        let mut it = Workshop::new();
        for below in [vec![1], vec![9]] {
            it.parts[1].below = Some(below);
            assert_eq!(it.made(), Err(Reason::Edited("`leaf` (lib)".into())));
        }
    }
}
