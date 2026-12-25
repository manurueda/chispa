//! What people and programs can ask for, as words on a command line.
//!
//! `check`, `clippy`, `build` and `test` take Cargo's own arguments and pass them on untouched. The few options of
//! ours come before `--`, and Cargo never sees them.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use chispa_engine::Action;

/// What `chispa help` prints.
pub const HELP: &str = "\
Fast Rust answers you can trust.

  chispa test | build | check | clippy [ARGS]
                                       ask, with Cargo's own arguments
      --engine NAME                    who answers first (`chispa engines` lists them)
      --again                          run it even if this source already has an answer
      --quiet, -q                      show the output only if something fails
  chispa status                        what is known about the source as it is now
  chispa wait [--timeout SECONDS]      until that is confirmed or contradicted (with 0 it only says
                                       that a step is finished: it is confirmed now, behind)
  chispa guard [install | remove]      refuse to commit what is not confirmed
  chispa ahead                         say that something was edited, so that the last question is
                                       answered again before you ask it (for a hook of your editor)
  chispa explain                       why this engine, what was compared, what was reused
  chispa engines                       who can answer here, how often each was right, and what it
                                       cost to know that
  chispa engines try NAME              put an engine through the rules that all of them keep
  chispa engines trust NAME            use it again here, after it was wrong
  chispa cache [clear | --no-names]    what the shared cache holds (without names, to send it)
  chispa clean [--days N]              the target directories where nothing was compiled for 7 days,
                                       or whose worktree is gone
      --yes                            delete what is on that list
  chispa review [end]                  the code here is not yours: others get nothing of what it makes
  chispa reserve -- COMMAND            run something heavy when there is room for it
  chispa doctor                        look for problems in this Mac's setup
  chispa update                        get the newest version now (a signed one looks for it once a day)

  --json answers programs, and works with all of them but `reserve`.

A PROVISIONAL answer comes from a fast engine: go on working, do not commit.
A CONFIRMED one has the agreement of the Rust that your project pins.
";

/// One thing to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Answer about the source as it is now.
    Ask(Ask),
    /// Say what is known.
    Status,
    /// Wait until it is confirmed or contradicted, for as long as this.
    Wait(Option<Duration>),
    /// Let a commit through, or not.
    Guard,
    /// See whether somebody has just made a commit that the guard would not have let through.
    Committed,
    /// Put the guard in this repository's hooks, or take it away.
    Hook {
        /// Whether to put it or to take it away.
        install: bool,
    },
    /// Know that something was edited.
    Edited,
    /// Say why things happened as they did.
    Explain,
    /// List the engines.
    Engines,
    /// See whether one of them keeps the rules.
    Try(String),
    /// Use one of them again, after it was wrong.
    Trust(String),
    /// Say what the shared cache holds, or empty it.
    Cache {
        /// Whether to empty it.
        clear: bool,
        /// Whether to say what things are called here.
        names: bool,
    },
    /// List what Cargo has left in target directories that nobody needs any more, or delete it.
    Clean {
        /// For how many days nobody has to have built in one, if the person says it.
        days: Option<u32>,
        /// Whether to delete it.
        yes: bool,
    },
    /// Keep what a worktree makes apart from the others, or stop doing it.
    Review {
        /// Whether to begin or to end.
        begin: bool,
    },
    /// Run a heavy program when there is room.
    Reserve(Vec<OsString>),
    /// Look for problems.
    Doctor,
    /// Get the newest version of ourselves.
    Update,
    /// Print [`HELP`].
    Help,
    /// Print the version.
    Version,
    /// Confirm behind, for one worktree. Only Chispa starts this one and the next two.
    Confirm(PathBuf),
    /// Answer a question again after each edit, before anybody asks.
    Ahead(Ahead),
    /// Take away what nobody needs any more.
    Tidy,
}

/// A question, and how to answer it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// What to do.
    pub action: Action,
    /// For Cargo.
    pub args: Vec<OsString>,
    /// Who has to answer, if the person chose.
    pub engine: Option<String>,
    /// Whether to run it even if the answer is known.
    pub again: bool,
    /// Whether to show the output only if something fails. Cargo must not know: with less output, we could
    /// not read the names of the tests.
    pub quiet: bool,
    /// Whether they want colors, if the person chose. Cargo must not know this either, because they would hide the
    /// lines that we have to recognise.
    pub color: Option<bool>,
}

/// A question that somebody has asked, and will ask again when they have edited something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ahead {
    /// What they asked.
    pub question: Ask,
    /// Whether they want colors.
    pub color: bool,
    /// The [name](crate::answers::name) of what they asked.
    pub asked: String,
    /// The last edit that they had made.
    pub edit: String,
}

/// Reads a command line, without the name of the program. Says too whether to answer in JSON.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<(Request, bool), String> {
    let mut words = Words::new(args);
    // What follows `reserve` is the command line of somebody else, options included.
    if words.ours.first().is_some_and(|it| it == "reserve") {
        return words.reserve().map(|request| (request, false));
    }
    let json = words.flag("--json");
    if words.flag("--help") | words.flag("-h") {
        return Ok((Request::Help, json));
    }
    let request = match words.next().as_deref() {
        None | Some("help") => Request::Help,
        Some("--version" | "-V") => Request::Version,
        Some("check") => words.ask(Action::Check)?,
        Some("clippy") => words.ask(Action::Clippy)?,
        Some("build") => words.ask(Action::Build)?,
        Some("test") => words.ask(Action::Test)?,
        Some("status") => Request::Status,
        Some("wait") => Request::Wait(words.value("--timeout")?.map(|it| seconds(&it)).transpose()?),
        Some("guard") => match words.next().as_deref() {
            None => Request::Guard,
            Some("install") => Request::Hook { install: true },
            Some("remove") => Request::Hook { install: false },
            Some(other) => return Err(format!("`chispa guard` can `install` or `remove`, not `{other}`")),
        },
        Some("ahead") => Request::Edited,
        Some("explain") => Request::Explain,
        Some("engines") => match words.next().as_deref() {
            None => Request::Engines,
            Some("try") => Request::Try(words.next().ok_or("which engine?")?),
            Some("trust") => Request::Trust(words.next().ok_or("which engine?")?),
            Some(other) => return Err(format!("`chispa engines` can `try` or `trust` one, not `{other}`")),
        },
        Some("cache") => match words.next().as_deref() {
            None => Request::Cache { clear: false, names: true },
            Some("--no-names") => Request::Cache { clear: false, names: false },
            Some("clear") => Request::Cache { clear: true, names: true },
            Some(other) => return Err(format!("`chispa cache` can `clear`, not `{other}`")),
        },
        Some("clean") => {
            let days = words.value("--days")?.map(|it| days(&it)).transpose()?;
            Request::Clean { days, yes: words.flag("--yes") }
        }
        Some("review") => match words.next().as_deref() {
            None => Request::Review { begin: true },
            Some("end") => Request::Review { begin: false },
            Some(other) => return Err(format!("`chispa review` can `end`, not `{other}`")),
        },
        Some("doctor") => Request::Doctor,
        Some("update") => Request::Update,
        Some("_committed") => Request::Committed,
        Some("_confirm") => Request::Confirm(words.next().ok_or("which worktree?")?.into()),
        Some(chispa_cache::TIDY) => Request::Tidy,
        // The rest is what the person wrote, as they wrote it.
        Some("_ahead") => {
            let mut word = || words.next().ok_or("which question?");
            let (color, asked, edit) = (word()? == "color", word()?, word()?);
            let Request::Ask(question) = parse(words.ours.drain(..).chain(words.theirs.drain(..)))?.0 else {
                return Err("only a question can be answered ahead".into());
            };
            Request::Ahead(Ahead { question: Ask { again: false, ..question }, color, asked, edit })
        }
        Some(other) => return Err(format!("there is no `chispa {other}`. `chispa help` lists what there is")),
    };
    match words.next() {
        Some(extra) => Err(format!("`{extra}` means nothing here. `chispa help` says what does")),
        None => Ok((request, json)),
    }
}

/// The words of a command line that nobody has read yet.
struct Words {
    /// Before the first `--`. Only here can there be options of ours.
    ours: Vec<OsString>,
    /// From the first `--` on, itself included.
    theirs: Vec<OsString>,
}

impl Words {
    fn new(args: impl IntoIterator<Item = OsString>) -> Self {
        let mut ours: Vec<_> = args.into_iter().collect();
        let dashes = ours.iter().position(|it| it == "--").unwrap_or(ours.len());
        let theirs = ours.split_off(dashes);
        Self { ours, theirs }
    }

    fn next(&mut self) -> Option<String> {
        (!self.ours.is_empty()).then(|| self.ours.remove(0).to_string_lossy().into_owned())
    }

    /// Whether this option is there. It is not there any more.
    fn flag(&mut self, name: &str) -> bool {
        let before = self.ours.len();
        self.ours.retain(|it| it != name);
        self.ours.len() < before
    }

    /// What comes after this option, as `--name value` or `--name=value`.
    fn value(&mut self, name: &str) -> Result<Option<String>, String> {
        let is_it = |it: &OsString| it.to_str().is_some_and(|it| it.split('=').next() == Some(name));
        let Some(at) = self.ours.iter().position(is_it) else { return Ok(None) };
        let word = self.ours.remove(at).to_string_lossy().into_owned();
        match word.split_once('=') {
            Some((_, value)) => Ok(Some(value.into())),
            None if at < self.ours.len() => Ok(Some(self.ours.remove(at).to_string_lossy().into_owned())),
            None => Err(format!("`{name}` needs something after it")),
        }
    }

    fn ask(&mut self, action: Action) -> Result<Request, String> {
        let engine = self.value("--engine")?;
        let again = self.flag("--again");
        let quiet = self.flag("--quiet") | self.flag("-q");
        let color = match self.value("--color")?.as_deref() {
            None | Some("auto") => None,
            Some("always") => Some(true),
            Some("never") => Some(false),
            Some(other) => return Err(format!("`--color` can be `auto`, `always` or `never`, not `{other}`")),
        };
        for ours in ["--message-format", "--target-dir"] {
            if self.value(ours) != Ok(None) {
                return Err(format!("chispa chooses `{ours}` itself, to be able to read and to compare the answers"));
            }
        }
        let args = self.ours.drain(..).chain(self.theirs.drain(..)).collect();
        Ok(Request::Ask(Ask { action, args, engine, again, quiet, color }))
    }

    fn reserve(mut self) -> Result<Request, String> {
        self.ours.remove(0);
        // Only the first `--` is ours, and only if nothing came before it.
        let command = if self.ours.is_empty() {
            self.theirs.into_iter().skip(1).collect()
        } else {
            self.ours.into_iter().chain(self.theirs).collect::<Vec<_>>()
        };
        if command.is_empty() {
            Err("`chispa reserve` needs a command to run".into())
        } else {
            Ok(Request::Reserve(command))
        }
    }
}

fn days(text: &str) -> Result<u32, String> {
    text.parse().map_err(|_| format!("`{text}` is not a number of days"))
}

fn seconds(text: &str) -> Result<Duration, String> {
    let number = text.parse().map_err(|_| format!("`{text}` is not a number of seconds"))?;
    Duration::try_from_secs_f64(number).map_err(|_| format!("nobody can wait `{text}` seconds"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<(Request, bool), String> {
        parse(line.split_whitespace().map(Into::into))
    }

    fn ask(action: Action, args: &str) -> Ask {
        Ask {
            action,
            args: args.split_whitespace().map(Into::into).collect(),
            engine: None,
            again: false,
            quiet: false,
            color: None,
        }
    }

    #[test]
    fn what_is_for_cargo_is_left_alone() {
        assert_eq!(read("test"), Ok((Request::Ask(ask(Action::Test, "")), false)));
        let line = "test -p leaf --features a,b parser -- --nocapture --json --engine x";
        assert_eq!(read(line), Ok((Request::Ask(ask(Action::Test, line.strip_prefix("test ").unwrap())), false)));
        assert_eq!(read("check --release").unwrap().0, Request::Ask(ask(Action::Check, "--release")));
        assert_eq!(read("build").unwrap().0, Request::Ask(ask(Action::Build, "")));
        let strict = Request::Ask(ask(Action::Clippy, "--all-targets -- -D warnings"));
        assert_eq!(read("clippy --all-targets -- -D warnings").unwrap().0, strict);
    }

    #[test]
    fn our_own_options_may_be_anywhere_before_the_dashes() {
        let expected = Ask { engine: Some("ohm".into()), again: true, quiet: true, ..ask(Action::Test, "-p leaf") };
        for line in ["test -q --json --engine ohm --again -p leaf", "test -p leaf --engine=ohm --json --again --quiet"]
        {
            assert_eq!(read(line), Ok((Request::Ask(expected.clone()), true)), "{line}");
        }
        assert!(read("test --engine").unwrap_err().contains("--engine"));
        for (line, color) in [("--color always -p leaf", Some(true)), ("-p leaf --color=never", Some(false))] {
            let expected = Ask { color, ..ask(Action::Test, "-p leaf") };
            assert_eq!(read(&format!("test {line}")).unwrap().0, Request::Ask(expected));
        }
        assert_eq!(read("test --color auto").unwrap().0, Request::Ask(ask(Action::Test, "")));
        assert!(read("test --color red").unwrap_err().contains("red"));
    }

    #[test]
    fn options_that_would_change_what_we_read_are_refused() {
        for line in ["test --message-format=short", "check --message-format json", "build --target-dir x"] {
            assert!(read(line).unwrap_err().contains("chispa"), "{line}");
        }
        assert!(read("test -- --message-format").is_ok(), "after the dashes it is for the tests");
    }

    #[test]
    fn everything_else() {
        assert_eq!(read("status --json"), Ok((Request::Status, true)));
        assert_eq!(read("wait"), Ok((Request::Wait(None), false)));
        assert_eq!(read("wait --timeout 1.5").unwrap().0, Request::Wait(Some(Duration::from_millis(1500))));
        assert_eq!(read("ahead").unwrap().0, Request::Edited);
        assert_eq!(read("guard").unwrap().0, Request::Guard);
        assert_eq!(read("guard install").unwrap().0, Request::Hook { install: true });
        assert_eq!(read("guard remove").unwrap().0, Request::Hook { install: false });
        assert_eq!(read("engines").unwrap().0, Request::Engines);
        assert_eq!(read("engines try grace").unwrap().0, Request::Try("grace".into()));
        assert_eq!(read("engines trust grace").unwrap().0, Request::Trust("grace".into()));
        assert_eq!(read("cache").unwrap().0, Request::Cache { clear: false, names: true });
        assert_eq!(read("cache --json --no-names"), Ok((Request::Cache { clear: false, names: false }, true)));
        assert_eq!(read("cache clear").unwrap().0, Request::Cache { clear: true, names: true });
        assert_eq!(read("clean").unwrap().0, Request::Clean { days: None, yes: false });
        assert_eq!(read("clean --yes --days 30").unwrap().0, Request::Clean { days: Some(30), yes: true });
        assert_eq!(read("review").unwrap().0, Request::Review { begin: true });
        assert_eq!(read("review end").unwrap().0, Request::Review { begin: false });
        assert_eq!(
            read("reserve -- make -j 4").unwrap().0,
            Request::Reserve(vec!["make".into(), "-j".into(), "4".into()])
        );
        assert_eq!(read("reserve make").unwrap().0, Request::Reserve(vec!["make".into()]));
        for help in ["", "help", "--help", "-h", "test --help"] {
            assert_eq!(read(help).unwrap().0, Request::Help, "{help}");
        }
        assert_eq!(read("--version").unwrap().0, Request::Version);
        assert_eq!(read(chispa_cache::TIDY).unwrap().0, Request::Tidy);
    }

    #[test]
    fn what_is_answered_ahead_is_what_the_person_wrote() {
        let line = "test --json -p leaf --again --engine=x -- --nocapture --again";
        let Request::Ask(theirs) = read(line).unwrap().0 else { panic!("it is a question") };
        for (word, color) in [("color", true), ("plain", false)] {
            let ours = read(&format!("_ahead {word} name edit {line}")).unwrap().0;
            let question = Ask { again: false, ..theirs.clone() };
            let (asked, edit) = ("name".into(), "edit".into());
            assert_eq!(ours, Request::Ahead(Ahead { question, color, asked, edit }));
        }
        assert!(read("_ahead plain name edit status").is_err());
    }

    #[test]
    fn a_mistake_is_explained_and_never_guessed() {
        assert!(read("tset").unwrap_err().contains("tset"));
        assert!(read("status now").unwrap_err().contains("now"));
        assert!(read("wait --timeout soon").unwrap_err().contains("soon"));
        assert!(read("wait --timeout -1").unwrap_err().contains("-1"));
        assert!(read("clean --days soon").unwrap_err().contains("soon"));
        assert!(read("clean --days -1").unwrap_err().contains("-1"));
        assert!(read("clean -p leaf --yes").unwrap_err().contains("-p"), "it is not `cargo clean`");
        assert!(read("reserve").unwrap_err().contains("command"));
        assert!(read("engines try").unwrap_err().contains("which"));
        assert!(read("guard maybe").unwrap_err().contains("maybe"));
        assert!(read("cache clear --no-names").unwrap_err().contains("--no-names"));
        assert!(read("review leaf").unwrap_err().contains("leaf"));
    }

    #[test]
    fn the_help_mentions_every_command() {
        let all = "status wait guard ahead explain engines cache clean review reserve doctor update";
        assert!(HELP.contains("chispa test | build | check | clippy "));
        for word in all.split(' ') {
            assert!(HELP.contains(&format!("\n  chispa {word} ")), "{word}");
        }
    }
}
