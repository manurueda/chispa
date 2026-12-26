//! Keeps a program up to date: it looks for a newer version on its own page on GitHub, gets it, and takes only one that
//! the author of this one has signed.
//!
//! macOS writes into every signed program what its next version has to be like, and that is what we ask of what comes.
//! So whoever takes over the page on GitHub, or the network, can keep somebody from getting a newer version, and
//! nothing more. A program that nobody has signed, as those that people build, does not tell its author from anybody
//! else. It is never replaced.
//!
//! What comes does not run before that is known. Then it has to say itself that it is the version that we wanted.
//! Otherwise somebody could give us an old one, with its old mistakes, as if it were new.

#![forbid(unsafe_code)]

mod dardo;
mod github;
mod release;
mod tool;

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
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
    /// It is in a folder for this version alone. Whoever made that one, such as Homebrew, makes the next one too.
    Managed,
    /// We cannot write in the folder where it is.
    Closed,
}

/// Where the next version waits, in the folder of the program, so that one takes the place of the other at once and
/// there is always a whole one. While this is there nobody else does the same, and when it goes so does what came by
/// halves.
#[derive(Debug)]
struct Place {
    new: PathBuf,
    signer: Signer,
    _folder: File,
}

impl Place {
    fn beside(file: &Path, signer: Signer) -> io::Result<Self> {
        let folder = File::open(file.parent().unwrap_or(file))?;
        folder.try_lock()?;
        let new = file.with_added_extension(NEW);
        // Somebody who was killed may have left one. macOS remembers what a program that has run was like, so what
        // comes now has to be in another file.
        let _ = fs::remove_file(&new);
        File::create_new(&new)?;
        Ok(Self { new, signer, _folder: folder })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.new);
    }
}

impl Program<'_> {
    /// Looks for a newer version, and puts it in the place of this one. It is an error if nobody answers, if what comes
    /// is not what it should be, and if somebody else is doing it.
    pub fn update(&self) -> Result<Found, String> {
        self.update_from(&Curl, self.place(self.signer())?)
    }

    /// Why it is not for us to replace it, if it is not. Then it is no use to look for a newer version while nobody
    /// asks.
    pub fn not_ours(&self) -> Result<Option<NotOurs>, String> {
        Ok(self.place(self.signer())?.err())
    }

    fn signer(&self) -> Option<Signer> {
        Signer::read(&run(Command::new(CODESIGN).args(["--display", "--requirements", "-"]).arg(self.file)).ok()?)
    }

    fn place(&self, signer: Option<Signer>) -> Result<Result<Place, NotOurs>, String> {
        let Some(signer) = signer else { return Ok(Err(NotOurs::Built)) };
        if self.is_managed() {
            return Ok(Err(NotOurs::Managed));
        }
        Place::beside(self.file, signer).map(Ok).or_else(|error| match error.kind() {
            ErrorKind::PermissionDenied => Ok(Err(NotOurs::Closed)),
            ErrorKind::WouldBlock => Err("somebody is looking for a newer version right now".into()),
            _ => Err(format!("nothing can be written next to {}: {error}", self.file.display())),
        })
    }

    fn update_from(&self, web: &dyn Web, place: Result<Place, NotOurs>) -> Result<Found, String> {
        let is_newer = |it: &Release| it.version > self.version;
        let Some(release) = github::latest(web, &self.releases)?.filter(is_newer) else { return Ok(Found::Nothing) };
        match place {
            Ok(place) => self.install(web, &release, &place).map(|()| Found::Installed(release)),
            Err(why) => Ok(Found::NotForUs(release, why)),
        }
    }

    fn install(&self, web: &dyn Web, release: &Release, Place { new, signer, .. }: &Place) -> Result<(), String> {
        github::fetch(web, release.file(&self.asset()), new)
            .map_err(|why| format!("version {} cannot be fetched into {}: {why}", release.version, new.display()))?;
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

    /// Whether something in its path is called after this version, as with Homebrew, mise and Nix. They write down
    /// which ones they have, and in a folder like that the next one would have the wrong name.
    fn is_managed(&self) -> bool {
        let version = self.version.to_string();
        let numbers = |name: &str| name.split(|it: char| it != '.' && !it.is_ascii_digit()).any(|it| it == version);
        self.file.components().any(|it| numbers(&it.as_os_str().to_string_lossy()))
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
    use std::process::Stdio;

    use tempfile::TempDir;

    use super::*;

    const PAGE: &str = "https://github.com/somebody/tiny";

    /// GitHub, with one release.
    struct Page {
        version: &'static str,
        file: PathBuf,
        /// What goes wrong before the file is whole.
        trouble: Option<&'static str>,
        asked: RefCell<Vec<String>>,
    }

    impl Page {
        fn new(version: &'static str, file: PathBuf) -> Self {
            Self { version, file, trouble: None, asked: RefCell::default() }
        }
    }

    impl Web for Page {
        fn get(&self, address: &str, to: &Path) -> Result<Option<String>, String> {
            self.asked.borrow_mut().push(address.to_owned());
            if address.ends_with("/releases/latest") {
                return Ok(Some(format!("{PAGE}/releases/tag/v{}", self.version)));
            }
            let file = fs::read(&self.file).unwrap();
            fs::write(to, &file[..file.len() / if self.trouble.is_some() { 2 } else { 1 }]).unwrap();
            self.trouble.map_or(Ok(None), |why| Err(why.to_owned()))
        }
    }

    /// A folder with programs that say that they are of a version, signed with a name.
    struct Lab(TempDir);

    impl Lab {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn program(&self, folder: &str, version: &str, signer: &str) -> PathBuf {
            let folder = self.0.path().join(folder);
            fs::create_dir_all(&folder).unwrap();
            let (source, program) = (folder.join("tiny.c"), folder.join("tiny"));
            // With two words it waits before it says that.
            let main =
                format!("int main(int words) {{ if (words > 2) getchar(); return puts(\"tiny {version}\") < 0; }}");
            fs::write(&source, format!("int puts(const char *);\nint getchar(void);\n{main}")).unwrap();
            run(Command::new("cc").arg(&source).arg("-o").arg(&program)).unwrap();
            fs::remove_file(source).unwrap();
            run(Command::new(CODESIGN).args(["--force", "--sign", "-", "--identifier", signer]).arg(&program)).unwrap();
            program
        }

        /// Version 1.2.3 of `org.example.tiny` in a folder, and a page with 1.2.4.
        fn both(&self, folder: &str) -> (PathBuf, Page) {
            let theirs = self.program("page", "1.2.4", "org.example.tiny");
            (self.program(folder, "1.2.3", "org.example.tiny"), Page::new("1.2.4", theirs))
        }
    }

    fn tiny(file: &Path) -> Program<'_> {
        Program { file, name: "tiny", version: Version::read("1.2.3").unwrap(), releases: Releases::of(PAGE) }
    }

    /// Whoever has this one updates it.
    fn update_here(ours: &Path, page: &Page, signer: Option<&str>) -> Result<Found, String> {
        let program = tiny(ours);
        program.update_from(page, program.place(signer.map(Signer::named))?)
    }

    fn says(program: &Path) -> String {
        run(&mut Command::new(program)).unwrap()
    }

    fn files(folder: &Path) -> Vec<String> {
        fs::read_dir(folder).unwrap().map(|it| it.unwrap().file_name().into_string().unwrap()).collect()
    }

    /// What there is for version 1.2.3 of `org.example.tiny`, if GitHub has this one. Says too which version is there
    /// in the end, and what was asked for.
    fn update(
        version: &'static str,
        inside: &str,
        by: &str,
        signer: Option<&str>,
    ) -> (Result<Found, String>, String, usize) {
        let lab = Lab::new();
        let (ours, theirs) = (lab.program("bin", "1.2.3", "org.example.tiny"), lab.program("page", inside, by));
        let page = Page::new(version, theirs);
        let found = update_here(&ours, &page, signer);
        assert_eq!(files(ours.parent().unwrap()), ["tiny"], "nothing is left next to it");
        assert_eq!(fs::metadata(&ours).unwrap().permissions().mode() & 0o777, 0o755);
        (found, says(&ours), page.asked.into_inner().len())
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
    fn it_is_known_before_anybody_is_asked_whether_it_is_for_us() {
        let (lab, why) = (Lab::new(), |file: &Path| tiny(file).not_ours().unwrap());
        assert_eq!(why(&lab.program("bin", "1.2.3", "org.example.tiny")), Some(NotOurs::Built));
        assert_eq!(why(&lab.0.path().join("nowhere")), Some(NotOurs::Built));
        // It is by Apple. Whether that folder is closed or its volume is only for reading depends on the Mac.
        assert_ne!(tiny(Path::new(CODESIGN)).not_ours(), Ok(None));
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
        assert!(update_here(&ours, &Page::new("1.2.5", theirs), AUTHOR).is_err());
        assert_eq!(says(&ours), "tiny 1.2.3");
    }

    #[test]
    fn what_came_by_halves_is_gone_and_it_says_what_happened() {
        let lab = Lab::new();
        let (ours, mut page) = lab.both("bin");
        page.trouble = Some("curl: (18) transfer closed with 24 bytes remaining to read");
        let expected =
            format!("version 1.2.4 cannot be fetched into {}.new: {}", ours.display(), page.trouble.unwrap());
        assert_eq!(update_here(&ours, &page, AUTHOR), Err(expected));
        assert_eq!((files(ours.parent().unwrap()), &*says(&ours)), (vec!["tiny".into()], "tiny 1.2.3"));
        page.trouble = None;
        assert!(matches!(update_here(&ours, &page, AUTHOR), Ok(Found::Installed(_))), "and the next time it comes");
        assert_eq!(says(&ours), "tiny 1.2.4");
    }

    #[test]
    fn what_somebody_left_who_was_killed_does_not_keep_the_next_one_out() {
        let lab = Lab::new();
        let (ours, page) = lab.both("bin");
        let left = ours.with_added_extension(NEW);
        fs::write(&left, "a half").unwrap();
        // It had them from the program, if that is one that nobody may write.
        fs::set_permissions(&left, fs::Permissions::from_mode(0o555)).unwrap();
        let found = update_here(&ours, &page, AUTHOR);
        assert!(matches!(found, Ok(Found::Installed(_))), "{found:?}");
        assert_eq!((files(ours.parent().unwrap()), &*says(&ours)), (vec!["tiny".into()], "tiny 1.2.4"));
    }

    #[test]
    fn a_folder_where_nothing_can_be_written_now_is_still_ours() {
        let lab = Lab::new();
        let (ours, page) = lab.both("bin");
        // This is not for lack of permission, and neither is a full disk.
        fs::create_dir(ours.with_added_extension(NEW)).unwrap();
        let why = update_here(&ours, &page, AUTHOR).unwrap_err();
        assert!(why.starts_with(&format!("nothing can be written next to {}: ", ours.display())), "{why}");
        assert_eq!(says(&ours), "tiny 1.2.3");
    }

    #[test]
    fn two_never_do_it_at_the_same_time() {
        let lab = Lab::new();
        let (ours, page) = lab.both("bin");
        let program = tiny(&ours);
        let other = program.place(AUTHOR.map(Signer::named)).unwrap();
        assert_eq!(update_here(&ours, &page, AUTHOR).unwrap_err(), "somebody is looking for a newer version right now");
        assert!(page.asked.borrow().is_empty());
        assert!(matches!(program.update_from(&page, other), Ok(Found::Installed(_))), "and the first one goes on");
        assert_eq!(says(&ours), "tiny 1.2.4");
    }

    #[test]
    fn what_is_running_goes_on_as_it_was() {
        let lab = Lab::new();
        let (ours, page) = lab.both("bin");
        let mut wait = Command::new(&ours);
        let running = wait.args(["and", "wait"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        update_here(&ours, &page, AUTHOR).unwrap();
        assert_eq!(says(&ours), "tiny 1.2.4");
        let done = running.wait_with_output().unwrap();
        assert_eq!((done.status.success(), &*done.stdout), (true, &b"tiny 1.2.3\n"[..]));
    }

    #[test]
    fn the_folders_of_others_stay_as_they_are() {
        let lab = Lab::new();
        for (folder, mode, expected) in [
            ("nobody writes here", 0o500, Some(NotOurs::Closed)),
            ("Cellar/tiny/1.2.3_1/bin", 0o700, Some(NotOurs::Managed)),
            ("installs/tiny/v1.2.3", 0o700, Some(NotOurs::Managed)),
            ("node/v11.2.3/bin", 0o700, None),
        ] {
            let (ours, page) = lab.both(folder);
            let allow = |mode| fs::set_permissions(ours.parent().unwrap(), fs::Permissions::from_mode(mode)).unwrap();
            allow(mode);
            let found = update_here(&ours, &page, AUTHOR);
            allow(0o700);
            let why = if let Ok(Found::NotForUs(_, why)) = found { Some(why) } else { None };
            assert_eq!(why, expected, "{folder}");
            let (version, asked) = if expected.is_some() { ("tiny 1.2.3", 1) } else { ("tiny 1.2.4", 2) };
            assert_eq!((&*says(&ours), page.asked.borrow().len()), (version, asked), "{folder}");
        }
    }
}
