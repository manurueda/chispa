//! Newer versions of Chispa itself.
//!
//! Whoever confirms looks for one, once a day and when there is nothing else to do. `chispa update` does it now. How it
//! is fetched, and how we know who made it, is the business of `chispa-update`. Here is when, and who hears of it.

use std::fmt;
use std::fs::{self, DirBuilder, File};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use chispa_cache::OFF;
use chispa_update::{Found, NotOurs, Program, Releases, Version};
use serde::{Deserialize, Serialize};

use crate::cleaning::{DAY, is_time};
use crate::home::Home;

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
            Found::NotForUs(release, NotOurs::Built) => {
                (Some(release), false, Some("Somebody has built this one, so it does not replace itself."))
            }
            Found::NotForUs(release, NotOurs::Folder) => {
                (Some(release), false, Some("Somebody else looks after the folder where this one is."))
            }
        };
        let (newest, page) = release.map(|it| (it.version.to_string(), it.page)).unzip();
        Self { schema: 1, version: OURS, newest, installed, page, why }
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

/// Looks for a newer version now, because somebody asks. They may have no home yet.
pub fn update(home: &Home) -> Result<Update, String> {
    alone(home, &ours(&file()?)).map(Update::from)
}

/// The same behind, once a day. Only a program that its author has signed can be replaced, so for any other nobody is
/// asked anything.
pub fn look(home: &Home) -> Result<(), String> {
    let is_off = std::env::var(VARIABLE).is_ok_and(|it| OFF.contains(&&*it)) || std::env::var_os(SERVER).is_some();
    if is_off || !is_time(home, "updated", DAY)? {
        return Ok(());
    }
    let file = file()?;
    let program = ours(&file);
    if !program.is_signed() {
        return Ok(());
    }
    let Found::Installed(release) = alone(home, &program)? else { return Ok(()) };
    leave(home, &Note { from: OURS.into(), to: release.version.to_string(), page: release.page })
}

/// What to say to whoever has got this version while they did something else. Only the first one hears it.
pub fn news(home: &Home) -> Option<String> {
    let file = note(home);
    let Note { from, to, page } = serde_json::from_slice(&fs::read(&file).ok()?).ok()?;
    // Somebody can have another copy of us, which stays as it was.
    if to != OURS {
        return None;
    }
    fs::remove_file(file).ok()?;
    Some(format!("chispa: this is chispa {to} now, and it was {from}. What is new: {page}"))
}

fn leave(home: &Home, what: &Note) -> Result<(), String> {
    let text = serde_json::to_vec(what).map_err(|error| error.to_string())?;
    fs::write(note(home), text).map_err(|error| error.to_string())
}

fn note(home: &Home) -> PathBuf {
    home.state.join("new-version")
}

/// Whoever comes while somebody else is doing it does not wait.
fn alone(home: &Home, program: &Program<'_>) -> Result<Found, String> {
    let lock = || {
        DirBuilder::new().recursive(true).mode(0o700).create(&home.state)?;
        File::create(home.state.join("updating"))
    };
    let lock = lock().map_err(|error| format!("{}: {error}", home.state.display()))?;
    lock.try_lock().map_err(|_| "somebody is looking for a newer version right now")?;
    program.update()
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
    }

    #[test]
    fn a_program_hears_the_same() {
        let json = |found: Found| serde_json::to_value(Update::from(found)).unwrap();
        assert_eq!(json(Found::Nothing), serde_json::json!({ "schema": 1, "version": OURS, "installed": false }));
        let found = json(Found::NotForUs(release(), NotOurs::Folder));
        assert_eq!((&found["newest"], &found["installed"]), (&"9.10.11".into(), &false.into()));
        assert_eq!(found["why"], "Somebody else looks after the folder where this one is.");
    }

    #[test]
    fn two_never_do_it_at_the_same_time() {
        let (_dir, home) = home();
        let other = File::create(home.state.join("updating")).unwrap();
        other.lock().unwrap();
        assert_eq!(update(&home).unwrap_err(), "somebody is looking for a newer version right now");
    }

    /// This one is built here, so nobody goes to the network for it.
    #[test]
    fn a_program_that_we_have_built_asks_nobody() {
        let (_dir, home) = home();
        look(&home).unwrap();
        assert!(!home.state.join("updating").exists());
    }
}
