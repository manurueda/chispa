//! Newer versions of Chispa itself.
//!
//! Whoever confirms looks for one, once a day and when there is nothing else to do. `chispa update` does it now. How it
//! is fetched, and how we know who made it, is the business of `chispa-update`. Here is when, and who hears of it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{fmt, fs};

use chispa_cache::OFF;
use chispa_update::{Found, NotOurs, Program, Releases, Version};
use serde::{Deserialize, Serialize};

use crate::cleaning::{DAY, is_time};
use crate::home::Home;
use crate::notes;
use crate::voice::text;

/// With `off`, nobody looks for newer versions while nobody asks.
const VARIABLE: &str = "CHISPA_UPDATE";

/// Servers that build for everybody set this one, and what they do has to be the same tomorrow.
const SERVER: &str = "CI";

/// The version that this is.
const OURS: &str = env!("CARGO_PKG_VERSION");

/// Where the newer ones are.
const PAGE: &str = env!("CARGO_PKG_REPOSITORY");

/// What there was when somebody looked for a newer version.
#[derive(Debug, Serialize)]
pub struct Update {
    schema: u32,
    /// The one that has answered.
    version: &'static str,
    /// The newest one, if that is another one.
    #[serde(skip_serializing_if = "Option::is_none")]
    newest: Option<String>,
    /// Whether that one is here now.
    installed: bool,
    /// Where it says what is new.
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<String>,
    /// Why we have not put it here.
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<&'static str>,
}

impl Update {
    /// Whether the newest version is here.
    pub fn is_done(&self) -> bool {
        self.newest.is_none() || self.installed
    }
}

impl From<Found> for Update {
    fn from(found: Found) -> Self {
        let (release, installed, why) = match found {
            Found::Nothing => (None, false, None),
            Found::Installed(release) => (Some(release), true, None),
            Found::NotForUs(release, why) => (Some(release), false, Some(explain(why))),
        };
        let (newest, page) = release.map(|it| (it.version.to_string(), it.page)).unzip();
        Self { schema: 1, version: OURS, newest, installed, page, why }
    }
}

/// Why it is not for us, and for whom it is.
fn explain(why: NotOurs) -> &'static str {
    match why {
        NotOurs::Built => "Somebody has built this one, so it does not replace itself.",
        NotOurs::Managed => {
            "Whatever has installed this one has to bring the next one: `brew upgrade chispa`, if it was Homebrew."
        }
        NotOurs::Closed => "We cannot write in the folder of this one. `sudo chispa update` can.",
    }
}

impl fmt::Display for Update {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { version, newest: Some(newest), page: Some(page), .. } = self else {
            return write!(f, "chispa {} is the newest one.", self.version);
        };
        match self.why {
            None => write!(f, "chispa {newest} is here now. It was {version}.")?,
            Some(why) => write!(f, "There is chispa {newest}, and this is {version}. {why}")?,
        }
        write!(f, "\nWhat is new: {page}")
    }
}

/// What whoever uses a new version for the first time has to hear.
#[derive(Serialize, Deserialize)]
struct Note {
    from: String,
    to: String,
    page: String,
}

/// Looks for a newer version now, because somebody asks. It leaves nothing in their home, which could be of somebody
/// else: whoever does this with `sudo` still has the same one.
pub fn update() -> Result<Update, String> {
    ours(&file()?).update().map(Update::from)
}

/// The same behind, once a day, unless a variable says that somebody does not want it.
pub fn look(home: &Home, variable: impl Fn(&str) -> Option<OsString>) -> Result<(), String> {
    let is_off = variable(VARIABLE).is_some_and(|it| OFF.iter().any(|off| it == *off)) || variable(SERVER).is_some();
    if is_off { Ok(()) } else { look_for(home, &ours(&file()?)) }
}

/// If a program is not for us to replace, nobody is asked anything.
fn look_for(home: &Home, program: &Program<'_>) -> Result<(), String> {
    if !is_time(home, "updated", DAY)? || program.not_ours()?.is_some() {
        return Ok(());
    }
    let Found::Installed(release) = program.update()? else { return Ok(()) };
    leave(home, &Note { from: OURS.into(), to: release.version.to_string(), page: release.page })
}

/// What to say to whoever has got this version while they did something else. Only the first one hears it.
pub fn news(home: &Home) -> Option<String> {
    let file = note(home);
    let Note { from, to, page } = notes::read(&file)?;
    // Somebody can have another copy of us, which stays as it was.
    if to != OURS {
        return None;
    }
    fs::remove_file(file).ok()?;
    Some(format!("chispa: this is chispa {to} now, and it was {from}. What is new: {page}"))
}

fn leave(home: &Home, what: &Note) -> Result<(), String> {
    notes::write(&note(home), what).map_err(text)
}

fn note(home: &Home) -> PathBuf {
    home.state.join("new-version")
}

/// This program, where it is and not where a link to it is.
fn file() -> Result<PathBuf, String> {
    std::env::current_exe().and_then(fs::canonicalize).map_err(|error| format!("which program are we? {error}"))
}

fn ours(file: &Path) -> Program<'_> {
    // Cargo reads it too, and it has three numbers.
    let version = Version::read(OURS).expect("our version is a version");
    Program { file, name: "chispa", version, releases: Releases::of(PAGE) }
}

#[cfg(test)]
mod tests {
    use chispa_update::Release;

    use super::*;

    fn home() -> (tempfile::TempDir, Home) {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().join("state"), dir.path().join("cache"));
        fs::create_dir(&home.state).unwrap();
        (dir, home)
    }

    fn release() -> Release {
        Release { version: Version::read("9.10.11").unwrap(), page: "https://example.org/9".into() }
    }

    #[test]
    fn who_uses_a_new_version_first_hears_it_and_nobody_else() {
        let (_dir, home) = home();
        assert_eq!(news(&home), None);
        let note = |to: &str| Note { from: "0.0.1".into(), to: to.into(), page: "https://example.org/9".into() };
        leave(&home, &note(OURS)).unwrap();
        let line = format!("chispa: this is chispa {OURS} now, and it was 0.0.1. What is new: https://example.org/9");
        assert_eq!(news(&home), Some(line));
        assert_eq!(news(&home), None);
        // It is for another copy of us, which has been replaced.
        leave(&home, &note("9.10.11")).unwrap();
        assert_eq!(news(&home), None);
        assert!(home.state.join("new-version").exists());
        fs::write(home.state.join("new-version"), "damaged").unwrap();
        assert_eq!(news(&home), None);
    }

    /// Whether somebody looks when these variables are there.
    fn looks(variables: &[(&str, &str)]) -> bool {
        let (_dir, home) = home();
        look(&home, |name| variables.iter().find(|it| it.0 == name).map(|it| it.1.into())).unwrap();
        home.state.join("updated").exists()
    }

    #[test]
    fn nobody_looks_where_somebody_does_not_want_it() {
        assert!(looks(&[]) && looks(&[("CHISPA_UPDATE", "on")]));
        for no in [("CHISPA_UPDATE", "off"), ("CHISPA_UPDATE", "0"), ("CI", "true"), ("CI", "")] {
            assert!(!looks(&[no]), "{no:?}");
        }
    }

    #[test]
    fn a_program_that_we_have_built_asks_nobody() {
        let ((_dir, home), file) = (home(), file().unwrap());
        // Nobody listens there, so whoever asks gets an error.
        let program = Program { releases: Releases::of("https://127.0.0.1:1"), ..ours(&file) };
        assert!(program.update().unwrap_err().starts_with("GitHub does not answer: "));
        assert_eq!(look_for(&home, &program), Ok(()));
        assert!(home.state.join("updated").exists(), "it was time to look");
    }

    #[test]
    fn it_says_what_is_here_and_what_there_is() {
        let says = |found: Found| (Update::from(found.clone()).to_string(), Update::from(found).is_done());
        assert_eq!(says(Found::Nothing), (format!("chispa {OURS} is the newest one."), true));
        let page = "\nWhat is new: https://example.org/9";
        let installed = format!("chispa 9.10.11 is here now. It was {OURS}.{page}");
        assert_eq!(says(Found::Installed(release())), (installed, true));
        let built = format!(
            "There is chispa 9.10.11, and this is {OURS}. Somebody has built this one, so it does not replace itself.{page}"
        );
        assert_eq!(says(Found::NotForUs(release(), NotOurs::Built)), (built, false));
        for (why, way_out) in [(NotOurs::Managed, "`brew upgrade chispa`"), (NotOurs::Closed, "`sudo chispa update`")] {
            let (text, is_done) = says(Found::NotForUs(release(), why));
            assert!(text.contains(way_out) && !is_done, "{text}");
        }
    }

    #[test]
    fn a_program_hears_the_same() {
        let json = |found: Found| serde_json::to_value(Update::from(found)).unwrap();
        assert_eq!(json(Found::Nothing), serde_json::json!({ "schema": 1, "version": OURS, "installed": false }));
        let found = json(Found::NotForUs(release(), NotOurs::Closed));
        assert_eq!((&found["newest"], &found["installed"]), (&"9.10.11".into(), &false.into()));
        assert_eq!(found["why"], "We cannot write in the folder of this one. `sudo chispa update` can.");
    }
}
