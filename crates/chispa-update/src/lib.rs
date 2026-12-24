//! Keeps a program up to date: it looks for a newer version on its own page on GitHub, gets it, and takes only one that
//! the author of this one has signed.
//!
//! macOS writes into every signed program what its next version has to be like, and that is what we ask of what comes. So
//! whoever takes over the page on GitHub, or the network, can keep somebody from getting a newer version, and nothing
//! more. A program that nobody has signed, as those that people build, does not tell its author from anybody else. It is
//! never replaced.
//!
//! What comes does not run before that is known. Then it has to say itself that it is the version that we wanted.
//! Otherwise somebody could give us an old one, with its old mistakes, as if it were new.

#![forbid(unsafe_code)]

mod dardo;
mod github;
mod release;
mod tool;

use std::fs::{self, File};
use std::path::Path;
use std::process::Command;

use dardo::Signer;
pub use dardo::Version;
use github::{Curl, Web};
pub use release::{Release, Releases};
use tool::run;

const CODESIGN: &str = "/usr/bin/codesign";

/// What a newer version is called while it is not in its place.
const NEW: &str = "new";

/// A program that can be replaced by its next version.
#[derive(Debug, Clone)]
pub struct Program<'a> {
    /// Where it is, and not where a link to it is.
    pub file: &'a Path,
    /// What it says before its version if somebody asks for that.
    pub name: &'a str,
    /// The version that it is now.
    pub version: Version,
    /// Where the newer ones are.
    pub releases: Releases,
}

/// What there was when we looked for a newer version.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    /// Nothing newer.
    Nothing,
    /// This one, and it has taken the place of the program. Whoever runs already goes on as it was.
    Installed(Release),
    /// This one, but it is not for us to put it there.
    NotForUs(Release, NotOurs),
}

/// Why we leave a program as it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NotOurs {
    /// Nobody has signed it, so whoever has it has built it.
    Built,
    /// Somebody else looks after the folder where it is.
    Folder,
}

impl Program<'_> {
    /// Whether an author has signed it. If not, it is no use to look for a newer version while nobody asks.
    pub fn is_signed(&self) -> bool {
        self.signer().is_some()
    }

    /// Looks for a newer version, and puts it in the place of this one. Only one process may do it at a time. It is an
    /// error if nobody answers, and if what comes is not what it should be.
    pub fn update(&self) -> Result<Found, String> {
        self.update_from(&Curl, self.signer().as_ref())
    }

    fn signer(&self) -> Option<Signer> {
        Signer::read(&run(Command::new(CODESIGN).args(["--display", "--requirements", "-"]).arg(self.file)).ok()?)
    }

    fn update_from(&self, web: &dyn Web, signer: Option<&Signer>) -> Result<Found, String> {
        let is_newer = |it: &Release| it.version > self.version;
        let Some(release) = github::latest(web, &self.releases)?.filter(is_newer) else { return Ok(Found::Nothing) };
        let Some(signer) = signer else { return Ok(Found::NotForUs(release, NotOurs::Built)) };
        let new = self.file.with_added_extension(NEW);
        if self.is_of_homebrew() || File::create(&new).is_err() {
            return Ok(Found::NotForUs(release, NotOurs::Folder));
        }
        let installed = self.install(web, &release, signer, &new);
        if installed.is_err() {
            let _ = fs::remove_file(new);
        }
        installed.map(|()| Found::Installed(release))
    }

    /// `new` is in the folder of the program, so that one takes the place of the other at once. There is always a whole
    /// one.
    fn install(&self, web: &dyn Web, release: &Release, signer: &Signer, new: &Path) -> Result<(), String> {
        github::fetch(web, release.file(&self.asset()), new)?;
        let ready = || {
            fs::set_permissions(new, fs::metadata(self.file)?.permissions())?;
            // Its name must not get to the disk before it does.
            File::open(new)?.sync_all()
        };
        ready().map_err(|error| format!("{} cannot be written: {error}", new.display()))?;
        self.check(new, release, signer)?;
        fs::rename(new, self.file).map_err(|error| format!("{} cannot be replaced: {error}", self.file.display()))
    }

    fn check(&self, new: &Path, release: &Release, signer: &Signer) -> Result<(), String> {
        let wanted = format!("-R={}", signer.requirement());
        run(Command::new(CODESIGN).args(["--verify", "--strict", &wanted]).arg(new))
            .map_err(|why| format!("version {} is not by the author of this one: {why}", release.version))?;
        let said = run(Command::new(new).arg("--version"))?;
        if said == format!("{} {}", self.name, release.version) {
            Ok(())
        } else {
            Err(format!("it came as version {} and says that it is {said}", release.version))
        }
    }

    /// Homebrew writes down what it has installed, and we can write in its folders.
    fn is_of_homebrew(&self) -> bool {
        self.file.components().any(|it| it.as_os_str() == "Cellar")
    }

    /// The name of the file of a release for a Mac like this one.
    fn asset(&self) -> String {
        format!("{}-{}-apple-darwin", self.name, std::env::consts::ARCH)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    use tempfile::TempDir;

    use super::*;

    const PAGE: &str = "https://github.com/somebody/tiny";

    /// GitHub, with one release.
    struct Page {
        version: &'static str,
        file: PathBuf,
        asked: RefCell<Vec<String>>,
    }

    impl Web for Page {
        fn get(&self, address: &str, to: &Path) -> Result<Option<String>, String> {
            self.asked.borrow_mut().push(address.to_owned());
            if address.ends_with("/releases/latest") {
                return Ok(Some(format!("{PAGE}/releases/tag/v{}", self.version)));
            }
            fs::copy(&self.file, to).map(|_| None).map_err(|error| error.to_string())
        }
    }

    /// A folder with a program that says that it is of a version, signed with a name.
    struct Lab(TempDir);

    impl Lab {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn program(&self, folder: &str, version: &str, signer: &str) -> PathBuf {
            let folder = self.0.path().join(folder);
            fs::create_dir_all(&folder).unwrap();
            let (source, program) = (folder.join("tiny.c"), folder.join("tiny"));
            fs::write(
                &source,
                format!("int puts(const char *);\nint main() {{ return puts(\"tiny {version}\") < 0; }}"),
            )
            .unwrap();
            run(Command::new("cc").arg(&source).arg("-o").arg(&program)).unwrap();
            fs::remove_file(source).unwrap();
            run(Command::new(CODESIGN).args(["--force", "--sign", "-", "--identifier", signer]).arg(&program)).unwrap();
            program
        }
    }

    fn tiny(file: &Path) -> Program<'_> {
        Program { file, name: "tiny", version: Version::read("1.2.3").unwrap(), releases: Releases::of(PAGE) }
    }

    fn files(folder: &Path) -> Vec<String> {
        fs::read_dir(folder).unwrap().map(|it| it.unwrap().file_name().into_string().unwrap()).collect()
    }

    /// What there is for version 1.2.3 of `org.example.tiny`, if GitHub has this one. Says too which version is there in
    /// the end, and what was asked for.
    fn update(
        version: &'static str,
        inside: &str,
        by: &str,
        signer: Option<&str>,
    ) -> (Result<Found, String>, String, usize) {
        let lab = Lab::new();
        let (ours, theirs) = (lab.program("bin", "1.2.3", "org.example.tiny"), lab.program("page", inside, by));
        let web = Page { version, file: theirs, asked: RefCell::default() };
        let found = tiny(&ours).update_from(&web, signer.map(Signer::named).as_ref());
        assert_eq!(files(ours.parent().unwrap()), ["tiny"], "nothing is left next to it");
        assert_eq!(fs::metadata(&ours).unwrap().permissions().mode() & 0o777, 0o755);
        (found, run(&mut Command::new(ours)).unwrap(), web.asked.into_inner().len())
    }

    const AUTHOR: Option<&str> = Some("org.example.tiny");

    #[test]
    fn a_newer_version_of_the_same_author_takes_its_place() {
        let (found, says, _) = update("1.10.0", "1.10.0", "org.example.tiny", AUTHOR);
        let release =
            Release { version: Version::read("1.10.0").unwrap(), page: format!("{PAGE}/releases/tag/v1.10.0") };
        assert_eq!((found, &*says), (Ok(Found::Installed(release)), "tiny 1.10.0"));
    }

    #[test]
    fn what_is_not_newer_is_not_even_fetched() {
        for version in ["1.2.3", "1.2.2", "0.9.9"] {
            let (found, says, asked) = update(version, version, "org.example.tiny", AUTHOR);
            assert_eq!((found, &*says, asked), (Ok(Found::Nothing), "tiny 1.2.3", 1), "{version}");
        }
    }

    #[test]
    fn a_program_of_somebody_else_does_not_run() {
        let (found, says, _) = update("1.2.4", "1.2.4", "org.example.other", AUTHOR);
        assert!(found.unwrap_err().starts_with("version 1.2.4 is not by the author of this one"));
        assert_eq!(says, "tiny 1.2.3");
    }

    #[test]
    fn an_old_version_does_not_come_as_a_new_one() {
        let (found, says, _) = update("1.2.4", "1.2.2", "org.example.tiny", AUTHOR);
        assert_eq!(found.unwrap_err(), "it came as version 1.2.4 and says that it is tiny 1.2.2");
        assert_eq!(says, "tiny 1.2.3");
    }

    #[test]
    fn who_has_built_it_only_hears_that_there_is_a_newer_one() {
        let (found, says, asked) = update("1.2.4", "1.2.4", "org.example.tiny", None);
        assert!(matches!(found, Ok(Found::NotForUs(_, NotOurs::Built))));
        assert_eq!((&*says, asked), ("tiny 1.2.3", 1), "and nothing was fetched");
    }

    #[test]
    fn a_program_that_we_have_built_has_no_signer() {
        let lab = Lab::new();
        assert!(!tiny(&lab.program("bin", "1.2.3", "org.example.tiny")).is_signed());
        assert!(tiny(Path::new(CODESIGN)).is_signed(), "it is by Apple");
        assert!(!tiny(&lab.0.path().join("nowhere")).is_signed());
    }

    #[test]
    fn a_damaged_file_does_not_run() {
        let lab = Lab::new();
        let (ours, theirs) =
            (lab.program("bin", "1.2.3", "org.example.tiny"), lab.program("page", "1.2.4", "org.example.tiny"));
        let mut bytes = fs::read(&theirs).unwrap();
        let place = bytes.windows(6).position(|it| it == b"1.2.4\0").unwrap();
        bytes[place + 4] = b'5';
        fs::write(&theirs, bytes).unwrap();
        let web = Page { version: "1.2.5", file: theirs, asked: RefCell::default() };
        assert!(tiny(&ours).update_from(&web, Some(&Signer::named("org.example.tiny"))).is_err());
        assert_eq!(run(&mut Command::new(ours)).unwrap(), "tiny 1.2.3");
    }

    #[test]
    fn the_folders_of_others_stay_as_they_are() {
        let lab = Lab::new();
        let theirs = lab.program("page", "1.2.4", "org.example.tiny");
        for (folder, mode) in [("nobody writes here", 0o500), ("Cellar/tiny/1.2.3/bin", 0o700)] {
            let ours = lab.program(folder, "1.2.3", "org.example.tiny");
            let web = Page { version: "1.2.4", file: theirs.clone(), asked: RefCell::default() };
            let allow = |mode| fs::set_permissions(ours.parent().unwrap(), fs::Permissions::from_mode(mode)).unwrap();
            allow(mode);
            let found = tiny(&ours).update_from(&web, Some(&Signer::named("org.example.tiny")));
            allow(0o700);
            assert!(matches!(found, Ok(Found::NotForUs(_, NotOurs::Folder))), "{folder}");
            assert_eq!(web.asked.borrow().len(), 1, "{folder}");
        }
    }
}
